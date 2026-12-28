package com.nexa.mobile

import android.app.Activity
import android.app.Notification
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.PixelFormat
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.Image
import android.media.ImageReader
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.IBinder
import android.os.Looper
import android.util.Base64
import android.util.DisplayMetrics
import android.view.WindowManager
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import java.io.ByteArrayOutputStream

/** Video only. Each instance owns one non-reusable projection and one
 * virtual display. No projection result or frame is serialized to disk. */
class LiveScreenService : Service() {
    private val main = Handler(Looper.getMainLooper())
    private var owner: String? = null
    private var worker: HandlerThread? = null
    private var projection: MediaProjection? = null
    private var display: VirtualDisplay? = null
    private var frames: LiveScreenFrames? = null
    private var visible = true
    private var callback: MediaProjection.Callback? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val id = intent?.getStringExtra(LIVE_SCREEN_ID)
        if (intent?.action == STOP || id == null) {
            if (id != null && owner == id) LiveScreenSession.end(id)
            if (owner == null) stopSelfResult(startId)
            return START_NOT_STICKY
        }
        if (owner != null) return START_NOT_STICKY
        val grant = LiveScreenSession.claim(id, this)
        if (grant == null) { stopSelfResult(startId); return START_NOT_STICKY }
        owner = id
        visible = true
        try {
            check(liveScreenNotificationAllowed() && liveScreenUnlocked())
            val type = if (Build.VERSION.SDK_INT >= 29) ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION else 0
            ServiceCompat.startForeground(this, NOTICE, notification(id), type)
            // Android 14+ requires a foreground service before acquiring the
            // projection, and registration of the callback before creating a display.
            val access = getSystemService(MediaProjectionManager::class.java)
            val projection = checkNotNull(access.getMediaProjection(Activity.RESULT_OK, grant))
            this.projection = projection
            val listener = object : MediaProjection.Callback() {
                override fun onStop() { LiveScreenSession.end(id) }
                override fun onCapturedContentResize(width: Int, height: Int) {
                    if (owner == id) resize(width, height)
                }
                override fun onCapturedContentVisibilityChanged(isVisible: Boolean) {
                    if (owner != id) return
                    visible = isVisible
                    frames?.setVisible(isVisible)
                }
            }
            callback = listener
            projection.registerCallback(listener, main)
            worker = HandlerThread("NexaLiveScreen").apply { start() }
            val (width, height) = displaySize()
            val source = newFrames(width, height)
            frames = source
            display = checkNotNull(projection.createVirtualDisplay(
                "Nexa Live", source.size.first, source.size.second, resources.configuration.densityDpi,
                DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, source.surface, null, main
            ))
            LiveScreenSession.ready(id, this)
        } catch (_: Exception) {
            LiveScreenSession.end(id, "live_screen_unavailable")
        }
        return START_NOT_STICKY
    }

    private fun notification(id: String): Notification {
        val stop = PendingIntent.getService(this, 0, Intent(this, LiveScreenService::class.java)
            .setAction(STOP).setData(Uri.parse("nexa-live-screen://stop/$id")).putExtra(LIVE_SCREEN_ID, id),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        return NotificationCompat.Builder(this, LIVE_SCREEN_CHANNEL)
            .setSmallIcon(R.drawable.ic_nexa_notification)
            .setContentTitle(getString(R.string.live_screen_title))
            .setContentText(getString(R.string.live_screen_body))
            .setOnlyAlertOnce(true).setOngoing(true).setShowWhen(false)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .setDeleteIntent(stop)
            .addAction(0, getString(R.string.live_screen_stop), stop).build()
    }

    @Suppress("DEPRECATION")
    private fun displaySize(): Pair<Int, Int> {
        val wm = getSystemService(WindowManager::class.java)
        if (Build.VERSION.SDK_INT >= 30) {
            val bounds = wm.maximumWindowMetrics.bounds
            return bounds.width() to bounds.height()
        }
        val metrics = DisplayMetrics()
        wm.defaultDisplay.getRealMetrics(metrics)
        return metrics.widthPixels to metrics.heightPixels
    }

    private fun newFrames(width: Int, height: Int): LiveScreenFrames {
        val id = checkNotNull(owner)
        return LiveScreenFrames(liveScreenSize(width, height), Handler(checkNotNull(worker).looper), visible) { failed ->
            main.post { if (frames === failed) LiveScreenSession.end(id, "live_screen_unavailable") }
        }
    }

    private fun resize(width: Int, height: Int) {
        val id = owner ?: return
        val output = display ?: return
        var next: LiveScreenFrames? = null
        try {
            if (liveScreenSize(width,height) == frames?.size) return
            next = newFrames(width, height)
            output.resize(next.size.first, next.size.second, resources.configuration.densityDpi)
            output.surface = next.surface
            val previous = frames
            frames = next
            previous?.close()
        } catch (_: Exception) {
            next?.close()
            LiveScreenSession.end(id, "live_screen_unavailable")
        }
    }

    override fun onConfigurationChanged(config: Configuration) {
        super.onConfigurationChanged(config)
        if (Build.VERSION.SDK_INT < 34 && owner != null) {
            val (width, height) = displaySize()
            resize(width, height)
        }
    }

    fun read(reply: (String?) -> Unit) {
        val source = frames ?: return reply(null)
        if (!visible) return reply("")
        source.read { image ->
            main.post { reply(if (source === frames && visible) image else "") }
        }
    }

    fun shutdown(id: String) {
        if (owner != id) return
        owner = null
        callback?.let { listener -> runCatching { projection?.unregisterCallback(listener) } }
        callback = null
        runCatching { display?.release() }
        display = null
        runCatching { frames?.close() }
        frames = null
        runCatching { projection?.stop() }
        projection = null
        worker?.quitSafely()
        worker = null
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        owner?.let { LiveScreenSession.end(it) }
        super.onTaskRemoved(rootIntent)
    }

    override fun onDestroy() {
        owner?.let { id ->
            LiveScreenSession.end(id)
            shutdown(id)
        }
        super.onDestroy()
    }

    private companion object {
        const val NOTICE = 79
        const val STOP = "com.nexa.mobile.STOP_LIVE_SCREEN"
    }
}

/** Keep one image, drain superseded buffers immediately and encode on demand.
 * The lock guards only buffer ownership. JPEG compression never holds it. */
private class LiveScreenFrames(
    val size: Pair<Int,Int>,
    private val worker: Handler,
    private var visible: Boolean,
    failed: (LiveScreenFrames) -> Unit,
) {
    private val reader = ImageReader.newInstance(size.first, size.second, PixelFormat.RGBA_8888, 3)
    val surface get() = reader.surface
    private var latest: Image? = null
    private var closed = false
    private var revision = 0L

    init {
        reader.setOnImageAvailableListener({ input ->
            synchronized(this) {
                if (!closed) {
                    try {
                        input.acquireLatestImage()?.let { next ->
                            latest?.close()
                            if (visible) latest = next else { latest = null; next.close() }
                        }
                    } catch (_: Exception) { failed(this) }
                }
            }
        }, worker)
    }

    @Synchronized fun setVisible(show: Boolean) {
        if (show != visible) {
            revision++
            visible = show
            latest?.close()
            latest = null
        }
    }

    @Synchronized fun close() {
        if (closed) return
        closed = true
        revision++
        reader.setOnImageAvailableListener(null, null)
        latest?.close()
        latest = null
        reader.close()
    }

    private fun jpeg(image: Bitmap): String {
        val output = ByteArrayOutputStream()
        for (quality in intArrayOf(75,55,35,20)) {
            output.reset()
            check(image.compress(Bitmap.CompressFormat.JPEG, quality, output))
            if (output.size() <= 190 * 1024) return Base64.encodeToString(output.toByteArray(), Base64.NO_WRAP)
        }
        error("live_screen_unavailable")
    }

    fun read(reply: (String?) -> Unit) {
        if (!worker.post {
            try {
                val frame = synchronized(this) {
                    if (closed || !visible) return@synchronized null
                    val image = latest ?: return@synchronized null
                    latest = null
                    image.use {
                        val plane = it.planes.single()
                        revision to liveScreenPixels(plane.buffer, size.first, size.second, plane.pixelStride, plane.rowStride)
                    }
                }
                if (frame == null) reply("")
                else {
                    val bitmap = Bitmap.createBitmap(size.first, size.second, Bitmap.Config.ARGB_8888)
                    val encoded = try {
                        bitmap.copyPixelsFromBuffer(frame.second)
                        jpeg(bitmap)
                    } finally { bitmap.recycle() }
                    reply(if (synchronized(this) { !closed && visible && revision == frame.first }) encoded else "")
                }
            } catch (_: Exception) { reply(null) }
        }) reply(null)
    }
}
