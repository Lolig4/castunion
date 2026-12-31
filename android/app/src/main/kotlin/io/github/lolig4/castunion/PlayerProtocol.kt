package io.github.lolig4.castunion

import org.json.JSONArray
import org.json.JSONObject

/** Playback state tokens expected by `castunion-player-api` (`PlayerState`). */
enum class CastPlayerState(
    val wireName: String,
) {
    IDLE("IDLE"),
    PLAYING("PLAYING"),
    PAUSED("PAUSED"),
    BUFFERING("BUFFERING"),
}

/** Idle reason tokens expected by `castunion-player-api` (`IdleReason`). */
enum class CastIdleReason(
    val wireName: String,
) {
    CANCELLED("CANCELLED"),
    INTERRUPTED("INTERRUPTED"),
    FINISHED("FINISHED"),
    ERROR("ERROR"),
}

/** Stream type carried in `load` commands (`StreamType`). */
enum class StreamKind {
    BUFFERED,
    LIVE,
    NONE,
}

/** DRM configuration attached to a stream candidate (`DrmPayload`). */
data class DrmConfig(
    val system: String,
    val licenseUrl: String,
    val headers: Map<String, String> = emptyMap(),
)

/** One stream candidate in a `load` command (`PlaybackStreamPayload`). */
data class PlaybackStream(
    val url: String,
    val contentType: String,
    val drm: DrmConfig? = null,
    val headers: Map<String, String> = emptyMap(),
)

/** Media payload carried by a `load` command (`PlaybackMediaPayload`). */
data class PlaybackMedia(
    val streams: List<PlaybackStream>,
    val streamType: StreamKind = StreamKind.BUFFERED,
    val title: String? = null,
    val subtitle: String? = null,
    val durationSeconds: Double? = null,
    val autoplay: Boolean = true,
    val startTimeSeconds: Double = 0.0,
)

/** Commands received from the bridge over `/player` (`PlayerCommand`). */
sealed interface PlayerCommand {
    val sessionId: String

    data class Load(
        override val sessionId: String,
        val media: PlaybackMedia,
    ) : PlayerCommand

    data class Play(
        override val sessionId: String,
    ) : PlayerCommand

    data class Pause(
        override val sessionId: String,
    ) : PlayerCommand

    data class Seek(
        override val sessionId: String,
        val positionSeconds: Double,
    ) : PlayerCommand

    data class Stop(
        override val sessionId: String,
    ) : PlayerCommand

    data class Volume(
        override val sessionId: String,
        val level: Double,
        val muted: Boolean,
    ) : PlayerCommand
}

/** DRM capability advertised in the `register` frame (`DrmCapabilityPayload`). */
data class DrmCapabilityInfo(
    val system: String,
    val securityLevel: String? = null,
)

/** Resolution advertised in the `register` frame (`ResolutionPayload`). */
data class ResolutionInfo(
    val width: Int,
    val height: Int,
)

/** Complete player capability profile (`PlayerCapabilitiesPayload`). */
data class DeviceCapabilityProfile(
    val platform: String = "android",
    val drm: List<DrmCapabilityInfo> = emptyList(),
    val videoCodecs: List<String> = listOf("h264"),
    val audioCodecs: List<String> = listOf("aac"),
    val maxResolution: ResolutionInfo = ResolutionInfo(1920, 1080),
    val hdrFormats: List<String> = emptyList(),
    val frameRates: List<Int> = listOf(24, 25, 30, 50, 60),
    val subtitleFormats: List<String> = listOf("vtt", "ttml"),
    val hdcpLevel: String? = null,
)

/**
 * JSON codec for the castunion `/player` WebSocket wire protocol.
 *
 * Mirrors `crates/castunion-player-api/src/protocol.rs` (`#[serde(tag = "type")]`
 * with camelCase fields).
 */
object PlayerProtocol {
    fun encodeRegisterFrame(
        playerId: String,
        name: String,
        capabilities: DeviceCapabilityProfile,
    ): String {
        val drmArray = JSONArray()
        capabilities.drm.forEach { entry ->
            val obj = JSONObject().put("system", entry.system)
            entry.securityLevel?.let { obj.put("securityLevel", it) }
            drmArray.put(obj)
        }
        val capsJson =
            JSONObject()
                .put("platform", capabilities.platform)
                .put("drm", drmArray)
                .put("videoCodecs", JSONArray(capabilities.videoCodecs))
                .put("audioCodecs", JSONArray(capabilities.audioCodecs))
                .put(
                    "maxResolution",
                    JSONObject()
                        .put("width", capabilities.maxResolution.width)
                        .put("height", capabilities.maxResolution.height),
                ).put("hdrFormats", JSONArray(capabilities.hdrFormats))
                .put("frameRates", JSONArray(capabilities.frameRates))
                .put("subtitleFormats", JSONArray(capabilities.subtitleFormats))
        capabilities.hdcpLevel?.let { capsJson.put("hdcpLevel", it) }

        val playerJson =
            JSONObject()
                .put("playerId", playerId)
                .put("name", name)
                .put("capabilities", capsJson)

        return JSONObject()
            .put("type", "register")
            .put("player", playerJson)
            .toString()
    }

    fun encodeStateReport(
        sessionId: String,
        state: CastPlayerState,
        currentTimeSeconds: Double,
        durationSeconds: Double? = null,
        idleReason: CastIdleReason? = null,
    ): String {
        val safeTime = if (currentTimeSeconds.isFinite() && currentTimeSeconds >= 0.0) currentTimeSeconds else 0.0
        val payload =
            JSONObject()
                .put("type", "state")
                .put("sessionId", sessionId)
                .put("playerState", state.wireName)
                .put("currentTime", safeTime)
        if (durationSeconds != null && durationSeconds.isFinite() && durationSeconds > 0.0) {
            payload.put("duration", durationSeconds)
        }
        if (idleReason != null) {
            payload.put("idleReason", idleReason.wireName)
        }
        return payload.toString()
    }

    fun encodeErrorReport(
        sessionId: String,
        code: String,
        message: String,
    ): String =
        JSONObject()
            .put("type", "error")
            .put("sessionId", sessionId)
            .put("code", code)
            .put("message", message)
            .toString()

    /**
     * Parses a server frame into a [PlayerCommand], or returns `null` for
     * non-playback frames (`settingsSnapshot`, `settingsUpdateResult`) or
     * malformed payloads.
     */
    fun parseServerCommand(raw: String): PlayerCommand? {
        val obj = runCatching { JSONObject(raw) }.getOrNull() ?: return null
        val type = obj.optNullableString("type") ?: return null
        val sessionId = obj.optNullableString("sessionId") ?: return null
        return when (type) {
            "load" -> parseLoad(sessionId, obj.optJSONObject("media"))
            "play" -> PlayerCommand.Play(sessionId)
            "pause" -> PlayerCommand.Pause(sessionId)
            "seek" -> parseSeek(sessionId, obj)
            "stop" -> PlayerCommand.Stop(sessionId)
            "volume" -> parseVolume(sessionId, obj)
            else -> null
        }
    }

    private fun parseLoad(
        sessionId: String,
        mediaJson: JSONObject?,
    ): PlayerCommand.Load? {
        if (mediaJson == null) return null
        val streams = parseStreams(mediaJson.optJSONArray("streams"))
        val streamType =
            when (mediaJson.optNullableString("streamType")) {
                "LIVE" -> StreamKind.LIVE
                "NONE" -> StreamKind.NONE
                else -> StreamKind.BUFFERED
            }
        val media =
            PlaybackMedia(
                streams = streams,
                streamType = streamType,
                title = mediaJson.optNullableString("title"),
                subtitle = mediaJson.optNullableString("subtitle"),
                durationSeconds = mediaJson.optFiniteDouble("duration"),
                autoplay = mediaJson.optBoolean("autoplay", true),
                startTimeSeconds = mediaJson.optFiniteDouble("startTime") ?: 0.0,
            )
        return PlayerCommand.Load(sessionId = sessionId, media = media)
    }

    private fun parseStreams(array: JSONArray?): List<PlaybackStream> {
        if (array == null) return emptyList()
        val result = ArrayList<PlaybackStream>(array.length())
        for (i in 0 until array.length()) {
            val item = array.optJSONObject(i)
            val url = item?.optNullableString("url")
            if (item != null && url != null) {
                val contentType = item.optNullableString("contentType").orEmpty()
                val drm = parseDrm(item.optJSONObject("drm"))
                val headers = parseStringMap(item.optJSONObject("headers"))
                result.add(PlaybackStream(url = url, contentType = contentType, drm = drm, headers = headers))
            }
        }
        return result
    }

    private fun parseDrm(drmJson: JSONObject?): DrmConfig? {
        if (drmJson == null) return null
        val system = drmJson.optNullableString("system") ?: return null
        val licenseUrl = drmJson.optNullableString("licenseUrl") ?: return null
        val headers = parseStringMap(drmJson.optJSONObject("headers"))
        return DrmConfig(system = system, licenseUrl = licenseUrl, headers = headers)
    }

    private fun parseSeek(
        sessionId: String,
        obj: JSONObject,
    ): PlayerCommand.Seek? {
        val position = obj.optFiniteDouble("position") ?: return null
        return PlayerCommand.Seek(sessionId = sessionId, positionSeconds = position)
    }

    private fun parseVolume(
        sessionId: String,
        obj: JSONObject,
    ): PlayerCommand.Volume {
        val level = obj.optFiniteDouble("level") ?: 1.0
        val muted = obj.optBoolean("muted", false)
        return PlayerCommand.Volume(sessionId = sessionId, level = level, muted = muted)
    }

    private fun parseStringMap(obj: JSONObject?): Map<String, String> {
        if (obj == null) return emptyMap()
        val map = LinkedHashMap<String, String>(obj.length())
        val keys = obj.keys()
        while (keys.hasNext()) {
            val key = keys.next()
            val value = obj.optNullableString(key)
            if (key.isNotEmpty() && value != null) {
                map[key] = value
            }
        }
        return map
    }

    private fun JSONObject.optNullableString(key: String): String? {
        if (isNull(key)) return null
        val value = optString(key, "")
        return value.takeIf { it.isNotEmpty() }
    }

    private fun JSONObject.optFiniteDouble(key: String): Double? {
        if (isNull(key)) return null
        val value = optDouble(key, Double.NaN)
        return value.takeIf { it.isFinite() }
    }
}
