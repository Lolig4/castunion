package io.github.lolig4.castunion

import android.os.SystemClock
import android.util.Log
import androidx.annotation.OptIn
import androidx.media3.common.MimeTypes
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.mediacodec.MediaCodecInfo
import androidx.media3.exoplayer.mediacodec.MediaCodecSelector

/**
 * Default decoder choice, or software video decoders first while the
 * `debug.castunion.swdecode` system property is `1`.
 *
 * Some TV chips (Amlogic) decode into buffers only their display hardware can
 * read, so screen capture such as scrcpy shows green instead of the video.
 * Takes effect with the next video: `adb shell setprop debug.castunion.swdecode 1`.
 */
@OptIn(UnstableApi::class)
object DebugCodecSelector : MediaCodecSelector {
    private const val TAG = "castunion"
    private const val PROPERTY = "debug.castunion.swdecode"

    // Media3 asks about a dozen times per video, and each read starts a process.
    private const val CACHE_MS = 3_000L

    private var softwareFirst = false
    private var readAt = -CACHE_MS

    override fun getDecoderInfos(
        mimeType: String,
        requiresSecureDecoder: Boolean,
        requiresTunnelingDecoder: Boolean,
    ): List<MediaCodecInfo> {
        val decoders =
            MediaCodecSelector.DEFAULT.getDecoderInfos(
                mimeType,
                requiresSecureDecoder,
                requiresTunnelingDecoder,
            )
        if (!MimeTypes.isVideo(mimeType) || !softwareRequested()) return decoders
        return decoders.sortedBy { it.hardwareAccelerated }
    }

    @Synchronized
    private fun softwareRequested(): Boolean {
        val now = SystemClock.elapsedRealtime()
        if (now - readAt >= CACHE_MS) {
            softwareFirst = readProperty() == "1"
            readAt = now
            if (softwareFirst) Log.i(TAG, "$PROPERTY=1: preferring software video decoders")
        }
        return softwareFirst
    }

    private fun readProperty(): String? =
        runCatching {
            val process = ProcessBuilder("/system/bin/getprop", PROPERTY).start()
            process.inputStream.bufferedReader().use { it.readText().trim() }
        }.getOrNull()
}
