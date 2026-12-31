package io.github.lolig4.castunion

import android.annotation.SuppressLint
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.util.Log
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/** Process-local bridge connecting [PlayerActivity] to the active [ExoPlayerController]. */
object NativePlayerBridge {
    // Holds the application context (ExoPlayerController is built with appContext) and
    // is cleared in NativePlayer.stop(), so this is not an activity/context leak.
    @SuppressLint("StaticFieldLeak")
    @Volatile
    var controller: ExoPlayerController? = null
}

/**
 * Built-in Android TV player client that connects to the local Rust player
 * bridge (`ws://127.0.0.1:<playerPort>/player`), registers this device's real
 * media/DRM capabilities, dispatches Cast playback commands to
 * [ExoPlayerController], and reports playback state/errors back to the bridge.
 *
 * Lifecycle is owned by [CastReceiverService]: call [start] once the bridge is
 * listening and [stop] when the service tears down. Dropped sockets reconnect
 * automatically with exponential backoff.
 */
class NativePlayer(
    context: Context,
    private val playerPort: Int,
) {
    private val appContext = context.applicationContext
    private val mainHandler = Handler(Looper.getMainLooper())
    private val probeExecutor = Executors.newSingleThreadExecutor()

    private val client: OkHttpClient =
        OkHttpClient
            .Builder()
            .pingInterval(PING_INTERVAL_SEC, TimeUnit.SECONDS)
            .readTimeout(0, TimeUnit.MILLISECONDS)
            .build()

    private val controller: ExoPlayerController =
        ExoPlayerController(
            context = appContext,
            onStateReport = ::sendTextFrame,
            onErrorReport = ::sendTextFrame,
        )

    @Volatile
    private var stopped = false

    @Volatile
    private var activeSocket: WebSocket? = null

    @Volatile
    private var cachedCapabilities: DeviceCapabilityProfile? = null

    private var reconnectAttempt = 0
    private var pendingReconnect: Runnable? = null

    fun start() {
        stopped = false
        NativePlayerBridge.controller = controller
        probeExecutor.execute {
            if (stopped) return@execute
            cachedCapabilities = DeviceCapabilities.probe(appContext)
            mainHandler.post { connectNow() }
        }
    }

    fun stop() {
        stopped = true
        cancelReconnect()
        if (NativePlayerBridge.controller === controller) {
            NativePlayerBridge.controller = null
        }
        val socket = activeSocket
        activeSocket = null
        socket?.close(WS_NORMAL_CLOSURE, "service stopped")
        controller.release()
        probeExecutor.shutdownNow()
        client.dispatcher.executorService.shutdown()
        client.connectionPool.evictAll()
    }

    private fun connectNow() {
        if (stopped || activeSocket != null) return
        val url = "ws://127.0.0.1:$playerPort/player"
        val request = Request.Builder().url(url).build()
        Log.i(TAG, "connecting native player to $url")
        activeSocket = client.newWebSocket(request, socketListener)
    }

    private fun sendTextFrame(payload: String) {
        if (stopped) return
        val socket = activeSocket ?: return
        if (!socket.send(payload)) {
            Log.w(TAG, "failed to enqueue WebSocket frame; socket closing")
        }
    }

    private val socketListener =
        object : WebSocketListener() {
            override fun onOpen(
                webSocket: WebSocket,
                response: Response,
            ) {
                if (stopped) {
                    webSocket.close(WS_NORMAL_CLOSURE, "service stopped")
                    return
                }
                mainHandler.post {
                    reconnectAttempt = 0
                    cancelReconnect()
                }
                val registerFrame = buildRegisterFrame()
                webSocket.send(registerFrame)
                ReceiverLog.append("native player connected to local bridge")
                Log.i(TAG, "native player registered on bridge port $playerPort")
            }

            override fun onMessage(
                webSocket: WebSocket,
                text: String,
            ) {
                if (stopped) return
                val command = PlayerProtocol.parseServerCommand(text) ?: return
                controller.handleCommand(command)
            }

            override fun onClosing(
                webSocket: WebSocket,
                code: Int,
                reason: String,
            ) {
                webSocket.close(WS_NORMAL_CLOSURE, null)
            }

            override fun onClosed(
                webSocket: WebSocket,
                code: Int,
                reason: String,
            ) {
                handleDisconnect(webSocket, "closed ($code)")
            }

            override fun onFailure(
                webSocket: WebSocket,
                t: Throwable,
                response: Response?,
            ) {
                handleDisconnect(webSocket, t.message ?: t.javaClass.simpleName)
            }
        }

    private fun buildRegisterFrame(): String {
        val playerId = Settings(appContext).nativePlayerId()
        val name = DeviceCapabilities.friendlyPlayerName(appContext)
        val capabilities = cachedCapabilities ?: DeviceCapabilities.probe(appContext).also { cachedCapabilities = it }
        return PlayerProtocol.encodeRegisterFrame(
            playerId = playerId,
            name = name,
            capabilities = capabilities,
        )
    }

    private fun handleDisconnect(
        socket: WebSocket,
        reason: String,
    ) {
        mainHandler.post {
            if (activeSocket != null && activeSocket !== socket) return@post
            activeSocket = null
            if (stopped) return@post
            val delayMs = nextReconnectDelayMs()
            Log.w(TAG, "native player WebSocket disconnected ($reason); reconnecting in ${delayMs}ms")
            ReceiverLog.append("native player disconnected; retrying in ${delayMs / 1000}s")
            scheduleReconnect(delayMs)
        }
    }

    private fun scheduleReconnect(delayMs: Long) {
        cancelReconnect()
        val task =
            Runnable {
                pendingReconnect = null
                connectNow()
            }
        pendingReconnect = task
        mainHandler.postDelayed(task, delayMs)
    }

    private fun cancelReconnect() {
        pendingReconnect?.let { mainHandler.removeCallbacks(it) }
        pendingReconnect = null
    }

    private fun nextReconnectDelayMs(): Long {
        val delay = RECONNECT_BASE_MS shl reconnectAttempt.coerceAtMost(3)
        reconnectAttempt += 1
        return delay.coerceAtMost(RECONNECT_MAX_MS)
    }

    companion object {
        private const val TAG = "castunion-player"
        private const val PING_INTERVAL_SEC = 20L
        private const val WS_NORMAL_CLOSURE = 1000
        private const val RECONNECT_BASE_MS = 1_500L
        private const val RECONNECT_MAX_MS = 15_000L
    }
}
