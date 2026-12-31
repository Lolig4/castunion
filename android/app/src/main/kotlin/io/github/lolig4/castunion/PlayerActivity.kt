package io.github.lolig4.castunion

import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.KeyEvent
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.FrameLayout
import androidx.activity.ComponentActivity
import androidx.annotation.OptIn
import androidx.media3.common.util.UnstableApi
import androidx.media3.ui.PlayerView

/**
 * Fullscreen Media3 [PlayerView] host with an Android TV remote OSD
 * ([PlayerOsdOverlay]).
 *
 * Driven by [ExoPlayerController] via [NativePlayerBridge]:
 * - OK / Enter / Play-Pause toggles playback.
 * - Left / Right / Rewind / Fast-Forward perform debounced escalating seeks.
 * - Down cycles VOD playback speed.
 * - Up / Menu / Info reveals the OSD.
 * - Back dismisses the OSD while playing, or stops playback on a second press
 *   within 2 seconds.
 */
@OptIn(UnstableApi::class)
class PlayerActivity :
    ComponentActivity(),
    PlaybackUiListener {
    private lateinit var playerView: PlayerView
    private lateinit var nowPlaying: NowPlayingView
    private lateinit var osd: PlayerOsdOverlay

    private val ui = Handler(Looper.getMainLooper())
    private val seekTracker = PendingSeekTracker()

    private var lastRenderedState: CastPlayerState? = null
    private var osdBarsShown = false
    private var oledDimmed = false
    private var backArmUntilMs = 0L
    private var pendingSeekTargetMs = -1L
    private var seekAnchorPosMs = -1L

    private val hideCenterPill =
        Runnable {
            if (controller()?.currentState() != CastPlayerState.BUFFERING) {
                osd.fadeOutCenterPill()
            }
        }

    private val hideVolumeHud =
        Runnable {
            osd.fadeOutVolumeHud()
        }

    private val hideBars =
        Runnable {
            if (controller()?.currentState() == CastPlayerState.PLAYING) {
                osdBarsShown = false
                osd.hideBarsAnimated { !osdBarsShown }
            }
        }

    private val enterOledPauseDim =
        Runnable {
            if (controller()?.currentState() == CastPlayerState.PAUSED) {
                oledDimmed = true
                osd.dimForOledPause { oledDimmed }
            }
        }

    private val commitDebouncedSeek =
        Runnable {
            val target = pendingSeekTargetMs
            pendingSeekTargetMs = -1L
            seekAnchorPosMs = -1L
            if (target >= 0L) {
                controller()?.seekToMs(target)
            }
        }

    private val tickProgress =
        object : Runnable {
            override fun run() {
                refreshProgressUi()
                ui.postDelayed(this, PROGRESS_TICK_MS)
            }
        }

    private val finishIfStillIdle =
        Runnable {
            val state = controller()?.currentState()
            if (state == null || state == CastPlayerState.IDLE) {
                close()
            }
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        configureWindowFlags()

        val root =
            FrameLayout(this).apply {
                setBackgroundColor(Color.BLACK)
            }
        playerView =
            PlayerView(this).apply {
                layoutParams =
                    FrameLayout.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT,
                        ViewGroup.LayoutParams.MATCH_PARENT,
                    )
                useController = false
                artworkDisplayMode = PlayerView.ARTWORK_DISPLAY_MODE_OFF
                isFocusable = false
            }
        root.addView(playerView)
        nowPlaying = NowPlayingView(this)
        root.addView(nowPlaying)

        osd = PlayerOsdOverlay(this)
        osd.attachTo(root)
        setContentView(root)
    }

    override fun onStart() {
        super.onStart()
        val ctrl = controller()
        if (ctrl == null) {
            finish()
            return
        }
        ctrl.activityVisible = true
        ctrl.addUiListener(this)
        attachPlayerIfMissing()
        applyPlaybackState(ctrl.currentState(), fromLiveTransition = false)
        ui.post(tickProgress)
    }

    override fun onStop() {
        controller()?.let {
            // When finishing, a new player may be visible already.
            if (!isFinishing) it.activityVisible = false
            it.removeUiListener(this)
        }
        flushPendingSeekNow()
        cancelOledPauseDim()
        ui.removeCallbacks(tickProgress)
        playerView.player = null
        super.onStop()
    }

    /** Leaves at once; playback that starts meanwhile opens a new player. */
    private fun close() {
        controller()?.activityVisible = false
        finish()
    }

    override fun onDestroy() {
        ui.removeCallbacksAndMessages(null)
        super.onDestroy()
    }

    override fun onPlaybackStateUpdated(state: CastPlayerState) {
        runOnUiThread {
            if (!isFinishing && !isDestroyed) {
                applyPlaybackState(state, fromLiveTransition = true)
            }
        }
    }

    override fun onVolumeUpdated(
        volumePercent: Int,
        muted: Boolean,
    ) {
        runOnUiThread {
            if (!isFinishing && !isDestroyed) {
                refreshProgressUi()
                osd.showVolume(volumePercent, muted)
                ui.removeCallbacks(hideVolumeHud)
                ui.postDelayed(hideVolumeHud, VOLUME_HUD_TIMEOUT_MS)
            }
        }
    }

    override fun onSessionEnded(mirrored: Boolean) {
        runOnUiThread {
            if (!isFinishing && !isDestroyed) {
                cancelPendingSeek()
                if (mirrored) close() else scheduleIdleFinish()
            }
        }
    }

    override fun onKeyDown(
        keyCode: Int,
        event: KeyEvent?,
    ): Boolean {
        val ctrl = controller() ?: return super.onKeyDown(keyCode, event)
        if (oledDimmed) {
            wakeFromOledPauseDim(ctrl)
            if (isOsdRevealKey(keyCode)) return true
        }
        return handleRemoteKey(ctrl, keyCode, event?.repeatCount ?: 0) || super.onKeyDown(keyCode, event)
    }

    // A TV remote delivers BACK as a key event; the predictive-back callback the
    // lint wants is for touch gestures and does not apply to a leanback player.
    @Suppress("GestureBackNavigation")
    private fun handleRemoteKey(
        ctrl: ExoPlayerController,
        keyCode: Int,
        repeatCount: Int,
    ): Boolean =
        when (keyCode) {
            KeyEvent.KEYCODE_DPAD_CENTER,
            KeyEvent.KEYCODE_ENTER,
            KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE,
            -> {
                flushPendingSeekNow()
                ctrl.togglePlayPause()
                true
            }
            KeyEvent.KEYCODE_MEDIA_PLAY -> {
                flushPendingSeekNow()
                ctrl.playFromUser()
                true
            }
            KeyEvent.KEYCODE_MEDIA_PAUSE -> {
                flushPendingSeekNow()
                ctrl.pauseFromUser()
                true
            }
            KeyEvent.KEYCODE_MEDIA_STOP -> {
                cancelPendingSeek()
                ctrl.stopFromUser()
                true
            }
            KeyEvent.KEYCODE_DPAD_UP,
            KeyEvent.KEYCODE_MENU,
            KeyEvent.KEYCODE_INFO,
            -> {
                val paused = ctrl.currentState() == CastPlayerState.PAUSED
                showOsdBars(persistent = ctrl.currentState() != CastPlayerState.PLAYING)
                if (paused) scheduleOledPauseDim()
                true
            }
            KeyEvent.KEYCODE_DPAD_DOWN -> {
                handleSpeedCycleKey(ctrl, repeatCount)
                true
            }
            KeyEvent.KEYCODE_DPAD_RIGHT,
            KeyEvent.KEYCODE_MEDIA_FAST_FORWARD,
            -> {
                handleSeekKey(ctrl, repeatCount, forward = true)
                true
            }
            KeyEvent.KEYCODE_DPAD_LEFT,
            KeyEvent.KEYCODE_MEDIA_REWIND,
            -> {
                handleSeekKey(ctrl, repeatCount, forward = false)
                true
            }
            KeyEvent.KEYCODE_BACK -> {
                handleBackKey(ctrl)
                true
            }
            else -> false
        }

    private fun handleSpeedCycleKey(
        ctrl: ExoPlayerController,
        repeatCount: Int,
    ) {
        if (repeatCount != 0) return
        val speed = ctrl.cyclePlaybackSpeed() ?: return
        showOsdBars(persistent = ctrl.currentState() != CastPlayerState.PLAYING)
        showTransientPill(
            iconRes = R.drawable.ic_osd_speed,
            iconTint = PlayerOsdOverlay.COLOR_ACCENT,
            mainText = OsdFormatter.formatSpeed(speed),
            subText = getString(R.string.osd_speed_label),
            durationMs = PILL_TIMEOUT_MS,
        )
    }

    private fun handleSeekKey(
        ctrl: ExoPlayerController,
        repeatCount: Int,
        forward: Boolean,
    ) {
        val snap = ctrl.snapshot()
        if (snap.isLive) return
        val deltaMs = SeekStepPolicy.stepFor(repeatCount, forward = forward)
        if (pendingSeekTargetMs < 0L) {
            seekAnchorPosMs = seekTracker.basePosition(snap.positionMs)
        }
        val base = if (pendingSeekTargetMs >= 0L) pendingSeekTargetMs else seekTracker.basePosition(snap.positionMs)
        val unclamped = (base + deltaMs).coerceAtLeast(0L)
        val target = if (snap.durationMs > 0L) unclamped.coerceAtMost(snap.durationMs) else unclamped

        pendingSeekTargetMs = target
        seekTracker.recordSeek(target)
        ui.removeCallbacks(commitDebouncedSeek)
        ui.postDelayed(commitDebouncedSeek, SEEK_DEBOUNCE_MS)

        val totalDelta = target - seekAnchorPosMs
        val deltaText = OsdFormatter.formatSeekDelta(if (totalDelta != 0L) totalDelta else deltaMs)
        val targetClock = OsdFormatter.formatClock(target)
        val subText =
            if (snap.durationMs > 0L) {
                getString(R.string.osd_clock_pair, targetClock, OsdFormatter.formatClock(snap.durationMs))
            } else {
                targetClock
            }

        showOsdBars(persistent = snap.state != CastPlayerState.PLAYING)
        if (snap.state == CastPlayerState.PAUSED) scheduleOledPauseDim()
        showTransientPill(
            iconRes = if (deltaMs >= 0L) R.drawable.ic_osd_ff else R.drawable.ic_osd_rw,
            iconTint = PlayerOsdOverlay.COLOR_ACCENT,
            mainText = deltaText,
            subText = subText,
            durationMs = SEEK_PILL_TIMEOUT_MS,
        )
        refreshProgressUi(overridePosMs = target)
    }

    private fun handleBackKey(ctrl: ExoPlayerController) {
        if (ctrl.currentState() == CastPlayerState.PLAYING && osdBarsShown) {
            ui.removeCallbacks(hideBars)
            osdBarsShown = false
            osd.hideBarsAnimated { !osdBarsShown }
            return
        }
        val now = SystemClock.elapsedRealtime()
        if (now < backArmUntilMs) {
            backArmUntilMs = 0L
            cancelPendingSeek()
            ctrl.stopFromUser()
            close()
            return
        }
        backArmUntilMs = now + BACK_CONFIRM_MS
        showTransientPill(
            iconRes = R.drawable.ic_osd_back,
            iconTint = PlayerOsdOverlay.COLOR_WARN_ACCENT,
            mainText = getString(R.string.osd_back_again),
            subText = getString(R.string.osd_back_again_sub),
            durationMs = BACK_CONFIRM_MS,
        )
    }

    private fun applyPlaybackState(
        state: CastPlayerState,
        fromLiveTransition: Boolean,
    ) {
        val previous = lastRenderedState
        lastRenderedState = state
        when (state) {
            CastPlayerState.IDLE -> {
                cancelPendingSeek()
                scheduleIdleFinish()
            }
            CastPlayerState.PAUSED -> {
                ui.removeCallbacks(finishIfStillIdle)
                attachPlayerIfMissing()
                updateKeepScreenOn(keepOn = false)
                osd.hideCenterPillNow()
                oledDimmed = false
                showOsdBars(persistent = true)
                scheduleOledPauseDim()
            }
            CastPlayerState.PLAYING -> {
                cancelPendingSeek()
                seekTracker.clear()
                ui.removeCallbacks(finishIfStillIdle)
                cancelOledPauseDim()
                updateKeepScreenOn(keepOn = true)
                attachPlayerIfMissing()
                showOsdBars(persistent = false)
                if (fromLiveTransition && previous == CastPlayerState.PAUSED) {
                    showTransientPill(
                        iconRes = R.drawable.ic_osd_play,
                        iconTint = PlayerOsdOverlay.COLOR_ACCENT,
                        mainText = getString(R.string.osd_playing),
                        subText = currentClockSummary(),
                        durationMs = PILL_TIMEOUT_MS,
                    )
                } else {
                    osd.hideCenterPillNow()
                }
            }
            CastPlayerState.BUFFERING -> {
                cancelPendingSeek()
                seekTracker.clear()
                ui.removeCallbacks(finishIfStillIdle)
                cancelOledPauseDim()
                updateKeepScreenOn(keepOn = true)
                attachPlayerIfMissing()
                showOsdBars(persistent = true)
                ui.removeCallbacks(hideCenterPill)
                osd.showBuffering(controller()?.snapshot()?.title.orEmpty())
            }
        }
    }

    private fun refreshProgressUi(overridePosMs: Long? = null) {
        attachPlayerIfMissing()
        val snap = controller()?.snapshot() ?: return
        val pos = overridePosMs ?: seekTracker.resolveDisplayPosition(snap.positionMs)
        nowPlaying.render(snap.nowPlaying)
        osd.render(snap, pos)
    }

    private fun currentClockSummary(): String {
        val snap = controller()?.snapshot() ?: return ""
        val pos = OsdFormatter.formatClock(snap.positionMs)
        return if (snap.isLive) {
            getString(R.string.osd_watched_format, pos)
        } else {
            getString(R.string.osd_clock_pair, pos, OsdFormatter.formatClock(snap.durationMs))
        }
    }

    private fun showOsdBars(persistent: Boolean) {
        osdBarsShown = true
        osd.showBarsNow()
        refreshProgressUi()
        ui.removeCallbacks(hideBars)
        if (!persistent) {
            ui.postDelayed(hideBars, BAR_TIMEOUT_MS)
        }
    }

    private fun showTransientPill(
        iconRes: Int,
        iconTint: Int,
        mainText: String,
        subText: String,
        durationMs: Long,
    ) {
        osd.showCenterMessage(iconRes, iconTint, mainText, subText)
        ui.removeCallbacks(hideCenterPill)
        ui.postDelayed(hideCenterPill, durationMs)
    }

    private fun attachPlayerIfMissing() {
        val activePlayer = controller()?.currentPlayer
        if (playerView.player !== activePlayer) {
            playerView.player = activePlayer
        }
    }

    private fun scheduleIdleFinish() {
        ui.removeCallbacks(finishIfStillIdle)
        ui.postDelayed(finishIfStillIdle, SWITCH_GRACE_MS)
    }

    private fun scheduleOledPauseDim() {
        ui.removeCallbacks(enterOledPauseDim)
        ui.postDelayed(enterOledPauseDim, OLED_PAUSE_DIM_MS)
    }

    private fun cancelOledPauseDim() {
        ui.removeCallbacks(enterOledPauseDim)
        oledDimmed = false
    }

    private fun wakeFromOledPauseDim(ctrl: ExoPlayerController) {
        cancelOledPauseDim()
        val paused = ctrl.currentState() == CastPlayerState.PAUSED
        showOsdBars(persistent = paused)
        if (paused) scheduleOledPauseDim()
    }

    private fun flushPendingSeekNow() {
        val target = pendingSeekTargetMs
        if (target >= 0L) {
            ui.removeCallbacks(commitDebouncedSeek)
            pendingSeekTargetMs = -1L
            seekAnchorPosMs = -1L
            controller()?.seekToMs(target)
        }
    }

    private fun cancelPendingSeek() {
        ui.removeCallbacks(commitDebouncedSeek)
        pendingSeekTargetMs = -1L
        seekAnchorPosMs = -1L
    }

    private fun configureWindowFlags() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
            setShowWhenLocked(true)
            setTurnScreenOn(true)
        } else {
            @Suppress("DEPRECATION")
            window.addFlags(
                WindowManager.LayoutParams.FLAG_SHOW_WHEN_LOCKED or
                    WindowManager.LayoutParams.FLAG_TURN_SCREEN_ON,
            )
        }
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }

    private fun updateKeepScreenOn(keepOn: Boolean) {
        if (keepOn) {
            window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        } else {
            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        }
    }

    private fun isOsdRevealKey(keyCode: Int): Boolean =
        keyCode == KeyEvent.KEYCODE_DPAD_UP ||
            keyCode == KeyEvent.KEYCODE_MENU ||
            keyCode == KeyEvent.KEYCODE_INFO

    private fun controller(): ExoPlayerController? = NativePlayerBridge.controller

    companion object {
        private const val PROGRESS_TICK_MS = 250L
        private const val BAR_TIMEOUT_MS = 3_000L
        private const val PILL_TIMEOUT_MS = 1_300L
        private const val SEEK_PILL_TIMEOUT_MS = 1_500L
        private const val SEEK_DEBOUNCE_MS = 380L
        private const val BACK_CONFIRM_MS = 2_000L
        private const val VOLUME_HUD_TIMEOUT_MS = 1_400L
        private const val OLED_PAUSE_DIM_MS = 60_000L
        private const val SWITCH_GRACE_MS = 1_500L
    }
}
