package io.github.lolig4.castunion

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.util.Log
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.math.roundToLong

/** Immutable playback snapshot rendered by [PlayerActivity] and its OSD. */
data class PlaybackSnapshot(
    val title: String = "",
    val state: CastPlayerState = CastPlayerState.IDLE,
    val positionMs: Long = 0L,
    val durationMs: Long = 0L,
    val bufferedPositionMs: Long = 0L,
    val isLive: Boolean = false,
    val playbackSpeed: Float = 1.0f,
    val muted: Boolean = false,
    val nowPlaying: NowPlaying? = null,
)

/** Listener notified on the main thread when playback or volume state changes. */
interface PlaybackUiListener {
    fun onPlaybackStateUpdated(state: CastPlayerState)

    fun onVolumeUpdated(
        volumePercent: Int,
        muted: Boolean,
    )

    /** With [mirrored] a screen was shown, so nothing is left to see. */
    fun onSessionEnded(mirrored: Boolean)
}

/**
 * Media3 [ExoPlayer] controller driven by [NativePlayer] commands and TV remote
 * input from [PlayerActivity].
 *
 * All [ExoPlayer] operations run on the main looper; command entry points are
 * safe to call from any thread (such as OkHttp's WebSocket reader thread).
 */
@OptIn(UnstableApi::class)
class ExoPlayerController(
    private val context: Context,
    private val onStateReport: (String) -> Unit,
    private val onErrorReport: (String) -> Unit,
) {
    private val mainHandler = Handler(Looper.getMainLooper())
    private val uiListeners = CopyOnWriteArrayList<PlaybackUiListener>()

    @Volatile
    private var player: Player? = null

    @Volatile
    private var released = false

    @Volatile
    var activityVisible: Boolean = false

    // Session state, mutated exclusively on the main looper.
    private var activeSessionId: String? = null
    private var activeMedia: PlaybackMedia? = null
    private var candidateIndex: Int = 0
    private var hasBecomeReadyForCandidate: Boolean = false
    private var lastStateKey: String = ""
    private var currentCastState: CastPlayerState = CastPlayerState.IDLE
    private var volumeLevel: Float = 1.0f
    private var muted: Boolean = false
    private var playbackSpeed: Float = 1.0f

    private val stateTicker =
        object : Runnable {
            override fun run() {
                if (released || activeSessionId == null) return
                reportCurrentState(force = false)
                mainHandler.postDelayed(this, STATE_TICK_MS)
            }
        }

    val currentPlayer: Player?
        get() = player

    fun addUiListener(listener: PlaybackUiListener) {
        uiListeners.addIfAbsent(listener)
    }

    fun removeUiListener(listener: PlaybackUiListener) {
        uiListeners.remove(listener)
    }

    fun currentState(): CastPlayerState = currentCastState

    fun snapshot(): PlaybackSnapshot {
        val exo = player
        val media = activeMedia
        val nowPlaying = (exo as? MirrorPlayer)?.nowPlaying
        val live = exo?.isCurrentMediaItemLive == true || media?.streamType == StreamKind.LIVE
        val posMs = exo?.currentPosition?.coerceAtLeast(0L) ?: 0L
        val exoDur = exo?.duration ?: C.TIME_UNSET
        val mediaDurMs =
            media
                ?.durationSeconds
                ?.takeIf { it.isFinite() && it > 0.0 }
                ?.times(1000.0)
                ?.toLong() ?: 0L
        val durMs =
            when {
                live -> 0L
                exoDur > 0L && exoDur != C.TIME_UNSET -> exoDur
                else -> mediaDurMs
            }
        val bufMs = exo?.bufferedPosition?.coerceAtLeast(0L) ?: 0L
        val title =
            nowPlaying?.title
                ?: media?.title?.takeIf { it.isNotBlank() }
                ?: context.getString(R.string.app_name)
        return PlaybackSnapshot(
            title = title,
            state = currentCastState,
            positionMs = posMs,
            durationMs = durMs,
            bufferedPositionMs = bufMs,
            isLive = live,
            playbackSpeed = playbackSpeed,
            muted = muted,
            nowPlaying = nowPlaying,
        )
    }

    fun handleCommand(command: PlayerCommand) {
        mainHandler.post {
            if (released) return@post
            when (command) {
                is PlayerCommand.Load -> handleLoadOnMain(command)
                is PlayerCommand.Play -> handlePlayOnMain(command.sessionId)
                is PlayerCommand.Pause -> handlePauseOnMain(command.sessionId)
                is PlayerCommand.Seek -> handleSeekOnMain(command.sessionId, command.positionSeconds)
                is PlayerCommand.Stop -> handleStopOnMain(command.sessionId)
                is PlayerCommand.Volume -> handleVolumeOnMain(command)
            }
        }
    }

    fun togglePlayPause() {
        mainHandler.post {
            val exo = player ?: return@post
            if (activeSessionId == null) return@post
            if (exo.playWhenReady && exo.playbackState != Player.STATE_ENDED) {
                exo.pause()
            } else {
                exo.play()
            }
            reportCurrentState(force = true)
        }
    }

    fun playFromUser() {
        mainHandler.post {
            if (activeSessionId == null) return@post
            player?.play()
            reportCurrentState(force = true)
        }
    }

    fun pauseFromUser() {
        mainHandler.post {
            if (activeSessionId == null) return@post
            player?.pause()
            reportCurrentState(force = true)
        }
    }

    fun seekToMs(positionMs: Long) {
        mainHandler.post {
            val exo = player ?: return@post
            if (activeSessionId == null) return@post
            exo.seekTo(positionMs.coerceAtLeast(0L))
            reportCurrentState(force = true)
        }
    }

    fun cyclePlaybackSpeed(): Float? {
        val exo = player ?: return null
        if (activeSessionId == null || snapshot().isLive) return null
        val next = PlaybackSpeedPolicy.nextSpeed(playbackSpeed)
        playbackSpeed = next
        exo.setPlaybackSpeed(next)
        return next
    }

    fun stopFromUser() {
        mainHandler.post {
            val sessionId = activeSessionId ?: return@post
            stopPlaybackOnMain(sessionId, CastIdleReason.CANCELLED)
            notifySessionEnded()
        }
    }

    fun release() {
        released = true
        mainHandler.post {
            mainHandler.removeCallbacks(stateTicker)
            activeSessionId = null
            activeMedia = null
            player?.release()
            player = null
        }
    }

    private fun handleLoadOnMain(command: PlayerCommand.Load) {
        val streams = command.media.streams.filter { it.url.isNotBlank() }
        if (streams.isEmpty()) {
            sendError(command.sessionId, "PLAYBACK_INVALID_LOAD", "Missing streams in load command.")
            return
        }
        val previousSession = activeSessionId
        if (previousSession != null && previousSession != command.sessionId) {
            stopPlaybackOnMain(previousSession, CastIdleReason.INTERRUPTED)
        }

        activeSessionId = command.sessionId
        activeMedia = command.media.copy(streams = streams)
        candidateIndex = 0
        hasBecomeReadyForCandidate = false
        lastStateKey = ""
        playbackSpeed = 1.0f

        updateCastState(CastPlayerState.BUFFERING)
        sendState(command.sessionId, CastPlayerState.BUFFERING, idleReason = null, force = true)
        startStateTicker()
        launchPlayerActivity()
        prepareCandidateOnMain(0)
    }

    private fun prepareCandidateOnMain(index: Int) {
        val sessionId = activeSessionId ?: return
        val media = activeMedia ?: return
        if (index >= media.streams.size) {
            failSessionOnMain(sessionId, "PLAYBACK_LOAD_FAILED", "No stream candidates could be loaded.")
            return
        }

        candidateIndex = index
        hasBecomeReadyForCandidate = false
        val stream = media.streams[index]
        Log.i(
            TAG,
            "loading candidate ${index + 1}/${media.streams.size} mime=${stream.contentType.ifEmpty { "auto" }} " +
                "drm=${stream.drm?.system ?: "none"}",
        )

        if (stream.contentType == MirrorPlayer.CONTENT_TYPE) {
            startMirroringOnMain(stream.url)
            return
        }

        val drmResult = PlayerMediaSourceFactory.buildDrmConfiguration(stream.drm)
        if (drmResult.errorCode != null) {
            if (index + 1 < media.streams.size) {
                Log.w(TAG, "skipping candidate ${index + 1}: ${drmResult.errorCode}")
                prepareCandidateOnMain(index + 1)
            } else {
                failSessionOnMain(sessionId, drmResult.errorCode, drmResult.errorMessage.orEmpty())
            }
            return
        }

        val exo = obtainPlayer()
        val mediaSource = PlayerMediaSourceFactory.createMediaSource(context, stream, drmResult.configuration)
        val startMs =
            if (media.startTimeSeconds.isFinite() && media.startTimeSeconds > 0.0) {
                (media.startTimeSeconds * 1000.0).toLong()
            } else {
                C.TIME_UNSET
            }

        exo.setPlaybackSpeed(playbackSpeed)
        exo.volume = if (muted) 0f else volumeLevel
        exo.setMediaSource(mediaSource, startMs)
        exo.playWhenReady = media.autoplay
        exo.prepare()
    }

    private fun startMirroringOnMain(url: String) {
        player?.release()
        val mirror = MirrorPlayer(url)
        player = mirror
        mirror.addListener(playerListener)
        mirror.volume = if (muted) 0f else volumeLevel
        mirror.prepare()
    }

    private fun handlePlayOnMain(sessionId: String) {
        if (sessionId != activeSessionId) return
        player?.play()
        reportCurrentState(force = true)
    }

    private fun handlePauseOnMain(sessionId: String) {
        if (sessionId != activeSessionId) return
        player?.pause()
        reportCurrentState(force = true)
    }

    private fun handleSeekOnMain(
        sessionId: String,
        positionSeconds: Double,
    ) {
        if (sessionId != activeSessionId) return
        if (positionSeconds.isFinite()) {
            player?.seekTo((positionSeconds * 1000.0).toLong().coerceAtLeast(0L))
        }
        reportCurrentState(force = true)
    }

    private fun handleStopOnMain(sessionId: String) {
        if (sessionId != activeSessionId) return
        val mirrored = player is MirrorPlayer
        stopPlaybackOnMain(sessionId, CastIdleReason.CANCELLED)
        notifySessionEnded(mirrored)
    }

    private fun handleVolumeOnMain(command: PlayerCommand.Volume) {
        if (command.sessionId != activeSessionId) return
        val level = if (command.level.isFinite()) command.level.toFloat().coerceIn(0f, 1f) else volumeLevel
        // The hub repeats the volume after every load; only a real change is worth showing.
        if (level == volumeLevel && command.muted == muted) return
        volumeLevel = level
        muted = command.muted
        player?.volume = if (muted) 0f else volumeLevel
        val percent = (volumeLevel * 100f).toInt().coerceIn(0, 100)
        uiListeners.forEach { it.onVolumeUpdated(percent, muted) }
        reportCurrentState(force = true)
    }

    private fun stopPlaybackOnMain(
        sessionId: String,
        idleReason: CastIdleReason,
    ) {
        mainHandler.removeCallbacks(stateTicker)
        player?.let { active ->
            if (active is ExoPlayer) {
                active.stop()
                active.clearMediaItems()
            } else {
                active.release()
                player = null
            }
        }
        activeSessionId = null
        activeMedia = null
        lastStateKey = ""
        updateCastState(CastPlayerState.IDLE)
        sendState(sessionId, CastPlayerState.IDLE, idleReason = idleReason, force = true)
    }

    private fun failSessionOnMain(
        sessionId: String,
        code: String,
        message: String,
    ) {
        ReceiverLog.append("native player error [$code]: $message")
        sendError(sessionId, code, message)
        stopPlaybackOnMain(sessionId, CastIdleReason.ERROR)
        notifySessionEnded()
    }

    private fun obtainPlayer(): ExoPlayer =
        player as? ExoPlayer ?: buildPlayer().also { created ->
            player?.release()
            player = created
        }

    private fun buildPlayer(): ExoPlayer {
        val renderersFactory =
            DefaultRenderersFactory(context)
                .setEnableDecoderFallback(true)
                .setMediaCodecSelector(DebugCodecSelector)
        val audioAttributes =
            AudioAttributes
                .Builder()
                .setUsage(C.USAGE_MEDIA)
                .setContentType(C.AUDIO_CONTENT_TYPE_MOVIE)
                .build()
        return ExoPlayer
            .Builder(context, renderersFactory)
            .setAudioAttributes(audioAttributes, true)
            .build()
            .also { exo -> exo.addListener(playerListener) }
    }

    private val playerListener =
        object : Player.Listener {
            override fun onPlaybackStateChanged(playbackState: Int) {
                val sessionId = activeSessionId ?: return
                if (playbackState == Player.STATE_READY) {
                    hasBecomeReadyForCandidate = true
                }
                if (playbackState == Player.STATE_ENDED) {
                    mainHandler.removeCallbacks(stateTicker)
                    updateCastState(CastPlayerState.IDLE)
                    sendState(sessionId, CastPlayerState.IDLE, CastIdleReason.FINISHED, force = true)
                    notifySessionEnded()
                    return
                }
                reportCurrentState(force = true)
            }

            override fun onPlayWhenReadyChanged(
                playWhenReady: Boolean,
                reason: Int,
            ) {
                reportCurrentState(force = true)
            }

            override fun onIsPlayingChanged(isPlaying: Boolean) {
                reportCurrentState(force = true)
            }

            override fun onPositionDiscontinuity(
                oldPosition: Player.PositionInfo,
                newPosition: Player.PositionInfo,
                reason: Int,
            ) {
                if (reason == Player.DISCONTINUITY_REASON_SEEK) {
                    reportCurrentState(force = true)
                }
            }

            override fun onPlayerError(error: PlaybackException) {
                val sessionId = activeSessionId ?: return
                val media = activeMedia
                val code = classifyPlaybackError(error)
                val detail = error.errorCodeName
                Log.e(TAG, "ExoPlayer error $detail ($code)", error)

                if (!hasBecomeReadyForCandidate && media != null && candidateIndex + 1 < media.streams.size) {
                    Log.w(TAG, "candidate ${candidateIndex + 1} failed ($detail); trying next")
                    prepareCandidateOnMain(candidateIndex + 1)
                    return
                }
                failSessionOnMain(sessionId, code, "ExoPlayer $detail")
            }
        }

    private fun classifyPlaybackError(error: PlaybackException): String =
        when (error.errorCode) {
            in 6000..6999 -> "DRM_ERROR"
            in 2000..2999 -> "NETWORK_ERROR"
            in 3000..3999 -> "MANIFEST_ERROR"
            in 4000..4999 -> "DECODER_ERROR"
            else -> "PLAYBACK_LOAD_FAILED"
        }

    private fun reportCurrentState(force: Boolean) {
        val sessionId = activeSessionId ?: return
        val exo = player ?: return
        val state =
            when (exo.playbackState) {
                Player.STATE_ENDED -> {
                    updateCastState(CastPlayerState.IDLE)
                    sendState(sessionId, CastPlayerState.IDLE, CastIdleReason.FINISHED, force)
                    return
                }
                Player.STATE_BUFFERING -> CastPlayerState.BUFFERING
                Player.STATE_READY -> if (exo.playWhenReady) CastPlayerState.PLAYING else CastPlayerState.PAUSED
                else -> return
            }
        updateCastState(state)
        sendState(sessionId, state, idleReason = null, force = force)
    }

    private fun sendState(
        sessionId: String,
        state: CastPlayerState,
        idleReason: CastIdleReason?,
        force: Boolean,
    ) {
        val snap = snapshot()
        val currentSec = snap.positionMs / 1000.0
        val durationSec = if (!snap.isLive && snap.durationMs > 0L) snap.durationMs / 1000.0 else null
        val roundedTime = (currentSec * 10.0).roundToLong()
        val roundedDur = durationSec?.let { (it * 10.0).roundToLong().toString() } ?: "none"
        val key = "$sessionId|${state.wireName}|${idleReason?.wireName ?: "none"}|$roundedTime|$roundedDur"
        if (!force && key == lastStateKey) return

        lastStateKey = key
        val frame =
            PlayerProtocol.encodeStateReport(
                sessionId = sessionId,
                state = state,
                currentTimeSeconds = currentSec,
                durationSeconds = durationSec,
                idleReason = idleReason,
            )
        onStateReport(frame)
    }

    private fun sendError(
        sessionId: String,
        code: String,
        message: String,
    ) {
        onErrorReport(PlayerProtocol.encodeErrorReport(sessionId, code, message))
    }

    private fun updateCastState(state: CastPlayerState) {
        val changed = currentCastState != state
        currentCastState = state
        if (changed) {
            uiListeners.forEach { it.onPlaybackStateUpdated(state) }
        }
    }

    private fun notifySessionEnded(mirrored: Boolean = false) {
        uiListeners.forEach { it.onSessionEnded(mirrored) }
    }

    private fun startStateTicker() {
        mainHandler.removeCallbacks(stateTicker)
        mainHandler.postDelayed(stateTicker, STATE_TICK_MS)
    }

    private fun launchPlayerActivity() {
        if (activityVisible) return
        val intent =
            Intent(context, PlayerActivity::class.java).addFlags(
                Intent.FLAG_ACTIVITY_NEW_TASK or
                    Intent.FLAG_ACTIVITY_SINGLE_TOP or
                    Intent.FLAG_ACTIVITY_CLEAR_TOP or
                    Intent.FLAG_ACTIVITY_REORDER_TO_FRONT,
            )
        val started = runCatching { context.startActivity(intent) }.isSuccess
        if (!started) {
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            runCatching { PendingIntent.getActivity(context, PLAYER_REQUEST_CODE, intent, flags).send() }
                .onFailure { Log.w(TAG, "the player could not be opened", it) }
        }
    }

    companion object {
        private const val TAG = "castunion-exo"
        private const val STATE_TICK_MS = 1_000L
        private const val PLAYER_REQUEST_CODE = 42
    }
}
