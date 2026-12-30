package com.vibecast.receiver

import android.content.Context
import android.hardware.display.DisplayManager
import android.media.MediaCodecList
import android.media.MediaDrm
import android.os.Build
import android.util.Log
import android.view.Display
import androidx.annotation.RequiresApi
import androidx.media3.common.C
import kotlin.math.roundToInt
import android.provider.Settings as AndroidSettings

/**
 * Probes real on-device Android media, DRM, and display capabilities for the
 * native player's `register` frame.
 *
 * Emits the neutral lowercase capability tokens expected by `vibecast-platform`
 * and bundled apps (`h264`, `hevc`, `vp9`, `av1`; `aac`, `ac3`, `eac3`, `opus`;
 * `hdr10`, `hlg`, `dolbyvision`; Widevine `L1`/`L2`/`L3`; HDCP `1.4`/`2.2`).
 */
object DeviceCapabilities {
    private const val TAG = "vibecast-caps"
    private const val DEFAULT_WIDTH = 1920
    private const val DEFAULT_HEIGHT = 1080
    private const val WIDEVINE_SYSTEM = "com.widevine.alpha"
    private const val CLEARKEY_SYSTEM = "org.w3.clearkey"

    private val VIDEO_MIME_MAP =
        listOf(
            "video/avc" to "h264",
            "video/hevc" to "hevc",
            "video/x-vnd.on2.vp9" to "vp9",
            "video/av01" to "av1",
        )

    private val AUDIO_MIME_MAP =
        listOf(
            "audio/mp4a-latm" to "aac",
            "audio/ac3" to "ac3",
            "audio/eac3" to "eac3",
            "audio/eac3-joc" to "eac3",
            "audio/opus" to "opus",
        )

    private val STANDARD_FRAME_RATES = listOf(24, 25, 30, 50, 60)

    /** Resolves a human-readable player name such as `SHIELD Android TV (TV)`. */
    fun friendlyPlayerName(context: Context): String {
        val globalName =
            runCatching {
                AndroidSettings.Global
                    .getString(
                        context.contentResolver,
                        AndroidSettings.Global.DEVICE_NAME,
                    )?.trim()
            }.getOrNull()
        val base =
            globalName?.takeIf { it.isNotEmpty() }
                ?: Build.MODEL?.trim()?.takeIf { it.isNotEmpty() }
                ?: context.getString(R.string.app_name)
        return if (base.endsWith("(TV)", ignoreCase = true)) base else "$base (TV)"
    }

    /** Probes decoders, DRM security level, display resolution, HDR, and HDCP. */
    fun probe(context: Context): DeviceCapabilityProfile {
        val (videoCodecs, audioCodecs) = probeCodecs()
        val (drmCaps, hdcpLevel) = probeDrmAndHdcp()
        val display = resolveDefaultDisplay(context)
        val maxResolution = probeMaxResolution(display)
        val hdrFormats = probeHdrFormats(display)
        val frameRates = probeFrameRates(display)

        return DeviceCapabilityProfile(
            platform = "android",
            drm = drmCaps,
            videoCodecs = videoCodecs,
            audioCodecs = audioCodecs,
            maxResolution = maxResolution,
            hdrFormats = hdrFormats,
            frameRates = frameRates,
            subtitleFormats = listOf("vtt", "ttml"),
            hdcpLevel = hdcpLevel,
        )
    }

    private fun probeCodecs(): Pair<List<String>, List<String>> {
        val video = LinkedHashSet<String>()
        val audio = LinkedHashSet<String>()
        val infos =
            runCatching { MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos }
                .getOrDefault(emptyArray())
        for (info in infos) {
            val isAlias = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q && info.isAlias
            if (info.isEncoder || isAlias) continue
            for (mime in info.supportedTypes) {
                val normalized = mime.lowercase()
                VIDEO_MIME_MAP.firstOrNull { it.first == normalized }?.let { video.add(it.second) }
                AUDIO_MIME_MAP.firstOrNull { it.first == normalized }?.let { audio.add(it.second) }
            }
        }
        val orderedVideo =
            VIDEO_MIME_MAP
                .map { it.second }
                .distinct()
                .filter { it in video }
                .ifEmpty { listOf("h264") }
        val orderedAudio =
            AUDIO_MIME_MAP
                .map { it.second }
                .distinct()
                .filter { it in audio }
                .ifEmpty { listOf("aac") }
        return orderedVideo to orderedAudio
    }

    private fun probeDrmAndHdcp(): Pair<List<DrmCapabilityInfo>, String?> {
        val drmList = mutableListOf<DrmCapabilityInfo>()
        var hdcpLevel: String? = null

        val widevineSupported =
            runCatching { MediaDrm.isCryptoSchemeSupported(C.WIDEVINE_UUID) }.getOrDefault(false)
        if (widevineSupported) {
            val (securityLevel, probedHdcp) = queryWidevineDetails()
            drmList.add(DrmCapabilityInfo(system = WIDEVINE_SYSTEM, securityLevel = securityLevel))
            hdcpLevel = probedHdcp
        }

        val clearKeySupported =
            runCatching { MediaDrm.isCryptoSchemeSupported(C.CLEARKEY_UUID) }.getOrDefault(false)
        if (clearKeySupported) {
            drmList.add(DrmCapabilityInfo(system = CLEARKEY_SYSTEM, securityLevel = null))
        }

        return drmList to hdcpLevel
    }

    private fun queryWidevineDetails(): Pair<String?, String?> {
        var drm: MediaDrm? = null
        return try {
            drm = MediaDrm(C.WIDEVINE_UUID)
            val rawLevel = runCatching { drm.getPropertyString("securityLevel") }.getOrNull()
            val normalizedLevel =
                when (rawLevel?.trim()?.uppercase()) {
                    "L1" -> "L1"
                    "L2" -> "L2"
                    "L3" -> "L3"
                    else -> null
                }
            val hdcp =
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                    queryHdcpLevel(drm)
                } else {
                    null
                }
            normalizedLevel to hdcp
        } catch (error: Exception) {
            Log.w(TAG, "Widevine property probe failed: ${error.javaClass.simpleName}")
            null to null
        } finally {
            drm?.let { closeDrm(it) }
        }
    }

    @RequiresApi(Build.VERSION_CODES.P)
    private fun queryHdcpLevel(drm: MediaDrm): String? {
        val connected = runCatching { drm.connectedHdcpLevel }.getOrDefault(MediaDrm.HDCP_LEVEL_UNKNOWN)
        val effective =
            if (connected == MediaDrm.HDCP_LEVEL_UNKNOWN || connected == MediaDrm.HDCP_NONE) {
                runCatching { drm.maxHdcpLevel }.getOrDefault(MediaDrm.HDCP_LEVEL_UNKNOWN)
            } else {
                connected
            }
        return when {
            effective >= MediaDrm.HDCP_V2_2 -> "2.2"
            effective >= MediaDrm.HDCP_V1 -> "1.4"
            else -> null
        }
    }

    private fun closeDrm(drm: MediaDrm) {
        runCatching {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                drm.close()
            } else {
                @Suppress("DEPRECATION")
                drm.release()
            }
        }
    }

    private fun resolveDefaultDisplay(context: Context): Display? {
        val manager = context.getSystemService(Context.DISPLAY_SERVICE) as? DisplayManager
        return manager?.getDisplay(Display.DEFAULT_DISPLAY)
    }

    private fun probeMaxResolution(display: Display?): ResolutionInfo {
        if (display == null) return ResolutionInfo(DEFAULT_WIDTH, DEFAULT_HEIGHT)
        val modes = runCatching { display.supportedModes.toList() }.getOrDefault(emptyList())
        val best =
            (modes + listOfNotNull(runCatching { display.mode }.getOrNull()))
                .maxByOrNull { it.physicalWidth.toLong() * it.physicalHeight.toLong() }
        if (best == null || best.physicalWidth <= 0 || best.physicalHeight <= 0) {
            return ResolutionInfo(DEFAULT_WIDTH, DEFAULT_HEIGHT)
        }
        val width = maxOf(best.physicalWidth, best.physicalHeight)
        val height = minOf(best.physicalWidth, best.physicalHeight)
        return ResolutionInfo(width = width, height = height)
    }

    private fun probeHdrFormats(display: Display?): List<String> {
        if (display == null) return emptyList()
        val types =
            runCatching {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                    display.mode.supportedHdrTypes
                } else {
                    @Suppress("DEPRECATION")
                    display.hdrCapabilities?.supportedHdrTypes
                }
            }.getOrNull() ?: return emptyList()

        val formats = LinkedHashSet<String>()
        for (type in types) {
            when (type) {
                Display.HdrCapabilities.HDR_TYPE_HDR10 -> formats.add("hdr10")
                Display.HdrCapabilities.HDR_TYPE_HLG -> formats.add("hlg")
                Display.HdrCapabilities.HDR_TYPE_DOLBY_VISION -> formats.add("dolbyvision")
                else -> {
                    if (
                        Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q &&
                        type == Display.HdrCapabilities.HDR_TYPE_HDR10_PLUS
                    ) {
                        formats.add("hdr10")
                    }
                }
            }
        }
        return formats.toList()
    }

    private fun probeFrameRates(display: Display?): List<Int> {
        if (display == null) return STANDARD_FRAME_RATES
        val maxRefresh =
            runCatching {
                display.supportedModes.maxOfOrNull { it.refreshRate } ?: display.mode.refreshRate
            }.getOrDefault(60f).roundToInt()
        val rates = STANDARD_FRAME_RATES.toMutableList()
        if (maxRefresh >= 119) {
            rates.add(120)
        }
        return rates
    }
}
