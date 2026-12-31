package io.github.lolig4.castunion

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Bridge between [CastReceiverService], which owns the receiver, and the
 * dashboard, which shows the YouTube TV code for the built-in player.
 */
object TvCode {
    @Volatile
    private var source: (() -> String?)? = null

    /** Set while the built-in player's receiver is running. */
    fun setSource(source: (() -> String?)?) {
        this.source = source
    }

    /** Requests a new code; null if the receiver or YouTube is unavailable. */
    suspend fun request(): String? =
        withContext(Dispatchers.IO) {
            // The receiver may be closed while the request is on its way.
            runCatching { source?.invoke() }.getOrNull()
        }
}
