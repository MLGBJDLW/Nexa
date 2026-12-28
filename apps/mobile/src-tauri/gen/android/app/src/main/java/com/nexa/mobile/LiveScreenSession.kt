package com.nexa.mobile

import android.Manifest
import android.app.Activity
import android.app.KeyguardManager
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.IntentFilter
import android.content.Intent
import android.content.pm.PackageManager
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock.elapsedRealtime
import androidx.core.content.ContextCompat
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import java.util.UUID

internal const val LIVE_SCREEN_CHANNEL = "nexa_live_screen"
internal const val LIVE_SCREEN_ID = "liveScreenId"

internal fun Context.liveScreenUnlocked() =
    getSystemService(PowerManager::class.java).isInteractive &&
    getSystemService(KeyguardManager::class.java).let { !it.isKeyguardLocked && !it.isDeviceLocked }

internal fun Context.liveScreenNotificationAllowed(): Boolean {
    val notifications = getSystemService(NotificationManager::class.java)
    val channel = notifications.getNotificationChannel(LIVE_SCREEN_CHANNEL) ?: return false
    return notifications.areNotificationsEnabled() &&
        channel.importance != NotificationManager.IMPORTANCE_NONE &&
        (Build.VERSION.SDK_INT < 33 || checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED)
}

/** The bridge token never enters an intent. A distinct native identity binds
 * the picker, one foreground service start and the notification's Stop. */
internal object LiveScreenSession {
    private class Session(val owner: Activity, val token: String, var opening: Invoke?) {
        val id = UUID.randomUUID().toString()
        var picker: LiveScreenConsentActivity? = null
        var grant: Intent? = null
        var service: LiveScreenService? = null
        var reading: Invoke? = null
    }
    private val main = Handler(Looper.getMainLooper())
    private val policy = LiveScreenPolicy()
    private var current: Session? = null
    private val onLock = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (intent.action == Intent.ACTION_SCREEN_OFF) current?.let { end(it.id) }
        }
    }

    fun command(owner: Activity, foreground: Boolean, invoke: Invoke) {
        val args = invoke.getArgs()
        val token = args.opt("token") as? String ?: return invoke.reject("live_screen_invalid")
        when (args.optString("action")) {
            "open" -> {
                if (!foreground || owner.isDestroyed || owner.isFinishing || !owner.hasWindowFocus() ||
                    !owner.window.decorView.isShown || !owner.liveScreenUnlocked()) {
                    return invoke.reject("live_screen_foreground")
                }
                try { policy.open(token, elapsedRealtime()) }
                catch (e: IllegalArgumentException) { return invoke.reject("live_screen_invalid") }
                catch (e: IllegalStateException) { return invoke.reject(e.message ?: "live_screen_busy") }
                val session = Session(owner, token, invoke)
                current = session
                try {
                    ContextCompat.registerReceiver(owner.applicationContext, onLock,
                        IntentFilter(Intent.ACTION_SCREEN_OFF), ContextCompat.RECEIVER_NOT_EXPORTED)
                    owner.getSystemService(NotificationManager::class.java).createNotificationChannel(
                        NotificationChannel(LIVE_SCREEN_CHANNEL, owner.getString(R.string.live_screen_title), NotificationManager.IMPORTANCE_LOW)
                    )
                    owner.startActivity(Intent(owner, LiveScreenConsentActivity::class.java).putExtra(LIVE_SCREEN_ID, session.id))
                    main.postDelayed(watchdog, 1_000)
                } catch (_: Exception) { end(session.id, "live_screen_unavailable") }
            }
            "read" -> {
                val session = current?.takeIf { it.owner === owner && policy.owns(token) }
                    ?: return invoke.reject("live_screen_ended")
                val service = session.service ?: return invoke.reject("live_screen_ended")
                if (!checkVisible(session)) return invoke.reject("live_screen_ended")
                when (policy.read(token, elapsedRealtime(), session.reading != null)) {
                    LiveScreenPolicy.Read.END -> { end(session.id); invoke.reject("live_screen_ended") }
                    LiveScreenPolicy.Read.EMPTY -> invoke.resolve(JSObject().apply { put("jpeg", "") })
                    LiveScreenPolicy.Read.ENCODE -> {
                        session.reading = invoke
                        service.read { jpeg ->
                            if (current !== session || session.reading !== invoke || !checkVisible(session)) return@read
                            if (jpeg == null) { end(session.id, "live_screen_unavailable"); return@read }
                            session.reading = null
                            invoke.resolve(JSObject().apply { put("jpeg", jpeg) })
                        }
                    }
                }
            }
            "stop" -> {
                val session = current
                if (session != null && session.owner === owner && policy.owns(token)) end(session.id)
                else if (!policy.owns(token)) policy.stop(token)
                invoke.resolve(JSObject())
            }
            else -> invoke.reject("live_screen_invalid")
        }
    }

    private fun checkVisible(session: Session): Boolean {
        if (current !== session) return false
        if (policy.expired(elapsedRealtime()) || session.owner.isDestroyed || session.owner.isFinishing ||
            !session.owner.liveScreenUnlocked() ||
            (policy.phase != LiveScreenPolicy.Phase.CHOOSING && !session.owner.liveScreenNotificationAllowed())) {
            end(session.id)
            return false
        }
        return true
    }

    private val watchdog = object : Runnable {
        override fun run() {
            val session = current ?: return
            if (checkVisible(session)) main.postDelayed(this, 1_000)
        }
    }

    fun attach(id: String, activity: LiveScreenConsentActivity): Boolean {
        val session = current?.takeIf { it.id == id && it.picker == null && policy.phase == LiveScreenPolicy.Phase.CHOOSING } ?: return false
        if (!checkVisible(session)) return false
        session.picker = activity
        return true
    }

    fun grant(activity: LiveScreenConsentActivity, result: Intent) {
        val session = current?.takeIf { it.picker === activity } ?: return
        if (!policy.granted(session.token, elapsedRealtime()) || !checkVisible(session)) {
            end(session.id)
            return
        }
        session.picker = null
        session.grant = result
        try {
            ContextCompat.startForegroundService(activity, Intent(activity, LiveScreenService::class.java)
                .putExtra(LIVE_SCREEN_ID, session.id))
        } catch (_: Exception) { end(session.id, "live_screen_unavailable") }
    }

    fun claim(id: String, service: LiveScreenService): Intent? {
        val session = current?.takeIf { it.id == id && policy.phase == LiveScreenPolicy.Phase.STARTING && it.service == null } ?: return null
        if (!checkVisible(session)) return null
        val grant = session.grant ?: return null
        session.service = service
        session.grant = null
        return grant
    }

    fun ready(id: String, service: LiveScreenService) {
        val session = current?.takeIf { it.id == id && it.service === service } ?: return
        if (!policy.ready(session.token, elapsedRealtime()) || !checkVisible(session)) {
            end(id)
            return
        }
        val opening = session.opening
        session.opening = null
        opening?.resolve(JSObject().apply { put("ready", true) })
    }

    fun destroyOwner(owner: Activity) {
        current?.takeIf { it.owner === owner }?.let { end(it.id) }
    }

    fun pickerClosed(activity: LiveScreenConsentActivity, reason: String) {
        current?.takeIf { it.picker === activity }?.let { end(it.id, reason) }
    }

    fun end(id: String, reason: String = "live_screen_ended") {
        val session = current?.takeIf { it.id == id } ?: return
        current = null
        policy.stop(session.token)
        main.removeCallbacks(watchdog)
        runCatching { session.owner.applicationContext.unregisterReceiver(onLock) }
        session.grant = null
        session.picker?.cancelPicker()
        session.service?.shutdown(id)
        session.opening?.reject(reason)
        session.reading?.reject(reason)
        session.opening = null
        session.reading = null
    }
}

/** A separate activity gives each consent flow its own result owner. A
 * stopped or destroyed picker cannot deliver a grant to a later request. */
@Suppress("DEPRECATION")
class LiveScreenConsentActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val id = intent.getStringExtra(LIVE_SCREEN_ID).orEmpty()
        if (savedInstanceState != null || !LiveScreenSession.attach(id, this)) { finish(); return }
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            try { requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), NOTIFICATIONS) }
            catch (_: Exception) { fail("live_screen_notifications") }
        } else choose()
    }

    private fun choose() {
        if (isFinishing || isDestroyed) return
        if (!liveScreenUnlocked()) { fail("live_screen_foreground"); return }
        if (!liveScreenNotificationAllowed()) { fail("live_screen_notifications"); return }
        try {
            val projection = getSystemService(MediaProjectionManager::class.java)
            startActivityForResult(projection.createScreenCaptureIntent(), SCREEN)
        } catch (_: Exception) { fail("live_screen_unavailable") }
    }

    override fun onRequestPermissionsResult(code: Int, permissions: Array<out String>, results: IntArray) {
        super.onRequestPermissionsResult(code, permissions, results)
        if (code == NOTIFICATIONS && !isFinishing && !isDestroyed) {
            if (results.firstOrNull() == PackageManager.PERMISSION_GRANTED) choose()
            else fail("live_screen_notifications")
        }
    }

    override fun onActivityResult(code: Int, result: Int, data: Intent?) {
        super.onActivityResult(code, result, data)
        if (code != SCREEN || isFinishing || isDestroyed) return
        if (result == RESULT_OK && data != null) LiveScreenSession.grant(this, data)
        else fail("live_screen_denied")
        finish()
    }

    private fun fail(reason:String) {
        LiveScreenSession.pickerClosed(this, reason)
        finish()
    }

    fun cancelPicker() {
        runCatching { finishActivity(SCREEN) }
        finish()
    }

    override fun onDestroy() {
        LiveScreenSession.pickerClosed(this, "live_screen_denied")
        super.onDestroy()
    }

    private companion object {
        const val NOTIFICATIONS = 1
        const val SCREEN = 2
    }
}
