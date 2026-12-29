package com.nexa.mobile

import android.app.*
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import java.util.concurrent.atomic.AtomicBoolean
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject

class TaskService : Service() {
    companion object {
        const val CHANNEL = "nexa_phone_tasks"
        const val STATUS_CHANNEL = "nexa_phone_task_status_v2"
        const val NOTIFICATION = 71
        const val REPLY_NOTIFICATION = 72
        private const val DISMISS_CONTROL = "com.nexa.mobile.DISMISS_CONTROL"
        fun ensureChannels(context: Context) {
            val manager = context.getSystemService(NotificationManager::class.java)
            // Keep the existing attention channel's user settings. A new low
            // importance channel is needed because Android cannot downgrade an
            // already-created channel's importance programmatically.
            manager.createNotificationChannel(NotificationChannel(CHANNEL, context.getString(R.string.task_attention_channel), NotificationManager.IMPORTANCE_DEFAULT))
            manager.createNotificationChannel(NotificationChannel(STATUS_CHANNEL, context.getString(R.string.task_channel), NotificationManager.IMPORTANCE_LOW).apply { setSound(null, null); enableVibration(false); setShowBadge(false) })
        }
        fun canShowStatus(context: Context): Boolean = try {
            val manager = context.getSystemService(NotificationManager::class.java)
            // Ordinary checks should read the channel, not recreate both
            // channels on every command or heartbeat.
            manager.areNotificationsEnabled() && run {
                val channel = manager.getNotificationChannel(STATUS_CHANNEL) ?: run {
                    ensureChannels(context)
                    manager.getNotificationChannel(STATUS_CHANNEL)
                }
                channel != null && channel.importance != NotificationManager.IMPORTANCE_NONE
            }
        } catch (_: RuntimeException) { false }
        val stopRequested = AtomicBoolean(false)
        @Volatile var remoteHost: String? = null
        @Volatile var localTaskActive = false
        // Display-only grace after a successful guide. New work replaces
        // the nonce. Its old timer cannot stop the replacement task.
        @Volatile var guideLease: String? = null
        @Volatile private var activeService: TaskService? = null
        // startForegroundService only enqueues onStartCommand. A local model
        // or deterministic controller can issue its first read immediately.
        // Acknowledge startup on the main thread only after Stop is available.
        private val starting = mutableSetOf<Invoke>()
        fun startLocalAndWait(activity: Activity, invoke: Invoke) {
            stopRequested.set(false)
            localTaskActive = true
            try {
                ContextCompat.startForegroundService(activity, Intent(activity, TaskService::class.java))
            } catch (error: Exception) {
                localTaskActive = false
                throw error
            }
            starting.add(invoke)
            android.os.Handler(android.os.Looper.getMainLooper()).postDelayed({
                if (invoke in starting) requestStop(activity.applicationContext)
            }, 5000)
        }
        private fun finishStartup(ready: Boolean) {
            val pending = starting.toList()
            starting.clear()
            pending.forEach {
                if (ready) it.resolve(JSObject())
                else it.reject("The task stopped before the foreground notification was ready. No screen action was sent.")
            }
        }
        fun claimLocalControl(session: String): Boolean {
            val service = activeService ?: return false
            if (!localTaskActive || remoteHost != null || !service.statusPosted || stopRequested.get()
                || session.isBlank() || session == service.dismissedControl) return false
            if (session != service.localControl) {
                service.localControl = session
                service.publishStatus()
            }
            return true
        }
        fun releaseLocalControl(session: String) {
            val service = activeService ?: return
            if (service.localControl != session) return
            service.localControl = null
            if (localTaskActive && service.statusPosted) service.publishStatus()
        }
        // Grant changes, notification callbacks and delayed input all run on
        // the main thread. A revoked grant is never restored by an unblock.
        fun refreshControlAccess(context: Context, change: Intent? = null) {
            if (remoteHost == null && !localTaskActive) return
            // A block followed by a quick unblock may already read as enabled
            // by the time Android delivers the first broadcast. Stop anyway.
            val blocked = change != null && change.getBooleanExtra(NotificationManager.EXTRA_BLOCKED_STATE, false) &&
                (change.action == NotificationManager.ACTION_APP_BLOCK_STATE_CHANGED ||
                    (change.action == NotificationManager.ACTION_NOTIFICATION_CHANNEL_BLOCK_STATE_CHANGED &&
                        change.getStringExtra(NotificationManager.EXTRA_NOTIFICATION_CHANNEL_ID) == STATUS_CHANNEL))
            // Local question answering does not need accessibility. Tasks
            // holding a background lease still need a reachable Stop action.
            if (!blocked && !stopRequested.get() && (remoteHost == null || PhoneAccessibilityService.instance != null)
                && canShowStatus(context)) return
            requestStop(context)
            context.stopService(Intent(context, TaskService::class.java))
        }
        fun remoteEnabled(context: Context, host: String): Boolean {
            if (remoteHost != host) return false
            refreshControlAccess(context)
            return remoteHost == host && activeService?.statusPosted == true
        }
        fun requestStop(context: Context) {
            val running = !stopRequested.getAndSet(true) || remoteHost != null || localTaskActive
            activeService?.statusPosted = false
            guideLease = null
            remoteHost = null
            localTaskActive = false
            finishStartup(false)
            if (running) {
                PhoneAccessibilityService.instance?.cancelAllRequests()
                PhonePlugin.instance?.taskStopped()
            }
            denyAll(context.getSystemService(NotificationManager::class.java))
        }
        fun keepControlScreenOn() { activeService?.holdControlScreen() }
        private val approvals = mutableMapOf<String, Invoke>()
        private val stopWaiters = mutableListOf<Invoke>()
        @Synchronized fun stopAndWait(activity: Activity, invoke: Invoke) {
            stopWaiters.add(invoke)
            // Android must see startForeground even if the user immediately
            // cancels. The pending onStartCommand posts Stop then calls stopSelf.
            if (starting.isNotEmpty() && activeService?.statusPosted != true) {
                requestStop(activity)
                return
            }
            if (!activity.stopService(Intent(activity, TaskService::class.java))) {
                stopWaiters.remove(invoke); invoke.resolve(JSObject())
            }
        }
        @Synchronized fun stopped() { stopWaiters.forEach { it.resolve(JSObject()) }; stopWaiters.clear() }
        @Synchronized fun pending(id: String, invoke: Invoke) { approvals.remove(id)?.resolve(JSObject("{\"allow\":false}")); approvals[id] = invoke; PhoneAccessibilityService.instance?.beginApproval(id) }
        @Synchronized fun answer(id: String, allow: Boolean) {
            val pending = approvals.remove(id) ?: return
            PhoneAccessibilityService.instance?.finishApproval(id)
            if (allow) PhoneAccessibilityService.instance?.dismissApprovalShade()
            pending.resolve(JSObject("{\"allow\":$allow}"))
        }
        @Synchronized fun denyAll(notifications: NotificationManager) { approvals.forEach { (id, invoke) -> PhoneAccessibilityService.instance?.finishApproval(id); notifications.cancel(id.hashCode()); invoke.resolve(JSObject("{\"allow\":false}")) }; approvals.clear() }
    }
    private var wakeLock: PowerManager.WakeLock? = null
    private var controlWakeLock: PowerManager.WakeLock? = null
    private var statusPosted = false
    private var localControl: String? = null
    private var dismissedControl: String? = null
    private val statusChanges = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (intent.action == DISMISS_CONTROL) {
                val session = intent.getStringExtra("session") ?: return
                if (session != localControl || remoteHost != null || !localTaskActive) return
                dismissedControl = session
                PhoneAccessibilityService.instance?.cancelAllRequests()
                PhonePlugin.instance?.taskStopped(session)
                releaseLocalControl(session)
                return
            }
            refreshControlAccess(this@TaskService, intent)
        }
    }
    @Suppress("DEPRECATION") private fun holdControlScreen() {
        val power = getSystemService(PowerManager::class.java)
        if (controlWakeLock == null && power.isInteractive && !stopRequested.get()) {
            // Keep an already-unlocked display visible during the user's task.
            // No ACQUIRE_CAUSES_WAKEUP: a deliberate lock still stops input.
            controlWakeLock = power.newWakeLock(PowerManager.SCREEN_DIM_WAKE_LOCK, "Nexa:PhoneControl").apply { acquire() }
        }
    }
    override fun onCreate() {
        super.onCreate()
        activeService = this
        ensureChannels(this)
        ContextCompat.registerReceiver(this, statusChanges, IntentFilter().apply {
            addAction(DISMISS_CONTROL)
            addAction(NotificationManager.ACTION_APP_BLOCK_STATE_CHANGED)
            addAction(NotificationManager.ACTION_NOTIFICATION_CHANNEL_BLOCK_STATE_CHANGED)
        }, ContextCompat.RECEIVER_NOT_EXPORTED)
    }
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            "stop" -> { requestStop(this); stopSelf(); return START_NOT_STICKY }
            "allow", "deny" -> {
                val id = intent.getStringExtra("approvalId") ?: return START_NOT_STICKY
                if (intent.action == "allow" && getSystemService(KeyguardManager::class.java).isDeviceLocked) return START_NOT_STICKY
                answer(id, intent.action == "allow")
                getSystemService(NotificationManager::class.java).cancel(id.hashCode())
                return START_NOT_STICKY
            }
        }
        publishStatus()
        statusPosted = true
        refreshControlAccess(this)
        if (stopRequested.get()) { stopSelf(); return START_NOT_STICKY }
        if (wakeLock == null) {
            wakeLock = (getSystemService(POWER_SERVICE) as PowerManager).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK,"Nexa:PhoneTask").apply { acquire() }
        }
        finishStartup(localTaskActive && remoteHost == null)
        return START_NOT_STICKY
    }
    private fun publishStatus() {
        val stop = PendingIntent.getService(this, 1, Intent(this, TaskService::class.java).setAction("stop"), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        val open = PendingIntent.getActivity(this, 2, Intent(this, MainActivity::class.java), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        val notification = NotificationCompat.Builder(this, STATUS_CHANNEL).setSmallIcon(R.drawable.ic_nexa_notification)
            .apply {
                // Android can defer foreground notifications, and newer
                // versions let users dismiss an ongoing notification.
                if (remoteHost != null) {
                    setDeleteIntent(stop)
                } else localControl?.let { session ->
                    val dismiss = Intent(DISMISS_CONTROL).setPackage(packageName).putExtra("session", session)
                    setDeleteIntent(PendingIntent.getBroadcast(this@TaskService, 3, dismiss,
                        PendingIntent.FLAG_CANCEL_CURRENT or PendingIntent.FLAG_IMMUTABLE))
                }
            }
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .setContentTitle(getString(R.string.task_running)).setContentText(getString(if (remoteHost != null) R.string.phone_remote_control else R.string.task_progress))
            .setSilent(true).setOnlyAlertOnce(true).setPriority(NotificationCompat.PRIORITY_LOW)
            .setContentIntent(open).setOngoing(true).addAction(0,getString(if (remoteHost != null) R.string.task_stop else R.string.task_stop_all),stop).build()
        startForeground(NOTIFICATION, notification)
    }
    override fun onDestroy() {
        unregisterReceiver(statusChanges)
        activeService = null
        requestStop(this)
        controlWakeLock?.let { if (it.isHeld) it.release() }; controlWakeLock = null
        wakeLock?.let { if (it.isHeld) it.release() }; wakeLock = null
        super.onDestroy()
        stopped()
    }
    override fun onBind(intent: Intent?): IBinder? = null
}
