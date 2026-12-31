package io.github.lolig4.castunion

import java.util.Locale
import kotlin.math.abs
import kotlin.math.roundToInt

/**
 * Escalating seek ladder for held D-pad / FF / REW keys:
 * 10s -> 30s -> 60s -> 120s -> 300s (cap).
 */
object SeekStepPolicy {
    private val LADDER_MS = longArrayOf(10_000L, 30_000L, 60_000L, 120_000L, 300_000L)

    fun stepFor(
        repeatCount: Int,
        forward: Boolean = true,
    ): Long {
        val index = (repeatCount / 5).coerceIn(0, LADDER_MS.size - 1)
        val magnitude = LADDER_MS[index]
        return if (forward) magnitude else -magnitude
    }
}

/** Cycles VOD playback speed through TV-friendly steps. */
object PlaybackSpeedPolicy {
    private val SPEEDS = floatArrayOf(0.75f, 1.0f, 1.25f, 1.5f, 2.0f)

    fun nextSpeed(current: Float): Float {
        val idx = SPEEDS.indexOfFirst { abs(it - current) < 0.02f }
        return if (idx < 0) 1.25f else SPEEDS[(idx + 1) % SPEEDS.size]
    }
}

/**
 * Tracks an in-flight D-pad seek target so rapid key repeats accumulate on top
 * of the last requested target rather than a stale playback position.
 */
class PendingSeekTracker(
    private val timeoutMs: Long = DEFAULT_TIMEOUT_MS,
    private val toleranceMs: Long = DEFAULT_TOLERANCE_MS,
    private val clockMs: () -> Long = System::currentTimeMillis,
) {
    private var pendingTargetMs: Long = -1L
    private var lastSeekAtMs: Long = 0L

    @Synchronized
    fun recordSeek(
        targetMs: Long,
        nowMs: Long = clockMs(),
    ) {
        pendingTargetMs = targetMs.coerceAtLeast(0L)
        lastSeekAtMs = nowMs
    }

    @Synchronized
    fun basePosition(
        reportedPositionMs: Long,
        nowMs: Long = clockMs(),
    ): Long {
        if (pendingTargetMs < 0L) return reportedPositionMs
        if (nowMs - lastSeekAtMs >= timeoutMs) {
            pendingTargetMs = -1L
            return reportedPositionMs
        }
        return pendingTargetMs
    }

    @Synchronized
    fun resolveDisplayPosition(
        reportedPositionMs: Long,
        nowMs: Long = clockMs(),
    ): Long {
        val target = pendingTargetMs
        if (target < 0L) return reportedPositionMs
        if (abs(reportedPositionMs - target) < toleranceMs || (nowMs - lastSeekAtMs) >= timeoutMs) {
            pendingTargetMs = -1L
            return reportedPositionMs
        }
        return target
    }

    @Synchronized
    fun clear() {
        pendingTargetMs = -1L
    }

    companion object {
        const val DEFAULT_TIMEOUT_MS = 2_000L
        const val DEFAULT_TOLERANCE_MS = 1_500L
    }
}

/** Formatting and progress calculation helpers for the TV playback OSD. */
object OsdFormatter {
    fun formatSeekDelta(deltaMs: Long): String {
        val sign = if (deltaMs >= 0) "+" else "-"
        val totalSec = abs(deltaMs) / 1000L
        return if (totalSec < 60L) {
            "$sign${totalSec}s"
        } else {
            val min = totalSec / 60L
            val sec = totalSec % 60L
            String.format(Locale.US, "%s%d:%02d", sign, min, sec)
        }
    }

    fun formatClock(ms: Long): String {
        val totalSec = ms.coerceAtLeast(0L) / 1000L
        val hours = totalSec / 3600L
        val minutes = (totalSec % 3600L) / 60L
        val seconds = totalSec % 60L
        return if (hours > 0L) {
            String.format(Locale.US, "%d:%02d:%02d", hours, minutes, seconds)
        } else {
            String.format(Locale.US, "%02d:%02d", minutes, seconds)
        }
    }

    fun progressPermille(
        positionMs: Long,
        durationMs: Long,
    ): Int {
        if (durationMs <= 0L) return 0
        val ratio = (positionMs.coerceAtLeast(0L) * 1000L) / durationMs
        return ratio.toInt().coerceIn(0, 1000)
    }

    fun formatSpeed(speed: Float): String {
        val scaled = (speed * 100f).roundToInt()
        return if (scaled % 10 == 0) {
            String.format(Locale.US, "%.1fx", scaled / 100.0)
        } else {
            String.format(Locale.US, "%.2fx", scaled / 100.0)
        }
    }
}
