package io.github.lolig4.castunion

import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.Format
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.SimpleBasePlayer
import androidx.media3.common.TrackGroup
import androidx.media3.common.Tracks
import androidx.media3.common.VideoSize
import androidx.media3.common.util.UnstableApi
import com.google.common.util.concurrent.Futures
import com.google.common.util.concurrent.ListenableFuture

/**
 * Plays a mirrored screen from the Rust mirroring app.
 *
 * ExoPlayer buffers for smoothness and falls further behind with every stall;
 * a mirrored screen has to stay close to live instead. Every frame arrives with
 * the moment it is due, late ones are skipped, and audio follows the same clock.
 * It is a Media3 [Player], so [PlayerActivity] shows it like any other video.
 */
@OptIn(UnstableApi::class)
class MirrorPlayer(
    private val url: String,
) : SimpleBasePlayer(Looper.getMainLooper()),
    MirrorConnection.Listener {
    private val main = Handler(Looper.getMainLooper())
    private val connection = MirrorConnection(url, this)
    private val delay = MirrorDelay()
    private val video =
        MirrorVideo(
            delay = delay,
            requestKeyFrame = connection::requestKeyFrame,
            onSize = { width, height -> main.post { onVideoSize(width, height) } },
            onFirstFrame = { main.post(::onFirstFrame) },
            onFailure = { error -> onFailed("video decoder: ${error.message}") },
        )

    @Volatile
    private var audio: MirrorAudio? = null

    @Volatile
    private var volumeLevel = 1f

    // Everything below belongs to the main thread.
    private var playbackState = Player.STATE_IDLE
    private var error: PlaybackException? = null

    @Volatile
    private var released = false
    private var videoSize = VideoSize.UNKNOWN
    private var firstFramePending = false
    private var hasVideo = true
    private var metadata = MediaMetadata.EMPTY
    private var startedAtMs = 0L
    private var output: SurfaceView? = null

    private val surfaceCallback =
        object : SurfaceHolder.Callback {
            override fun surfaceCreated(holder: SurfaceHolder) = video.setSurface(holder.surface)

            override fun surfaceChanged(
                holder: SurfaceHolder,
                format: Int,
                width: Int,
                height: Int,
            ) = Unit

            // The surface is gone once this returns, so the decoder must be too.
            override fun surfaceDestroyed(holder: SurfaceHolder) = video.setSurface(null)
        }

    /** What the sender said about the current track, unless there is video. */
    val nowPlaying: NowPlaying?
        get() =
            if (hasVideo) {
                null
            } else {
                NowPlaying(metadata.title?.toString(), metadata.artist?.toString(), metadata.artworkData)
            }

    override fun getState(): State {
        val item =
            MediaItemData
                .Builder(url)
                .setMediaItem(ITEM)
                .setLiveConfiguration(MediaItem.LiveConfiguration.UNSET)
                .setIsDynamic(true)
                .setMediaMetadata(metadata)
                .setTracks(if (hasVideo) VIDEO_TRACKS else AUDIO_TRACKS)
                .build()
        return State
            .Builder()
            .setAvailableCommands(COMMANDS)
            .setPlayWhenReady(true, Player.PLAY_WHEN_READY_CHANGE_REASON_USER_REQUEST)
            .setPlaybackState(playbackState)
            .setPlayerError(error)
            .setPlaylist(listOf(item))
            .setContentPositionMs { if (startedAtMs == 0L) 0L else SystemClock.elapsedRealtime() - startedAtMs }
            .setVolume(volumeLevel)
            .setVideoSize(videoSize)
            .setNewlyRenderedFirstFrame(firstFramePending)
            .build()
    }

    override fun handlePrepare(): ListenableFuture<*> {
        if (playbackState == Player.STATE_IDLE && error == null) {
            playbackState = Player.STATE_BUFFERING
            connection.start()
        }
        return DONE
    }

    override fun handleStop(): ListenableFuture<*> {
        playbackState = Player.STATE_IDLE
        close()
        return DONE
    }

    override fun handleRelease(): ListenableFuture<*> {
        close()
        return DONE
    }

    override fun handleSetVolume(volume: Float): ListenableFuture<*> {
        volumeLevel = volume
        audio?.setVolume(volume)
        return DONE
    }

    override fun handleSetVideoOutput(videoOutput: Any): ListenableFuture<*> {
        val view = videoOutput as? SurfaceView ?: return DONE
        detachOutput()
        output = view
        view.holder.addCallback(surfaceCallback)
        view.holder.surface
            ?.takeIf(Surface::isValid)
            ?.let(video::setSurface)
        return DONE
    }

    override fun handleClearVideoOutput(videoOutput: Any?): ListenableFuture<*> {
        if (videoOutput == null || videoOutput === output) detachOutput()
        return DONE
    }

    private fun detachOutput() {
        output?.holder?.removeCallback(surfaceCallback)
        output = null
        video.setSurface(null)
    }

    private fun close() {
        if (released) return
        released = true
        connection.close()
        detachOutput()
        video.release()
        audio?.release()
    }

    // --- MirrorConnection.Listener, on its reader thread ---

    override fun onVideoCodec(
        codec: String?,
        lossless: Boolean,
    ) {
        Log.i(TAG, "video: $codec")
        if (codec != null) {
            video.start(codec, lossless)
            return
        }
        main.post {
            hasVideo = false
            invalidateState()
        }
    }

    override fun onAudioFormat(format: MirrorAudioFormat) {
        Log.i(TAG, "audio ${format.codec}, ${format.sampleRate} Hz, ${format.channels} channels")
        audio?.release()
        val replacement = MirrorAudio(format, delay)
        audio = replacement
        replacement.setVolume(volumeLevel)
        replacement.start()
        // close() may have run in between and seen only the old one.
        if (released) replacement.release()
        // Without video, nothing else will tell that playback has begun.
        main.post { if (!hasVideo) onStarted() }
    }

    override fun onVideo(frame: MirrorFrame) = video.offer(frame)

    override fun onAudio(frame: MirrorFrame) {
        audio?.offer(frame)
    }

    override fun onTrack(track: MirrorTrack) =
        updateMetadata {
            setTitle(track.title).setArtist(track.artist).setAlbumTitle(track.album)
        }

    override fun onArtwork(image: ByteArray) =
        updateMetadata {
            setArtworkData(image.takeIf { it.isNotEmpty() }, MediaMetadata.PICTURE_TYPE_FRONT_COVER)
        }

    private fun updateMetadata(change: MediaMetadata.Builder.() -> Unit) {
        main.post {
            metadata = metadata.buildUpon().apply(change).build()
            if (!released) invalidateState()
        }
    }

    override fun onEnded() {
        main.post {
            if (!released) {
                playbackState = Player.STATE_ENDED
                invalidateState()
            }
        }
    }

    override fun onFailed(reason: String) {
        main.post {
            if (!released && error == null) {
                error = PlaybackException(reason, null, PlaybackException.ERROR_CODE_IO_UNSPECIFIED)
                playbackState = Player.STATE_IDLE
                invalidateState()
            }
        }
    }

    private fun onVideoSize(
        width: Int,
        height: Int,
    ) {
        if (released) return
        videoSize = VideoSize(width, height)
        invalidateState()
    }

    private fun onFirstFrame() {
        firstFramePending = true
        onStarted()
        firstFramePending = false
    }

    private fun onStarted() {
        if (released || playbackState == Player.STATE_IDLE || playbackState == Player.STATE_ENDED) return
        if (startedAtMs == 0L) startedAtMs = SystemClock.elapsedRealtime()
        playbackState = Player.STATE_READY
        invalidateState()
    }

    companion object {
        /** Content type the Rust mirroring app announces its stream with. */
        const val CONTENT_TYPE = "application/x-castunion-mirror"

        private const val TAG = "castunion-mirror"
        private val DONE: ListenableFuture<*> = Futures.immediateVoidFuture()
        private val ITEM = MediaItem.Builder().setMediaId("mirror").build()

        // PlayerView keeps its black shutter closed unless a video track is selected.
        private val VIDEO_TRACKS = tracks(MimeTypes.VIDEO_H264)
        private val AUDIO_TRACKS = tracks(MimeTypes.AUDIO_AAC)

        private fun tracks(mime: String) =
            Tracks(
                listOf(
                    Tracks.Group(
                        TrackGroup(Format.Builder().setSampleMimeType(mime).build()),
                        false,
                        intArrayOf(C.FORMAT_HANDLED),
                        booleanArrayOf(true),
                    ),
                ),
            )

        private val COMMANDS =
            Player.Commands
                .Builder()
                .addAll(
                    Player.COMMAND_PREPARE,
                    Player.COMMAND_STOP,
                    Player.COMMAND_RELEASE,
                    Player.COMMAND_GET_CURRENT_MEDIA_ITEM,
                    Player.COMMAND_GET_TIMELINE,
                    Player.COMMAND_GET_METADATA,
                    Player.COMMAND_GET_TRACKS,
                    Player.COMMAND_GET_VOLUME,
                    Player.COMMAND_SET_VOLUME,
                    Player.COMMAND_SET_VIDEO_SURFACE,
                ).build()
    }
}
