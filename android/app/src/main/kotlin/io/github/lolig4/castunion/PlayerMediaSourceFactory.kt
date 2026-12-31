package io.github.lolig4.castunion

import android.content.Context
import android.media.MediaDrm
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.drm.DefaultDrmSessionManagerProvider
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.source.MediaSource
import java.util.UUID

/** Result of resolving a stream's optional DRM configuration into Media3 types. */
internal data class DrmBuildResult(
    val configuration: MediaItem.DrmConfiguration? = null,
    val errorCode: String? = null,
    val errorMessage: String? = null,
)

/**
 * Builds Media3 [MediaItem] and [MediaSource] instances for Cast `load` stream
 * candidates, wiring per-stream HTTP headers, MIME type hints, and DRM
 * (Widevine / PlayReady / ClearKey) license proxy configuration.
 */
@OptIn(UnstableApi::class)
internal object PlayerMediaSourceFactory {
    private const val HTTP_TIMEOUT_MS = 10_000
    private const val DRM_TIMEOUT_MS = 15_000

    fun buildDrmConfiguration(drm: DrmConfig?): DrmBuildResult {
        if (drm == null) return DrmBuildResult()
        val schemeUuid =
            mapDrmSchemeUuid(drm.system)
                ?: return DrmBuildResult(
                    errorCode = "DRM_UNSUPPORTED_SCHEME",
                    errorMessage = "Unsupported DRM key system: ${drm.system}",
                )
        val supported = runCatching { MediaDrm.isCryptoSchemeSupported(schemeUuid) }.getOrDefault(false)
        if (!supported) {
            return DrmBuildResult(
                errorCode = "DRM_UNSUPPORTED_SCHEME",
                errorMessage = "Device does not support DRM scheme: ${drm.system}",
            )
        }
        val builder =
            MediaItem.DrmConfiguration
                .Builder(schemeUuid)
                .setLicenseUri(drm.licenseUrl)
                .setForceDefaultLicenseUri(true)
        if (drm.headers.isNotEmpty()) {
            builder.setLicenseRequestHeaders(drm.headers)
        }
        return DrmBuildResult(configuration = builder.build())
    }

    fun createMediaSource(
        context: Context,
        stream: PlaybackStream,
        drmConfig: MediaItem.DrmConfiguration?,
    ): MediaSource {
        val mediaItem = buildMediaItem(stream, drmConfig)
        val httpFactory = buildHttpDataSourceFactory(stream.headers)
        val drmHttpFactory =
            DefaultHttpDataSource
                .Factory()
                .setAllowCrossProtocolRedirects(true)
                .setConnectTimeoutMs(DRM_TIMEOUT_MS)
                .setReadTimeoutMs(DRM_TIMEOUT_MS)
        val drmProvider =
            DefaultDrmSessionManagerProvider().apply {
                setDrmHttpDataSourceFactory(drmHttpFactory)
            }
        return DefaultMediaSourceFactory(DefaultDataSource.Factory(context, httpFactory))
            .setDrmSessionManagerProvider(drmProvider)
            .createMediaSource(mediaItem)
    }

    private fun buildMediaItem(
        stream: PlaybackStream,
        drmConfig: MediaItem.DrmConfiguration?,
    ): MediaItem {
        val builder = MediaItem.Builder().setUri(stream.url)
        resolveMimeType(stream.contentType, stream.url)?.let { builder.setMimeType(it) }
        drmConfig?.let { builder.setDrmConfiguration(it) }
        return builder.build()
    }

    private fun buildHttpDataSourceFactory(headers: Map<String, String>): DefaultHttpDataSource.Factory {
        val factory =
            DefaultHttpDataSource
                .Factory()
                .setAllowCrossProtocolRedirects(true)
                .setConnectTimeoutMs(HTTP_TIMEOUT_MS)
                .setReadTimeoutMs(HTTP_TIMEOUT_MS)
        if (headers.isEmpty()) return factory

        var userAgent: String? = null
        val filtered = LinkedHashMap<String, String>(headers.size)
        for ((key, value) in headers) {
            if (key.equals("User-Agent", ignoreCase = true)) {
                userAgent = value
            } else {
                filtered[key] = value
            }
        }
        userAgent?.let { factory.setUserAgent(it) }
        if (filtered.isNotEmpty()) {
            factory.setDefaultRequestProperties(filtered)
        }
        return factory
    }

    private fun mapDrmSchemeUuid(system: String): UUID? =
        when (system.trim().lowercase()) {
            "widevine", "com.widevine.alpha" -> C.WIDEVINE_UUID
            "playready", "com.microsoft.playready" -> C.PLAYREADY_UUID
            "clearkey", "org.w3.clearkey", "com.w3.clearkey" -> C.CLEARKEY_UUID
            else -> null
        }

    private fun resolveMimeType(
        contentType: String,
        url: String,
    ): String? {
        val cleaned = contentType.substringBefore(';').trim().lowercase()
        return when (cleaned) {
            "application/dash+xml" -> MimeTypes.APPLICATION_MPD
            "application/x-mpegurl",
            "application/vnd.apple.mpegurl",
            "audio/mpegurl",
            "audio/x-mpegurl",
            -> MimeTypes.APPLICATION_M3U8
            "application/vnd.ms-sstr+xml" -> MimeTypes.APPLICATION_SS
            "" -> inferMimeFromUrl(url)
            else -> cleaned
        }
    }

    private fun inferMimeFromUrl(url: String): String? {
        val path = url.substringBefore('?').substringBefore('#').lowercase()
        return when {
            path.endsWith(".mpd") -> MimeTypes.APPLICATION_MPD
            path.endsWith(".m3u8") -> MimeTypes.APPLICATION_M3U8
            else -> null
        }
    }
}
