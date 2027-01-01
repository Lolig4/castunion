package io.github.lolig4.castunion

import android.media.MediaCodec
import android.media.MediaFormat
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import android.view.Surface
import androidx.annotation.OptIn
import androidx.media3.common.MimeTypes
import androidx.media3.common.util.UnstableApi
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * Decodes mirrored video onto a surface, each frame at the moment it is due.
 *
 * All decoder state lives on one thread; the public functions may be called from
 * any other. After a dropped frame, a decoder error or a new surface, decoding
 * resumes with the next key frame, which is requested from the sender.
 */
@OptIn(UnstableApi::class)
class MirrorVideo(
    private val delay: MirrorDelay,
    private val requestKeyFrame: () -> Unit,
    private val onSize: (Int, Int) -> Unit,
    private val onFirstFrame: () -> Unit,
    private val onFailure: (Exception) -> Unit,
) {
    private val thread = HandlerThread("mirror-video").apply { start() }
    private val handler = Handler(thread.looper)

    private var mime: String? = null
    private var surface: Surface? = null
    private var codec: MediaCodec? = null
    private val waiting = ArrayDeque<MirrorFrame>()
    private val freeInputs = ArrayDeque<Int>()
    private var maxWaiting = MAX_WAITING
    private var needsKeyFrame = true
    private var firstFrameShown = false
    private var lastQueuedUs = 0L
    private var failures = 0
    private var shown = 0
    private var late = 0

    /** With [lossless] the sender cannot send a key frame when asked, only repeat itself. */
    fun start(
        codecName: String,
        lossless: Boolean,
    ) {
        handler.post {
            maxWaiting = if (lossless) MAX_WAITING_LOSSLESS else MAX_WAITING
            mime =
                when (codecName) {
                    "h264" -> MimeTypes.VIDEO_H264
                    "hevc" -> MimeTypes.VIDEO_H265
                    "vp8" -> MimeTypes.VIDEO_VP8
                    "vp9" -> MimeTypes.VIDEO_VP9
                    else -> null
                }
        }
    }

    fun offer(frame: MirrorFrame) {
        handler.post { accept(frame) }
    }

    /** Switches the output; the previous surface is unused once this returns. */
    fun setSurface(next: Surface?) {
        val done = CountDownLatch(1)
        val posted =
            handler.post {
                if (surface !== next) {
                    releaseCodec()
                    surface = next
                    if (next != null) requestKeyFrame()
                }
                done.countDown()
            }
        if (posted) done.await(SURFACE_TIMEOUT_MS, TimeUnit.MILLISECONDS)
    }

    fun release() {
        handler.post {
            Log.i(TAG, "video ended: $shown frames shown, $late too late")
            releaseCodec()
            thread.quit()
        }
    }

    private fun accept(frame: MirrorFrame) {
        if (needsKeyFrame && !frame.keyFrame) return
        if (surface == null) return
        val active = codec ?: createCodec() ?: return
        if (waiting.size >= maxWaiting) {
            Log.w(TAG, "video decoder is behind; waiting for a key frame")
            waiting.clear()
            needsKeyFrame = true
            requestKeyFrame()
            return
        }
        needsKeyFrame = false
        waiting.addLast(frame)
        feed(active)
    }

    private fun createCodec(): MediaCodec? {
        val type = mime ?: return null
        return try {
            val decoder =
                checkNotNull(DebugCodecSelector.getDecoderInfos(type, false, false).firstOrNull()) {
                    "no decoder for $type"
                }
            Log.i(TAG, "decoding with ${decoder.name}")
            val format =
                MediaFormat.createVideoFormat(type, MAX_WIDTH, MAX_HEIGHT).apply {
                    setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, MAX_INPUT_SIZE)
                    // Rotating the phone changes the size in mid-stream.
                    if (decoder.adaptive) {
                        setInteger(MediaFormat.KEY_MAX_WIDTH, MAX_WIDTH)
                        setInteger(MediaFormat.KEY_MAX_HEIGHT, MAX_HEIGHT)
                    }
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                        setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
                    }
                    setInteger(MediaFormat.KEY_PRIORITY, 0)
                }
            val created = MediaCodec.createByCodecName(decoder.name)
            codec = created
            created.setCallback(callback, handler)
            created.configure(format, surface, null, 0)
            created.start()
            created
        } catch (error: IllegalStateException) {
            onCodecError(error)
            null
        } catch (error: IllegalArgumentException) {
            onCodecError(error)
            null
        } catch (error: java.io.IOException) {
            onCodecError(error)
            null
        }
    }

    private fun feed(active: MediaCodec) {
        while (waiting.isNotEmpty() && freeInputs.isNotEmpty()) {
            val frame = waiting.removeFirst()
            val index = freeInputs.removeFirst()
            val buffer = active.getInputBuffer(index)
            if (buffer == null || buffer.capacity() < frame.data.size) {
                onCodecError(IllegalStateException("frame of ${frame.data.size} bytes does not fit"))
                return
            }
            buffer.clear()
            buffer.put(frame.data)
            // The due time travels through the decoder as the timestamp.
            val timeUs = maxOf(frame.dueNs / NS_PER_US, lastQueuedUs + 1)
            lastQueuedUs = timeUs
            active.queueInputBuffer(index, 0, frame.data.size, timeUs, 0)
        }
    }

    private val callback =
        object : MediaCodec.Callback() {
            override fun onInputBufferAvailable(
                codec: MediaCodec,
                index: Int,
            ) {
                if (codec !== this@MirrorVideo.codec) return
                freeInputs.addLast(index)
                guarded { feed(codec) }
            }

            override fun onOutputBufferAvailable(
                codec: MediaCodec,
                index: Int,
                info: MediaCodec.BufferInfo,
            ) {
                if (codec !== this@MirrorVideo.codec) return
                val dueNs = info.presentationTimeUs * NS_PER_US + delay.ns
                val leadMs = (dueNs - System.nanoTime()) / NS_PER_MS - RELEASE_AHEAD_MS
                handler.postDelayed({ show(codec, index, dueNs) }, leadMs.coerceIn(0, MAX_HOLD_MS))
            }

            override fun onOutputFormatChanged(
                codec: MediaCodec,
                format: MediaFormat,
            ) {
                if (codec !== this@MirrorVideo.codec) return
                reportSize(format)
            }

            override fun onError(
                codec: MediaCodec,
                error: MediaCodec.CodecException,
            ) {
                if (codec === this@MirrorVideo.codec) onCodecError(error)
            }
        }

    private fun show(
        active: MediaCodec,
        index: Int,
        dueNs: Long,
    ) {
        if (active !== codec) return
        guarded {
            if (System.nanoTime() - dueNs > LATE_NS) late++
            active.releaseOutputBuffer(index, maxOf(dueNs, System.nanoTime()))
            shown++
            failures = 0
            if (!firstFrameShown) {
                firstFrameShown = true
                onFirstFrame()
            }
        }
    }

    private fun reportSize(format: MediaFormat) {
        val cropped = format.containsKey(CROP_RIGHT) && format.containsKey(CROP_BOTTOM)
        val width =
            if (cropped) {
                format.getInteger(CROP_RIGHT) - format.getInteger(CROP_LEFT) + 1
            } else {
                format.getInteger(MediaFormat.KEY_WIDTH)
            }
        val height =
            if (cropped) {
                format.getInteger(CROP_BOTTOM) - format.getInteger(CROP_TOP) + 1
            } else {
                format.getInteger(MediaFormat.KEY_HEIGHT)
            }
        Log.i(TAG, "video size ${width}x$height")
        onSize(width, height)
    }

    private inline fun guarded(action: () -> Unit) {
        try {
            action()
        } catch (error: IllegalStateException) {
            onCodecError(error)
        }
    }

    private fun onCodecError(error: Exception) {
        Log.w(TAG, "video decoder failed", error)
        releaseCodec()
        failures++
        if (failures >= MAX_FAILURES) onFailure(error) else requestKeyFrame()
    }

    private fun releaseCodec() {
        codec?.let { old -> runCatching { old.release() }.onFailure { Log.w(TAG, "releasing the decoder failed", it) } }
        codec = null
        waiting.clear()
        freeInputs.clear()
        needsKeyFrame = true
        firstFrameShown = false
    }

    private companion object {
        const val TAG = "castunion-mirror"
        const val MAX_WIDTH = 1920
        const val MAX_HEIGHT = 1080
        const val MAX_INPUT_SIZE = 2 * 1024 * 1024
        const val MAX_WAITING = 60
        const val MAX_WAITING_LOSSLESS = 20_000
        const val MAX_FAILURES = 5
        const val SURFACE_TIMEOUT_MS = 1_000L

        // The display needs a frame shortly before it is due, not at that moment.
        const val RELEASE_AHEAD_MS = 25L
        const val MAX_HOLD_MS = 1_000L
        const val LATE_NS = 50_000_000L
        const val NS_PER_US = 1_000L
        const val NS_PER_MS = 1_000_000L
        const val CROP_LEFT = "crop-left"
        const val CROP_RIGHT = "crop-right"
        const val CROP_TOP = "crop-top"
        const val CROP_BOTTOM = "crop-bottom"
    }
}
