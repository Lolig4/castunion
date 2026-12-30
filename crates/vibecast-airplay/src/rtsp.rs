//! The RTSP dialect AirPlay speaks, which also carries plain HTTP requests.

use bytes::{Buf, Bytes, BytesMut};

use crate::AirPlayError;

const MAX_HEAD: usize = 16 * 1024;
/// Cover art arrives as a request body.
const MAX_BODY: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, Default)]
pub struct Request {
    pub method: String,
    /// Without the query, and for a full RTSP URL without scheme and host.
    pub path: String,
    protocol: String,
    headers: Vec<(String, String)>,
    pub body: Bytes,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The content type without its parameters, in lower case.
    pub fn content_type(&self) -> String {
        let value = self.header("Content-Type").unwrap_or_default();
        let base = value.split(';').next().unwrap_or_default();
        base.trim().to_ascii_lowercase()
    }
}

/// Take the next complete request off `buffer`, if there is one.
pub fn decode(buffer: &mut BytesMut) -> Result<Option<Request>, AirPlayError> {
    let Some(end) = buffer.windows(4).position(|window| window == b"\r\n\r\n") else {
        if buffer.len() > MAX_HEAD {
            return Err(AirPlayError::Request("header too long"));
        }
        return Ok(None);
    };
    let head = std::str::from_utf8(&buffer[..end])
        .map_err(|_| AirPlayError::Request("header is not UTF-8"))?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(target), Some(protocol)) = (first.next(), first.next(), first.next())
    else {
        return Err(AirPlayError::Request("malformed request line"));
    };
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(key, value)| (key.trim().to_string(), value.trim().to_string()))
        .collect();
    let mut request = Request {
        method: method.to_string(),
        path: path_of(target).to_string(),
        protocol: protocol.to_string(),
        headers,
        body: Bytes::new(),
    };
    let body_len = match request.header("Content-Length") {
        Some(value) => value
            .parse::<usize>()
            .map_err(|_| AirPlayError::Request("invalid content length"))?,
        None => 0,
    };
    if body_len > MAX_BODY {
        return Err(AirPlayError::Request("body too long"));
    }
    if buffer.len() < end + 4 + body_len {
        return Ok(None);
    }
    buffer.advance(end + 4);
    request.body = buffer.split_to(body_len).freeze();
    Ok(Some(request))
}

fn path_of(target: &str) -> &str {
    let path = match target.split_once("://") {
        Some((_, rest)) => rest.find('/').map_or("/", |slash| &rest[slash..]),
        None => target,
    };
    path.split('?').next().unwrap_or(path)
}

#[derive(Debug, Default)]
pub struct Response {
    pub status: u16,
    headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn status(status: u16) -> Self {
        Self {
            status,
            ..Self::default()
        }
    }

    pub fn ok() -> Self {
        Self::status(200)
    }

    pub fn body(content_type: &str, body: Vec<u8>) -> Self {
        let mut response = Self::ok().header("Content-Type", content_type);
        response.body = body;
        response
    }

    pub fn header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    pub fn encode(&self, request: &Request) -> Vec<u8> {
        let reason = match self.status {
            200 => "OK",
            400 => "Bad Request",
            404 => "Not Found",
            451 => "Parameter Not Understood",
            455 => "Method Not Valid In This State",
            461 => "Unsupported Transport",
            501 => "Not Implemented",
            _ => "Error",
        };
        let mut out = format!("{} {} {reason}\r\n", request.protocol, self.status);
        if let Some(sequence) = request.header("CSeq") {
            out.push_str(&format!("CSeq: {sequence}\r\n"));
        }
        out.push_str(&format!(
            "Server: AirTunes/{}\r\n",
            crate::identity::VERSION
        ));
        for (name, value) in &self.headers {
            out.push_str(&format!("{name}: {value}\r\n"));
        }
        out.push_str(&format!("Content-Length: {}\r\n\r\n", self.body.len()));
        let mut out = out.into_bytes();
        out.extend_from_slice(&self.body);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_cut_out_of_the_stream() {
        let mut buffer = BytesMut::from(
            &b"SETUP rtsp://10.0.0.1/123 RTSP/1.0\r\nCSeq: 4\r\ncontent-length: 3\r\n\r\nab"[..],
        );
        assert!(decode(&mut buffer).expect("valid").is_none());
        buffer.extend_from_slice(b"cGET /info?txt HTTP/1.1\r\n\r\n");
        let setup = decode(&mut buffer).expect("valid").expect("complete");
        assert_eq!(
            (setup.method.as_str(), setup.path.as_str()),
            ("SETUP", "/123")
        );
        assert_eq!(&setup.body[..], b"abc");
        let reply = Response::ok().header("Session", "1").encode(&setup);
        assert_eq!(
            String::from_utf8(reply).expect("text"),
            "RTSP/1.0 200 OK\r\nCSeq: 4\r\nServer: AirTunes/220.68\r\nSession: 1\r\n\
             Content-Length: 0\r\n\r\n"
        );
        let info = decode(&mut buffer).expect("valid").expect("complete");
        assert_eq!(
            (info.path.as_str(), info.protocol.as_str()),
            ("/info", "HTTP/1.1")
        );
        assert!(buffer.is_empty());
    }

    #[test]
    fn oversized_requests_are_refused() {
        let mut head = BytesMut::from(&vec![b'a'; MAX_HEAD + 1][..]);
        assert!(decode(&mut head).is_err());
        let mut body = BytesMut::from(&b"POST /x HTTP/1.1\r\nContent-Length: 99999999\r\n\r\n"[..]);
        assert!(decode(&mut body).is_err());
    }
}
