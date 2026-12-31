package io.github.lolig4.castunion

import android.media.AudioAttributes
import android.media.AudioFormat
import android.media.AudioTimestamp
import android.media.AudioTrack
import android.media.MediaCodec
import android.media.MediaFormat
import android.util.Log
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit
import kotlin.math.abs

/**
 * Decodes mirrored audio and plays it at the moment it is due.
 *
 * The output device runs on its own clock, so the difference between when a sample
 * will be heard and when it is due is measured all the time. Once it is noticeable,
 * silence is inserted or audio skipped. Skipping cannot help if the sound arrives
 * too late in the first place; then everything is delayed instead.
 */
class MirrorAudio(
    private val format: MirrorAudioFormat,
    private val delay: MirrorDelay,
) {
    private val queue = ArrayBlockingQueue<MirrorFrame>(QUEUE_FRAMES)

    @Volatile
    private var running = false

    @Volatile
    private var volume = 1f

    @Volatile
    private var track: AudioTrack? = null

    private val timestamp = AudioTimestamp()

    // The decoder has the last word on these.
    private var sampleRate = format.sampleRate
    private var frameBytes = format.channels * BYTES_PER_SAMPLE
    private var framesWritten = 0L
    private var driftNs = 0.0
    private var measured = 0
    private var corrections = 0
    private var bytesToSkip = 0
    private var skipsInVain = 0

    fun start() {
        if (running) return
        running = true
        Thread(::run, "mirror-audio").start()
    }

    fun offer(frame: MirrorFrame) {
        if (!running) return
        while (!queue.offer(frame)) queue.poll()
    }

    fun setVolume(level: Float) {
        volume = level
        track?.setVolume(level)
    }

    fun release() {
        running = false
    }

    private fun run() {
        var codec: MediaCodec? = null
        try {
            if (format.codec == "pcm") {
                playSamples()
                return
            }
            codec = createDecoder()
            while (running) {
                queue.poll(POLL_MS, TimeUnit.MILLISECONDS)?.let { decode(codec, it) }
                drain(codec)
            }
        } catch (error: IllegalStateException) {
            Log.w(TAG, "mirrored audio failed", error)
        } catch (error: java.io.IOException) {
            Log.w(TAG, "no decoder for mirrored audio", error)
        } finally {
            running = false
            Log.i(TAG, "audio ended: ${framesWritten / sampleRate}s played, $corrections corrections")
            codec?.release()
            track?.release()
            track = null
        }
    }

    /** Audio that arrives decoded needs no codec. */
    private fun playSamples() {
        val output = openTrack(format.sampleRate, format.channels)
        while (running) {
            val frame = queue.poll(POLL_MS, TimeUnit.MILLISECONDS) ?: continue
            play(output, ByteBuffer.wrap(frame.data), frame.dueNs)
        }
    }

    private fun decode(
        codec: MediaCodec,
        frame: MirrorFrame,
    ) {
        val index = codec.dequeueInputBuffer(CODEC_WAIT_US)
        if (index < 0) return
        val buffer = codec.getInputBuffer(index) ?: return
        buffer.clear()
        buffer.put(frame.data)
        codec.queueInputBuffer(index, 0, frame.data.size, frame.dueNs / NS_PER_US, 0)
    }

    private fun drain(codec: MediaCodec) {
        val info = MediaCodec.BufferInfo()
        while (running) {
            val index = codec.dequeueOutputBuffer(info, 0)
            if (index == MediaCodec.INFO_TRY_AGAIN_LATER) return
            if (index < 0) continue
            val pcm = codec.getOutputBuffer(index)
            if (pcm != null && info.size > 0) {
                pcm.position(info.offset).limit(info.offset + info.size)
                play(track ?: openTrack(codec.outputFormat), pcm, info.presentationTimeUs * NS_PER_US)
            }
            codec.releaseOutputBuffer(index, false)
        }
    }

    private fun play(
        output: AudioTrack,
        pcm: ByteBuffer,
        dueNs: Long,
    ) {
        // Skipping is one step; measuring in the middle of it would skip twice.
        if (bytesToSkip > 0) measured = 0
        val drift = (dueNs + delay.ns - nextSampleHeardAt(output)).toDouble()
        driftNs = if (measured == 0) drift else driftNs + (drift - driftNs) / SMOOTHING
        measured++
        // The first estimate is rough, but far better than starting unaligned.
        val settled = bytesToSkip == 0 && (framesWritten == 0L || measured >= SMOOTHING)
        if (settled) {
            if (abs(driftNs) > MAX_DRIFT_NS) realign(output) else skipsInVain = 0
        }
        val skipped = minOf(bytesToSkip, pcm.remaining())
        bytesToSkip -= skipped
        pcm.position(pcm.position() + skipped)
        if (pcm.hasRemaining()) write(output, pcm)
    }

    private fun realign(output: AudioTrack) {
        measured = 0
        val offMs = (driftNs / NS_PER_MS).toInt()
        if (driftNs < 0 && skipsInVain >= MAX_SKIPS) {
            if (delay.extend((-driftNs + LATE_MARGIN_NS).toLong())) {
                Log.i(TAG, "audio arrives ${-offMs} ms late; playing ${delay.ns / NS_PER_MS.toLong()} ms later")
            }
            return
        }
        corrections++
        Log.d(TAG, "audio off by $offMs ms; realigning")
        if (driftNs > 0) {
            writeSilence(output, driftNs.toLong().coerceAtMost(NS_PER_S))
        } else {
            bytesToSkip = (-driftNs / NS_PER_S * sampleRate).toInt() * frameBytes
            skipsInVain++
        }
    }

    /** When the next sample written will leave the speaker. */
    private fun nextSampleHeardAt(output: AudioTrack): Long {
        val now = System.nanoTime()
        val heardAt =
            if (output.getTimestamp(timestamp) && timestamp.framePosition > 0) {
                timestamp.nanoTime + framesToNs(framesWritten - timestamp.framePosition)
            } else {
                val played = output.playbackHeadPosition.toLong() and 0xffffffffL
                now + framesToNs(framesWritten - played) + DEFAULT_LATENCY_NS
            }
        // An empty buffer cannot play in the past.
        return maxOf(heardAt, now)
    }

    private fun writeSilence(
        output: AudioTrack,
        durationNs: Long,
    ) {
        var bytes = (durationNs * sampleRate / NS_PER_S).toInt() * frameBytes
        val silence = ByteArray(sampleRate / 100 * frameBytes)
        while (bytes > 0 && running) {
            val size = minOf(bytes, silence.size)
            write(output, ByteBuffer.wrap(silence, 0, size))
            bytes -= size
        }
    }

    private fun write(
        output: AudioTrack,
        pcm: ByteBuffer,
    ) {
        val written = output.write(pcm, pcm.remaining(), AudioTrack.WRITE_BLOCKING)
        check(written >= 0) { "audio output error $written" }
        framesWritten += written / frameBytes
    }

    private fun framesToNs(frames: Long): Long = frames * NS_PER_S / sampleRate

    private fun createDecoder(): MediaCodec {
        val mime = if (format.codec == "opus") MediaFormat.MIMETYPE_AUDIO_OPUS else MediaFormat.MIMETYPE_AUDIO_AAC
        val media = MediaFormat.createAudioFormat(mime, format.sampleRate, format.channels)
        if (format.codec == "opus") {
            describeOpus(media)
        } else {
            format.config?.let { media.setByteBuffer("csd-0", ByteBuffer.wrap(it)) }
        }
        return MediaCodec.createDecoderByType(mime).apply {
            configure(media, null, null, 0)
            start()
        }
    }

    private fun describeOpus(media: MediaFormat) {
        val header =
            ByteBuffer
                .allocate(OPUS_HEADER_SIZE)
                .order(ByteOrder.LITTLE_ENDIAN)
                .put("OpusHead".toByteArray())
                .put(1) // version
                .put(format.channels.toByte())
                .putShort(0) // pre-skip
                .putInt(format.sampleRate)
                .putShort(0) // gain
                .put(0) // mapping family
        header.flip()
        media.setByteBuffer("csd-0", header)
        media.setByteBuffer("csd-1", nanoseconds(0))
        media.setByteBuffer("csd-2", nanoseconds(OPUS_PREROLL_NS))
    }

    private fun nanoseconds(value: Long): ByteBuffer {
        val buffer = ByteBuffer.allocate(Long.SIZE_BYTES).order(ByteOrder.nativeOrder()).putLong(value)
        buffer.flip()
        return buffer
    }

    private fun openTrack(decoded: MediaFormat): AudioTrack =
        openTrack(
            decoded.getInteger(MediaFormat.KEY_SAMPLE_RATE),
            decoded.getInteger(MediaFormat.KEY_CHANNEL_COUNT),
        )

    private fun openTrack(
        rate: Int,
        channels: Int,
    ): AudioTrack {
        sampleRate = rate
        frameBytes = channels * BYTES_PER_SAMPLE
        val output = createTrack(if (channels == 1) AudioFormat.CHANNEL_OUT_MONO else AudioFormat.CHANNEL_OUT_STEREO)
        track = output
        output.setVolume(volume)
        output.play()
        return output
    }

    private fun createTrack(channelMask: Int): AudioTrack {
        val pcm =
            AudioFormat
                .Builder()
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setSampleRate(sampleRate)
                .setChannelMask(channelMask)
                .build()
        val minimum = AudioTrack.getMinBufferSize(sampleRate, channelMask, AudioFormat.ENCODING_PCM_16BIT)
        return AudioTrack
            .Builder()
            .setAudioAttributes(
                AudioAttributes
                    .Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                    .build(),
            ).setAudioFormat(pcm)
            .setBufferSizeInBytes(maxOf(minimum, sampleRate / 4 * frameBytes))
            .setTransferMode(AudioTrack.MODE_STREAM)
            .build()
    }

    private companion object {
        const val TAG = "castunion-mirror"
        const val BYTES_PER_SAMPLE = 2
        const val QUEUE_FRAMES = 256
        const val POLL_MS = 20L
        const val CODEC_WAIT_US = 10_000L
        const val SMOOTHING = 16
        const val MAX_DRIFT_NS = 40_000_000.0

        // The device reports its latency wrongly at first, so one skip proves nothing.
        const val MAX_SKIPS = 3
        const val LATE_MARGIN_NS = 20_000_000.0
        const val DEFAULT_LATENCY_NS = 120_000_000L
        const val OPUS_HEADER_SIZE = 19
        const val OPUS_PREROLL_NS = 80_000_000L
        const val NS_PER_US = 1_000L
        const val NS_PER_MS = 1_000_000.0
        const val NS_PER_S = 1_000_000_000L
    }
}
