//! Legacy pairing (`/pair-setup`, `/pair-verify`): both sides prove they own an
//! Ed25519 key over an encrypted X25519 exchange. No code is entered.
//!
//! Derived from castaway's `proto-airplay`.

use aes::cipher::{KeyIvInit as _, StreamCipher as _};
use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use sha2::{Digest as _, Sha512};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::AirPlayError;

type Aes128Ctr = ctr::Ctr128BE<aes::Aes128>;

/// The receiver's long-term key.
#[derive(Clone)]
pub struct Identity {
    signing: SigningKey,
}

impl Identity {
    /// The same `seed` always yields the same key, so senders recognise the receiver.
    pub fn from_seed(seed: &str) -> Self {
        let digest = Sha512::digest(format!("castunion-airplay:{seed}").as_bytes());
        let mut key = [0; 32];
        key.copy_from_slice(&digest[..32]);
        Self {
            signing: SigningKey::from_bytes(&key),
        }
    }

    pub fn public_key(&self) -> [u8; 32] {
        self.signing.verifying_key().to_bytes()
    }
}

/// A verification waiting for the sender's proof.
pub struct Verification {
    ours: [u8; 32],
    theirs: [u8; 32],
    their_identity: [u8; 32],
    shared: [u8; 32],
    cipher: Aes128Ctr,
}

impl Verification {
    /// Answer the sender's first message.
    pub fn begin(identity: &Identity, body: &[u8]) -> Result<(Self, Vec<u8>), AirPlayError> {
        let (Some(theirs), Some(their_identity)) = (array(body, 4), array(body, 36)) else {
            return Err(AirPlayError::Pairing("first message too short"));
        };
        let secret = StaticSecret::random();
        let ours = PublicKey::from(&secret).to_bytes();
        let shared = secret.diffie_hellman(&PublicKey::from(theirs)).to_bytes();
        let key = digest_prefix(&[b"Pair-Verify-AES-Key", &shared]);
        let iv = digest_prefix(&[b"Pair-Verify-AES-IV", &shared]);
        let mut cipher = Aes128Ctr::new(&key.into(), &iv.into());

        let mut signature = identity.signing.sign(&[ours, theirs].concat()).to_bytes();
        cipher.apply_keystream(&mut signature);
        let reply = [&ours[..], &signature].concat();
        let state = Self {
            ours,
            theirs,
            their_identity,
            shared,
            cipher,
        };
        Ok((state, reply))
    }

    /// Check the sender's proof; yields the shared secret media keys are mixed with.
    pub fn finish(mut self, body: &[u8]) -> Result<[u8; 32], AirPlayError> {
        let mut signature: [u8; 64] = body
            .get(4..68)
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or(AirPlayError::Pairing("second message too short"))?;
        self.cipher.apply_keystream(&mut signature);
        VerifyingKey::from_bytes(&self.their_identity)
            .and_then(|key| {
                let signed = [self.theirs, self.ours].concat();
                key.verify_strict(&signed, &Signature::from_bytes(&signature))
            })
            .map_err(|_| AirPlayError::Pairing("the sender's signature is wrong"))?;
        Ok(self.shared)
    }
}

/// The first 16 bytes of a SHA-512 over `parts`, AirPlay's way to derive any key.
pub fn digest_prefix(parts: &[&[u8]]) -> [u8; 16] {
    let mut hasher = Sha512::new();
    for part in parts {
        hasher.update(part);
    }
    let mut out = [0; 16];
    out.copy_from_slice(&hasher.finalize()[..16]);
    out
}

fn array(bytes: &[u8], at: usize) -> Option<[u8; 32]> {
    bytes.get(at..at + 32)?.try_into().ok()
}

/// The sender's half, for tests.
#[cfg(test)]
pub mod sender {
    use super::*;

    pub struct Sender {
        signing: SigningKey,
        secret: StaticSecret,
    }

    impl Sender {
        pub fn new() -> Self {
            Self {
                signing: SigningKey::from_bytes(&[7; 32]),
                secret: StaticSecret::from([9; 32]),
            }
        }

        pub fn first(&self) -> Vec<u8> {
            let ours = PublicKey::from(&self.secret).to_bytes();
            let identity = self.signing.verifying_key().to_bytes();
            [&[1, 0, 0, 0][..], &ours, &identity].concat()
        }

        /// Check the receiver's proof and answer with ours, plus the shared secret.
        pub fn second(&self, receiver: [u8; 32], reply: &[u8]) -> (Vec<u8>, [u8; 32]) {
            let theirs = array(reply, 0).expect("key");
            let ours = PublicKey::from(&self.secret).to_bytes();
            let shared = self.secret.diffie_hellman(&PublicKey::from(theirs));
            let shared = shared.to_bytes();
            let key = digest_prefix(&[b"Pair-Verify-AES-Key", &shared]);
            let iv = digest_prefix(&[b"Pair-Verify-AES-IV", &shared]);
            let mut cipher = Aes128Ctr::new(&key.into(), &iv.into());
            let mut signature: [u8; 64] = reply[32..96].try_into().expect("signature");
            cipher.apply_keystream(&mut signature);
            VerifyingKey::from_bytes(&receiver)
                .expect("receiver key")
                .verify_strict(&[theirs, ours].concat(), &Signature::from_bytes(&signature))
                .expect("receiver proof");
            let mut proof = self.signing.sign(&[ours, theirs].concat()).to_bytes();
            cipher.apply_keystream(&mut proof);
            ([&[0, 0, 0, 0][..], &proof].concat(), shared)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_sides_verify_each_other_and_share_a_secret() {
        let identity = Identity::from_seed("tv");
        let sender = sender::Sender::new();
        let (state, reply) = Verification::begin(&identity, &sender.first()).expect("first");
        let (second, shared) = sender.second(identity.public_key(), &reply);
        assert_eq!(state.finish(&second).expect("second"), shared);

        let (state, reply) = Verification::begin(&identity, &sender.first()).expect("first");
        let (mut second, _) = sender.second(identity.public_key(), &reply);
        second[10] ^= 1;
        assert!(state.finish(&second).is_err());
        assert!(Verification::begin(&identity, &[1, 0, 0]).is_err());
    }
}
