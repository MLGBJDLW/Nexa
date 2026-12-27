package com.nexa.mobile

import android.Manifest
import android.app.*
import android.content.Context
import android.content.BroadcastReceiver
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.MediaRecorder
import android.net.Uri
import android.os.*
import android.os.SystemClock.elapsedRealtime
import android.os.SystemClock.uptimeMillis
import android.util.Base64
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import java.util.UUID
import kotlin.concurrent.thread

/** User-started capture only. Activity pause, WebView timers and network
 * availability do not own the recorder. Rust seals every drained local chunk. */
class MeetingCaptureService : Service() {
    private class Session(val id: String, rate: Int, var opening: Invoke?, val voice: Boolean, val nativePcm: Boolean) {
        val token: String = UUID.randomUUID().toString()
        val origin = elapsedRealtime()
        // Deep sleep while muted must not look like a stalled consumer.
        // Use elapsed time for playback positions and awake time for liveness.
        val queue = MeetingPcmQueue(rate, uptimeMillis())
        var foregroundOnly = false
        val preview = PhoneAudioPlayer()
        var previewId: String? = null
        fun cancelPreview() {
            previewId = null
            preview.stop()
        }
        var stopped = false
        val stopWaiters = mutableListOf<Invoke>()
        var error: String? = null
        fun stopCapture() {
            cancelPreview()
            queue.stop(discardPending = voice)
            if (voice) {
                PhonePlugin.instance?.finishVoiceCall(id)
                if (!nativePcm) running?.finish(this, null)
            }
        }
        fun controlId(action: String?) = if (action == "stop") token else "$token-${queue.epoch}"

        fun reply(read: Boolean = false) = JSObject().apply {
            put("id", id)
            put("sampleRate", queue.rate)
            put("muted", queue.muted)
            put("foregroundOnly", foregroundOnly)
            put("stopped", stopped || (voice && queue.stopping))
            error?.let { put("error", it) }
            if (read) {
                val packet = queue.read(uptimeMillis())
                put("pcm", packet?.let { Base64.encodeToString(it.bytes, Base64.NO_WRAP) } ?: "")
                put("sequence", packet?.sequence ?: 0L)
                put("atMs", packet?.atMs ?: 0L)
            }
        }
    }

    companion object {
        private const val CHANNEL = "nexa_meeting_microphone"
        private const val NOTICE = 73
        private const val OPEN = "com.nexa.mobile.OPEN_MEETING"
        fun consumeOpen(intent: Intent?): Boolean {
            if (intent?.action != OPEN) return false
            intent.action = null
            return busy
        }
        // Kept on the main looper. Stopped sessions remain readable for the
        // final packets until the next explicitly started meeting.
        private var session: Session? = null
        private var running: MeetingCaptureService? = null
        private var visible = false
        val busy: Boolean get() = session?.stopped == false
        val inCall: Boolean get() = session?.let { it.voice && !it.stopped && !it.queue.stopping } == true
        fun ownsVoice(id: String?, input: Boolean) = session?.let {
            it.id == id && it.voice && it.opening == null && !it.stopped && !it.queue.stopping &&
                (!input || (!it.nativePcm && !it.queue.muted))
        } == true
        fun cancelVoice() { session?.takeIf { it.voice && !it.stopped }?.stopCapture() }

        fun visibility(available: Boolean) {
            visible = available
            if (!available) {
                session?.cancelPreview()
                running?.checkVisibility()
            }
        }

        fun start(activity: Activity, invoke: Invoke, voice: Boolean = false) {
            check(!busy) { activity.getString(R.string.meeting_busy) }
            val args = invoke.getArgs()
            val id = args.getString("id").also { require(it.isNotBlank()) }
            val current = Session(id, args.getInt("sampleRate"), invoke, voice, !voice || args.optBoolean("nativePcm"))
            visible = true
            session = current
            try {
                ContextCompat.startForegroundService(activity, Intent(activity, MeetingCaptureService::class.java)
                    .setAction("start").putExtra("token", current.token))
            } catch (e: Exception) {
                session = null
                throw e
            }
        }

        fun command(context: Context, invoke: Invoke, voice: Boolean = false) {
            val args = invoke.getArgs()
            val current = session?.takeIf { it.voice == voice && it.id == args.getString("id") }
                ?: return invoke.reject(context.getString(R.string.meeting_ended))
            val action = args.getString("action")
            if (voice && action !in listOf("read", "status", "mute", "stop")) return invoke.reject("speech_interrupted")
            // The final transcript must not race a closed microphone grant.
            if (voice && action == "status" && !current.queue.stopping) running?.checkVisibility()
            when (action) {
                "mute" -> {
                    if (args.opt("muted") !is Boolean) return invoke.reject(context.getString(R.string.meeting_interrupted))
                    running?.mute(current, args.getBoolean("muted"))
                }
                "previewBegin", "previewPlay" -> {
                    if (!visible || !current.queue.muted || current.queue.stopping || current.stopped)
                        return invoke.reject(context.getString(R.string.meeting_ended))
                    val token = args.getString("token")
                    if (action == "previewBegin") {
                        current.cancelPreview()
                        current.previewId = token
                    } else {
                        if (current.previewId != token) return invoke.resolve(JSObject())
                        return current.preview.play(invoke)
                    }
                }
                "previewStop" -> if (current.previewId == args.getString("token")) current.cancelPreview()
                "stop" -> {
                    if (voice && !current.stopped) {
                        current.stopWaiters.add(invoke)
                        current.stopCapture()
                        return
                    }
                    current.stopCapture()
                }
                "status", "read" -> Unit
                else -> return invoke.reject(context.getString(R.string.meeting_ended))
            }
            invoke.resolve(current.reply(action == "read"))
        }
    }

    private val main = Handler(Looper.getMainLooper())
    private var owner: Session? = null
    private var wake: PowerManager.WakeLock? = null
    private val permissionChanges = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            val current = owner?.takeIf { it.voice } ?: return
            val revoked = intent.getBooleanExtra(NotificationManager.EXTRA_BLOCKED_STATE, false) &&
                (intent.action == NotificationManager.ACTION_APP_BLOCK_STATE_CHANGED ||
                    intent.getStringExtra(NotificationManager.EXTRA_NOTIFICATION_CHANNEL_ID) == TaskService.STATUS_CHANNEL)
            if (revoked) {
                current.error = "speech_interrupted"
                current.stopCapture()
            } else checkVisibility()
        }
    }
    override fun onCreate() {
        super.onCreate()
        ContextCompat.registerReceiver(this, permissionChanges, IntentFilter().apply {
            addAction(NotificationManager.ACTION_APP_BLOCK_STATE_CHANGED)
            addAction(NotificationManager.ACTION_NOTIFICATION_CHANNEL_BLOCK_STATE_CHANGED)
        }, ContextCompat.RECEIVER_NOT_EXPORTED)
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private fun notification(current: Session): Notification {
        fun action(command: String, label: Int): NotificationCompat.Action {
            // The token is part of PendingIntent identity. A notification from
            // an earlier meeting cannot be repointed to a new one by Android.
            val intent = Intent(this, MeetingCaptureService::class.java).setAction(command)
                .setData(Uri.fromParts("nexa-meeting", current.controlId(command), null))
            return NotificationCompat.Action.Builder(0, getString(label),
                PendingIntent.getService(this, 0, intent, PendingIntent.FLAG_IMMUTABLE))
                .setAuthenticationRequired(command == "resume").build()
        }
        val muted = current.queue.muted
        val stop = action("stop", R.string.task_stop)
        val title = when {
            current.voice -> if (muted) R.string.voice_call_muted else R.string.voice_call_active
            else -> if (muted) R.string.meeting_muted else R.string.meeting_recording
        }
        val open = Intent(this, MainActivity::class.java)
        if (!current.voice) open.action = OPEN
        return NotificationCompat.Builder(this, if (current.voice) TaskService.STATUS_CHANNEL else CHANNEL)
            .setSmallIcon(R.drawable.ic_nexa_notification)
            .setContentTitle(getString(title))
            .setContentIntent(PendingIntent.getActivity(this, NOTICE, open,
                PendingIntent.FLAG_IMMUTABLE))
            .setWhen(System.currentTimeMillis() - (elapsedRealtime() - current.origin))
            .setUsesChronometer(true)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .setOnlyAlertOnce(true).setOngoing(true)
            .apply {
                if (current.voice) setDeleteIntent(stop.actionIntent)
                else addAction(if (muted) action("resume", R.string.meeting_resume) else action("mute", R.string.meeting_mute))
            }
            .addAction(stop)
            .build()
    }

    private fun mute(current: Session, value: Boolean) {
        if (owner !== current || current.queue.stopping) return
        // Notification actions and app commands run on the same looper.
        // Release playback synchronously before AudioRecord can reopen.
        current.cancelPreview()
        current.queue.mute(value, discardPending = current.voice)
        if (current.voice && value) PhonePlugin.instance?.muteVoiceCall(current.id)
        if (value) {
            releaseWakeLock()
            current.opening?.resolve(current.reply())
            current.opening = null
        } else wake?.acquire(15_000)
        try {
            getSystemService(NotificationManager::class.java).notify(NOTICE, notification(current))
        } catch (_: SecurityException) { checkVisibility() }
    }

    private fun checkVisibility() {
        val current = owner ?: return
        if (current.voice) {
            if (!TaskService.canShowStatus(this) ||
                ContextCompat.checkSelfPermission(this,Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED ||
                getSystemService(AudioManager::class.java).isMicrophoneMute) {
                current.error = "speech_interrupted"
                current.stopCapture()
            }
            return
        }
        val manager = getSystemService(NotificationManager::class.java)
        current.foregroundOnly = !manager.areNotificationsEnabled() ||
            manager.getNotificationChannel(CHANNEL)?.importance == NotificationManager.IMPORTANCE_NONE
        if (!visible && current.foregroundOnly && !current.queue.stopping) {
            current.error = getString(R.string.meeting_notifications)
            current.queue.stop()
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val current = session
        if (current == null || current.stopped) {
            stopSelf(startId)
            return START_NOT_STICKY
        }
        if (intent?.action != "start") {
            if (owner === current && intent?.data?.schemeSpecificPart == current.controlId(intent?.action)) {
                when (intent.action) {
                    "mute" -> mute(current, true)
                    "resume" -> if (!getSystemService(KeyguardManager::class.java).isDeviceLocked) mute(current, false)
                    "stop" -> current.stopCapture()
                }
            }
            return START_NOT_STICKY
        }
        if (intent.getStringExtra("token") != current.token || owner != null) return START_NOT_STICKY
        running = this
        owner = current
        try {
            if (current.voice) {
                check(visible && !current.queue.stopping && TaskService.canShowStatus(this))
            } else getSystemService(NotificationManager::class.java).createNotificationChannel(
                NotificationChannel(CHANNEL, getString(R.string.meeting_channel), NotificationManager.IMPORTANCE_LOW)
                    .apply { setSound(null, null); setShowBadge(false) })
            val type = if (Build.VERSION.SDK_INT >= 30) ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE else 0
            ServiceCompat.startForeground(this, NOTICE, notification(current), type)
            checkVisibility()
            if (current.queue.stopping) { finish(current, null); return START_NOT_STICKY }
            wake = getSystemService(PowerManager::class.java)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "Nexa:MeetingCapture")
                .apply { setReferenceCounted(false) }
            supervise()
            // System recognition and cloud dictation already own the
            // recorder. Keep the same visible microphone service and Stop
            // lifecycle, without opening a second AudioRecord.
            if (!current.nativePcm) {
                current.opening?.resolve(current.reply())
                current.opening = null
                return START_NOT_STICKY
            }
            thread(name = "NexaMeetingAudio") {
                val failure = try { capture(current) }
                catch (_: SecurityException) { R.string.meeting_permission }
                catch (_: Exception) { R.string.meeting_interrupted }
                main.post { finish(current, failure) }
            }
        } catch (_: Exception) { finish(current, R.string.meeting_interrupted) }
        return START_NOT_STICKY
    }

    private fun supervise() {
        val current = owner ?: return
        if (current.queue.stopping) return
        checkVisibility()
        if (current.queue.stopping) return
        if (current.queue.expired(uptimeMillis())) {
            current.error = getString(R.string.meeting_slow)
            current.stopCapture()
            return
        }
        // Never keep a display awake. Bound the partial lock even if the
        // service or reader stalls while the phone is asleep.
        if (!current.queue.muted) wake?.acquire(15_000)
        main.postDelayed(::supervise, 2_000)
    }

    private fun releaseWakeLock() {
        wake?.let { if (it.isHeld) it.release() }
    }

    private fun capture(current: Session): Int? {
        val queue = current.queue
        val channel = AudioFormat.CHANNEL_IN_MONO
        val encoding = AudioFormat.ENCODING_PCM_16BIT
        val minimum = AudioRecord.getMinBufferSize(queue.rate, channel, encoding)
        check(minimum > 0)
        val audio = getSystemService(AudioManager::class.java)
        var firstStart: Long? = null
        var nextMs = 0L
        while (!queue.stopping) {
            if (queue.expired(uptimeMillis())) return R.string.meeting_slow
            if (queue.muted) { Thread.sleep(50); continue }
            val version = queue.epoch
            if (ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED)
                return R.string.meeting_permission
            val mic = AudioRecord(MediaRecorder.AudioSource.VOICE_RECOGNITION, queue.rate,
                channel, encoding, maxOf(minimum * 2, queue.packetBytes * 4))
            try {
                check(mic.state == AudioRecord.STATE_INITIALIZED)
                if (queue.muted || queue.stopping || version != queue.epoch) continue
                mic.startRecording()
                check(mic.recordingState == AudioRecord.RECORDSTATE_RECORDING)
                // Rust adds the session's pre-capture startup time separately.
                val started = elapsedRealtime()
                if (firstStart == null) firstStart = started
                nextMs = maxOf(nextMs, started - firstStart)
                main.post {
                    if (owner === current && !queue.stopping) {
                        current.opening?.resolve(current.reply())
                        current.opening = null
                    }
                }
                val frame = ByteArray(queue.packetBytes)
                var used = 0
                var lastPacket = elapsedRealtime()
                var inspect = 0L
                while (version == queue.epoch) {
                    // A non-blocking read keeps mute, stop and the watchdog
                    // effective even if an audio device disappears mid-packet.
                    val now = elapsedRealtime()
                    if (now >= inspect) {
                        inspect = now + 500
                        if (audio.isMicrophoneMute ||
                            (Build.VERSION.SDK_INT >= 29 && mic.activeRecordingConfiguration?.isClientSilenced == true))
                            return R.string.meeting_interrupted
                    }
                    val stopping = queue.stopping
                    val count = mic.read(frame, used, frame.size - used, AudioRecord.READ_NON_BLOCKING)
                    check(count >= 0)
                    used += count
                    if (used == frame.size || (stopping && used > 0)) {
                        if (!queue.offer(version, nextMs, frame.copyOf(used))) return R.string.meeting_slow
                        nextMs += used * 500L / queue.rate
                        lastPacket = now
                        used = 0
                    }
                    if (stopping) break
                    check(now - lastPacket < 4_000)
                    if (count == 0) Thread.sleep(20)
                }
            } finally {
                try { mic.stop() } catch (_: IllegalStateException) {}
                mic.release()
            }
        }
        return null
    }

    private fun finish(current: Session, failure: Int?) {
        if (owner !== current) return
        if (failure != null && current.error == null) current.error = getString(failure)
        current.queue.stop(discardPending = current.voice)
        if (current.voice) PhonePlugin.instance?.finishVoiceCall(current.id)
        current.cancelPreview()
        current.stopped = true
        current.opening?.reject(current.error ?: getString(R.string.meeting_ended))
        current.opening = null
        main.removeCallbacksAndMessages(null)
        releaseWakeLock()
        wake = null
        owner = null
        running = null
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
        current.stopWaiters.forEach { it.resolve(current.reply()) }
        current.stopWaiters.clear()
    }

    override fun onDestroy() {
        unregisterReceiver(permissionChanges)
        owner?.let { finish(it, R.string.meeting_interrupted) }
        super.onDestroy()
    }
}
