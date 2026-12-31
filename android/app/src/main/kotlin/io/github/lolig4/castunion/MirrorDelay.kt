package io.github.lolig4.castunion

import java.util.concurrent.atomic.AtomicLong

/**
 * How much later than planned a mirrored screen plays.
 *
 * Some phones send sound so late that it cannot make its moment. Picture and sound
 * then wait together, which keeps them in step without cutting the sound.
 */
class MirrorDelay {
    private val delay = AtomicLong()

    val ns: Long get() = delay.get()

    /** Returns false once the limit is reached. */
    fun extend(byNs: Long): Boolean {
        val before = delay.get()
        delay.set((before + byNs).coerceAtMost(MAX_NS))
        return delay.get() > before
    }

    private companion object {
        const val MAX_NS = 600_000_000L
    }
}
