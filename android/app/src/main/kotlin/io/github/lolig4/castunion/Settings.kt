package io.github.lolig4.castunion

import android.content.Context
import androidx.core.content.edit
import java.util.UUID

/**
 * User settings backed by [android.content.SharedPreferences].
 *
 * Per-player Cast identities and their CastV2/eureka ports are now assigned
 * dynamically as players register, so only the device model, the shared
 * player-bridge port, and the built-in player's stable id are stored here.
 */
class Settings(
    context: Context,
) {
    private val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    val model: String
        get() = prefs.getString(KEY_MODEL, DEFAULT_MODEL) ?: DEFAULT_MODEL

    val playerPort: UShort
        get() = prefs.getInt(KEY_PLAYER_PORT, DEFAULT_PLAYER_PORT).toUShort()

    /**
     * Stable identifier for the built-in native Android TV player.
     *
     * Persisted once on first access so the Rust orchestrator derives the same
     * installation-scoped Cast device id across restarts.
     */
    fun nativePlayerId(): String {
        val existing = prefs.getString(KEY_NATIVE_PLAYER_ID, null)?.trim()
        if (!existing.isNullOrEmpty()) return existing
        val generated = "android-${UUID.randomUUID()}"
        prefs.edit { putString(KEY_NATIVE_PLAYER_ID, generated) }
        return generated
    }

    /**
     * Whether a TV code was ever shown, so a phone may be linked by it. YouTube
     * is then opened with the receiver, or that phone could not reach it.
     */
    var youtubeLinked: Boolean
        get() = prefs.getBoolean(KEY_YOUTUBE_LINKED, false)
        set(value) = prefs.edit { putBoolean(KEY_YOUTUBE_LINKED, value) }

    private companion object {
        const val PREFS = "castunion"
        const val KEY_MODEL = "model"
        const val KEY_PLAYER_PORT = "player_port"
        const val KEY_NATIVE_PLAYER_ID = "native_player_id"
        const val KEY_YOUTUBE_LINKED = "youtube_linked"

        const val DEFAULT_MODEL = "CastUnion"
        const val DEFAULT_PLAYER_PORT = 8010
    }
}
