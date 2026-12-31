package io.github.lolig4.castunion

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import uniffi.castunion_ffi.LogLevel
import uniffi.castunion_ffi.LogSink
import uniffi.castunion_ffi.PlayerStartedInfo
import uniffi.castunion_ffi.ReceiverHandle
import uniffi.castunion_ffi.ReceiverObserver
import uniffi.castunion_ffi.ServerConfig
import java.net.Inet4Address
import java.net.NetworkInterface
import java.net.SocketException
import java.util.concurrent.Executors

/**
 * `connectedDevice` foreground service hosting the castunion server.
 *
 * Always-on by design: the service is started at boot, after app updates
 * ([BootReceiver]), and whenever the app is opened, and it restarts itself
 * with backoff if startup fails (e.g. certificates are not provisioned yet).
 * "Off" is force-stopping the app or uninstalling it.
 *
 * It owns the blocking [ReceiverHandle] lifecycle (driven off the main thread),
 * and the Wi-Fi locks that keep the radio awake and let multicast through while
 * serving: the Rust core answers mDNS queries itself, since `NsdManager` cannot
 * publish the app subtypes that Google Play Services looks for. As the
 * [ReceiverObserver] it tracks the advertised players, and as the [LogSink] it
 * mirrors the Rust log stream into [ReceiverLog] for the
 * dashboard.
 */
class CastReceiverService :
    Service(),
    ReceiverObserver,
    LogSink {
    private val worker = Executors.newSingleThreadExecutor()

    // Observer callbacks arrive on Rust/Tokio worker threads.
    private val mainHandler = Handler(Looper.getMainLooper())

    // Written on the worker thread (startReceiver) and read on the main thread
    // (onDestroy); @Volatile gives the cross-thread visibility that would
    // otherwise be missing, so onDestroy never misses a started handle.
    @Volatile
    private var handle: ReceiverHandle? = null

    @Volatile
    private var nativePlayer: NativePlayer? = null

    @Volatile
    private var wifiLock: WifiManager.WifiLock? = null

    @Volatile
    private var multicastLock: WifiManager.MulticastLock? = null

    // Set (on main) once the service is being destroyed; read anywhere so the
    // worker and late main-handler posts stop touching a torn-down service —
    // no new handle, no notification updates, no NSD re-registrations.
    @Volatile
    private var destroyed = false

    // Where players connect, shown on the dashboard; set once the bridge serves.
    @Volatile
    private var connectionHint: String = ""

    // Player names for the notification; refreshed on the main looper, read anywhere.
    @Volatile
    private var playerNames: List<String> = emptyList()

    // Start-retry backoff. Touched only on the worker thread (startReceiver).
    private var retryCount = 0
    private var pendingRetry: Runnable? = null

    // Names of the advertised players by id. Touched only on the main looper.
    private val advertised = LinkedHashMap<String, String>()

    override fun onCreate() {
        super.onCreate()
        createNotificationChannel()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(
        intent: Intent?,
        flags: Int,
        startId: Int,
    ): Int {
        // Reflect the current state (a re-open of the app must not reset the
        // live notification to "starting"); a fresh process defaults to that.
        startForegroundNotification(notificationText(ReceiverState.current))
        acquireWifiLock()
        worker.execute { startReceiver() }
        return START_STICKY
    }

    private fun startReceiver() {
        if (handle != null || destroyed) {
            cancelRetry()
            return
        }
        val certs = Provisioning.certsPath(this)
        if (certs == null) {
            scheduleRetry(
                CERT_RETRY_MS,
                ReceiverLifecycle.ERROR,
                "certs.json not provisioned; push it via adb (see README)",
            )
            return
        }
        val settings = Settings(this)
        val lanIp = localIpAddress()
        val config =
            ServerConfig(
                dataDir = filesDir.absolutePath,
                certsPath = certs,
                model = settings.model,
                bindHost = "0.0.0.0",
                playerPort = settings.playerPort,
                // Report this device's LAN address (bindHost is the wildcard, so
                // the Rust routing heuristic can't be trusted on a multi-interface
                // phone); null falls back to that heuristic.
                localIp = lanIp,
            )
        ReceiverState.update(
            ReceiverStatus(ReceiverLifecycle.STARTING, players = playerNames),
        )
        ReceiverLog.append("starting receiver (player bridge port ${settings.playerPort})")
        val newHandle = ReceiverHandle()
        handle = newHandle
        newHandle.setLogSink(this)
        try {
            newHandle.start(config, this)
            // start() is blocking; returning without error means the bridge is
            // listening. Connect the built-in TV player so this device advertises
            // itself as a Cast target immediately.
            retryCount = 0
            cancelRetry()
            val host = lanIp ?: "this tv"
            connectionHint = "$host:${settings.playerPort}"
            if (!destroyed) {
                startNativePlayer(settings.playerPort.toInt())
            }
            mainHandler.post { refreshRunningState() }
        } catch (error: Exception) {
            // Clear the handle so the `handle != null` guard above doesn't wedge
            // a later retry; the failed handle never started, so nothing to stop.
            handle = null
            newHandle.setLogSink(null)
            newHandle.close()
            val reason = error.message ?: error.toString()
            Log.e(TAG, "receiver start failed", error)
            val delay = nextBackoff()
            scheduleRetry(delay, ReceiverLifecycle.ERROR, "start failed ($reason)")
        }
    }

    private fun startNativePlayer(playerPort: Int) {
        nativePlayer?.stop()
        val player = NativePlayer(this, playerPort)
        nativePlayer = player
        val settings = Settings(this)
        val playerId = settings.nativePlayerId()
        TvCode.setSource {
            handle?.youtubeTvCode(playerId)?.also { settings.youtubeLinked = true }
        }
        player.start()
    }

    // --- ReceiverObserver: invoked from Rust/Tokio worker threads ---

    override fun onPlayerStarted(started: PlayerStartedInfo) {
        mainHandler.post {
            advertised[started.playerId] = started.name
            refreshRunningState()
            openLinkedYoutube(started.playerId)
        }
        Log.i(
            TAG,
            "player started: ${started.name} id=${started.playerId} cast=${started.castPort}",
        )
    }

    /** Makes phones linked by TV code reach the built-in player without reopening the code. */
    private fun openLinkedYoutube(playerId: String) {
        val settings = Settings(this)
        if (settings.youtubeLinked && playerId == settings.nativePlayerId()) {
            handle?.openYoutube(playerId)
        }
    }

    override fun onPlayerStopped(playerId: String) {
        mainHandler.post {
            advertised.remove(playerId)
            refreshRunningState()
        }
        Log.i(TAG, "player stopped: $playerId")
    }

    /** Reflect the running server + current player count in the state. */
    private fun refreshRunningState() {
        if (destroyed) return
        playerNames = advertised.values.toList()
        updateStatus(ReceiverLifecycle.RUNNING)
    }

    override fun onError(message: String) {
        ReceiverLog.append("receiver error: $message")
        updateStatus(ReceiverLifecycle.ERROR, message)
        Log.e(TAG, "receiver error: $message")
    }

    // --- LogSink: invoked from the Rust fan-out dispatcher thread ---

    override fun onLog(
        level: LogLevel,
        message: String,
    ) {
        // The formatted line already carries its level; keep it verbatim.
        ReceiverLog.append(message)
    }

    // --- Status plumbing ---

    private fun updateStatus(
        lifecycle: ReceiverLifecycle,
        detail: String = "",
    ) {
        val status = ReceiverStatus(lifecycle, detail, playerNames, connectionHint)
        ReceiverState.update(status)
        if (!destroyed) {
            startForegroundNotification(notificationText(status))
        }
    }

    private fun notificationText(status: ReceiverStatus): String =
        when (status.lifecycle) {
            ReceiverLifecycle.RUNNING ->
                if (status.players.isEmpty()) {
                    getString(R.string.notification_running)
                } else {
                    resources.getQuantityString(
                        R.plurals.notification_running_players,
                        status.players.size,
                        status.players.size,
                    )
                }
            // STOPPED is transient here: a fresh service is starting next.
            ReceiverLifecycle.STARTING, ReceiverLifecycle.STOPPED ->
                getString(R.string.notification_starting)
            ReceiverLifecycle.ERROR -> getString(R.string.notification_error)
        }

    // --- Start-retry backoff (worker thread only) ---

    private fun scheduleRetry(
        delayMs: Long,
        lifecycle: ReceiverLifecycle,
        detail: String,
    ) {
        updateStatus(lifecycle, detail)
        ReceiverLog.append("$detail; retrying in ${delayMs / 1000}s")
        cancelRetry()
        val retry =
            Runnable {
                if (!destroyed) {
                    worker.execute { startReceiver() }
                }
            }
        pendingRetry = retry
        mainHandler.postDelayed(retry, delayMs)
    }

    private fun cancelRetry() {
        pendingRetry?.let { mainHandler.removeCallbacks(it) }
        pendingRetry = null
    }

    private fun nextBackoff(): Long {
        val delay = RETRY_BASE_MS shl retryCount.coerceAtMost(4)
        retryCount += 1
        return delay.coerceAtMost(RETRY_MAX_MS)
    }

    // --- Networking ---

    /**
     * This device's site-local IPv4 address, reported to senders as the eureka
     * `ip_address`. Returns `null` (letting the Rust core fall back to its
     * routed-interface heuristic) if none can be resolved.
     */
    private fun localIpAddress(): String? =
        try {
            NetworkInterface
                .getNetworkInterfaces()
                .asSequence()
                .filter { it.isUp && !it.isLoopback }
                .flatMap { it.inetAddresses.asSequence() }
                .filterIsInstance<Inet4Address>()
                .firstOrNull { it.isSiteLocalAddress }
                ?.hostAddress
        } catch (error: SocketException) {
            Log.w(TAG, "failed to resolve local IP; using core heuristic", error)
            null
        }

    // --- Wi-Fi lock ---

    @Suppress("DEPRECATION") // WIFI_MODE_FULL_HIGH_PERF is the documented choice for LAN servers.
    private fun acquireWifiLock() {
        if (wifiLock != null) return
        val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
        wifiLock =
            wifi.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "castunion:receiver").apply {
                setReferenceCounted(false)
                acquire()
            }
        multicastLock =
            wifi.createMulticastLock("castunion:mdns").apply {
                setReferenceCounted(false)
                acquire()
            }
    }

    // --- Notification ---

    private fun createNotificationChannel() {
        val channel =
            NotificationChannel(
                CHANNEL_ID,
                getString(R.string.channel_name),
                NotificationManager.IMPORTANCE_LOW,
            )
        (getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager)
            .createNotificationChannel(channel)
    }

    private fun startForegroundNotification(text: String) {
        ServiceCompat.startForeground(
            this,
            NOTIFICATION_ID,
            buildNotification(text),
            foregroundServiceType(),
        )
    }

    private fun buildNotification(text: String) =
        NotificationCompat
            .Builder(this, CHANNEL_ID)
            .setContentTitle(getString(R.string.app_name))
            .setContentText(text)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentIntent(contentIntent())
            .setOngoing(true)
            .build()

    private fun contentIntent(): PendingIntent {
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        return PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), flags)
    }

    private fun foregroundServiceType(): Int =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE
        } else {
            0
        }

    override fun onDestroy() {
        // Stop the worker and any late main-handler posts from touching a
        // torn-down service (new handles, notification updates, retries).
        destroyed = true
        TvCode.setSource(null)
        mainHandler.removeCallbacksAndMessages(null)
        val stoppingPlayer = nativePlayer
        nativePlayer = null
        stoppingPlayer?.stop()
        advertised.clear()
        ReceiverState.update(
            ReceiverStatus(ReceiverLifecycle.STOPPED, players = emptyList()),
        )
        val stopping = handle
        handle = null
        val lock = wifiLock
        wifiLock = null
        val mdnsLock = multicastLock
        multicastLock = null
        worker.execute {
            try {
                stopping?.stop()
            } catch (error: Exception) {
                Log.e(TAG, "receiver stop failed", error)
            }
            stopping?.setLogSink(null)
            stopping?.close()
            // Release the Wi-Fi lock only after shutdown completes, so the radio
            // stays up for the receiver's cooperative teardown (clean TCP close,
            // app on_stop / DRM-release traffic). The stop task is the last word
            // on the worker: a final removal in case a racing status update
            // re-issued the notification after the main-thread teardown below.
            lock?.let { if (it.isHeld) it.release() }
            mdnsLock?.let { if (it.isHeld) it.release() }
            ServiceCompat.stopForeground(
                this@CastReceiverService,
                ServiceCompat.STOP_FOREGROUND_REMOVE,
            )
        }
        worker.shutdown()
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        super.onDestroy()
    }

    companion object {
        private const val TAG = "castunion"
        private const val CHANNEL_ID = "castunion_receiver"
        private const val NOTIFICATION_ID = 1

        // Waiting for certificates pushed via adb: poll slowly.
        private const val CERT_RETRY_MS = 30_000L

        // Other start failures (e.g. port in use): 5s, 10s, 20s, 40s, then 60s.
        private const val RETRY_BASE_MS = 5_000L
        private const val RETRY_MAX_MS = 60_000L

        fun start(context: Context) {
            context.startForegroundService(Intent(context, CastReceiverService::class.java))
        }
    }
}
