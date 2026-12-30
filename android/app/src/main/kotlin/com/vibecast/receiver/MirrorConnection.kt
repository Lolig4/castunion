package com.vibecast.receiver

import android.net.Uri
import android.util.Log
import org.json.JSONObject
import java.io.BufferedInputStream
import java.io.DataInputStream
import java.io.EOFException
import java.io.IOException
import java.net.InetSocketAddress
import java.net.Socket

/** One encoded frame and the [System.nanoTime] at which it is due. */
class MirrorFrame(
    val data: ByteArray,
    val keyFrame: Boolean,
    val dueNs: Long,
)

/** What a decoder needs to know about an audio stream; [config] is its `csd-0`, if any. */
class MirrorAudioFormat(
    val codec: String,
    val sampleRate: Int,
    val channels: Int,
    val config: ByteArray?,
)

/**
 * Reads the frame stream served by `vibecast-apps-mirroring` (see its `link.rs`
 * for the format) on a thread of its own.
 */
class MirrorConnection(
    private val url: String,
    private val listener: Listener,
) {
    interface Listener {
        fun onVideoCodec(codec: String)

        fun onAudioFormat(format: MirrorAudioFormat)

        fun onVideo(frame: MirrorFrame)

        fun onAudio(frame: MirrorFrame)

        fun onEnded()

        fun onFailed(reason: String)
    }

    private val socket = Socket()

    @Volatile
    private var closed = false

    fun start() {
        Thread(::run, "mirror-connection").start()
    }

    fun close() {
        closed = true
        runCatching { socket.close() }
    }

    /** Asks the sender for a picture that decodes on its own. Not for the main thread. */
    fun requestKeyFrame() {
        if (closed) return
        runCatching {
            synchronized(socket) { socket.getOutputStream().write(REQUEST_KEY_FRAME) }
        }
    }

    private fun run() {
        try {
            val uri = Uri.parse(url)
            socket.tcpNoDelay = true
            socket.connect(InetSocketAddress(uri.host, uri.port), CONNECT_TIMEOUT_MS)
            socket.getOutputStream().write("${uri.lastPathSegment}\n".toByteArray())
            val input = DataInputStream(BufferedInputStream(socket.getInputStream(), BUFFER_SIZE))
            while (!closed) read(input)
        } catch (_: EOFException) {
            if (!closed) listener.onEnded()
        } catch (error: IOException) {
            if (closed) return
            Log.w(TAG, "mirroring connection failed", error)
            listener.onFailed("mirroring connection: ${error.message}")
        }
    }

    private fun read(input: DataInputStream) {
        val kind = input.readByte().toInt()
        val keyFrame = input.readByte().toInt() and 1 != 0
        val dueNs = System.nanoTime() + input.readLong() * NS_PER_US
        input.readInt() // reserved
        val size = input.readInt()
        if (size !in 0..MAX_FRAME_SIZE) throw IOException("invalid frame size $size")
        val data = ByteArray(size)
        input.readFully(data)
        when (kind) {
            KIND_CONFIG -> listener.onVideoCodec(JSONObject(String(data)).getString("video"))
            KIND_AUDIO_FORMAT -> listener.onAudioFormat(audioFormat(JSONObject(String(data))))
            KIND_VIDEO -> listener.onVideo(MirrorFrame(data, keyFrame, dueNs))
            KIND_AUDIO -> listener.onAudio(MirrorFrame(data, keyFrame, dueNs))
        }
    }

    private fun audioFormat(json: JSONObject) =
        MirrorAudioFormat(
            codec = json.getString("codec"),
            sampleRate = json.getInt("sampleRate"),
            channels = json.getInt("channels"),
            config =
                if (json.isNull("config")) {
                    null
                } else {
                    json
                        .getString("config")
                        .chunked(2)
                        .map { it.toInt(HEX).toByte() }
                        .toByteArray()
                },
        )

    private companion object {
        const val TAG = "vibecast-mirror"
        const val KIND_CONFIG = 0
        const val KIND_VIDEO = 1
        const val KIND_AUDIO = 2
        const val KIND_AUDIO_FORMAT = 3
        const val HEX = 16
        const val REQUEST_KEY_FRAME = 'K'.code
        const val CONNECT_TIMEOUT_MS = 3_000
        const val BUFFER_SIZE = 256 * 1024
        const val MAX_FRAME_SIZE = 16 * 1024 * 1024
        const val NS_PER_US = 1_000L
    }
}
