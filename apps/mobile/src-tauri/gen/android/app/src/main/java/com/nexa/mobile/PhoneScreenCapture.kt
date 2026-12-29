package com.nexa.mobile

import android.accessibilityservice.AccessibilityService
import android.graphics.Bitmap
import android.graphics.Rect
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Base64
import android.view.Display
import app.tauri.plugin.JSObject
import java.io.ByteArrayOutputStream
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean
import java.nio.ByteBuffer
import java.security.MessageDigest

data class PhoneCapture(
    val state: JSObject, val fingerprint: String,
    val width: Int, val height: Int, val displayWidth: Int, val displayHeight: Int,
    val visibleBounds: List<Int>,
) {
    internal var grid: PhonePixelGrid? = null
    internal var sameNativeTarget = false
    internal var sameTouchTarget = false
}
class PhoneCaptureChanged(message: String) : IllegalStateException(message)

internal fun Rect.touchBox() = TouchBox(left, top, right, bottom)

/** Shared physical viewport for observation, masking and pointer dispatch.
 * In immersive mode hidden navigation bars do not occupy app pixels. */
internal fun AccessibilityService.phoneViewport(bounds: Rect): TouchBox? {
    val root = bounds.touchBox().takeIf { it.valid } ?: return null
    if (Build.VERSION.SDK_INT < 30) return root
    val metrics = getSystemService(android.view.WindowManager::class.java).maximumWindowMetrics
    val insets = metrics.windowInsets.getInsets(android.view.WindowInsets.Type.systemBars() or
        android.view.WindowInsets.Type.displayCutout())
    val display = metrics.bounds
    if (display.left != 0 || display.top != 0) return null
    return root.intersect(TouchBox(insets.left, insets.top, display.right-insets.right, display.bottom-insets.bottom))
}

/** Current-call pixels only. The shared Rust tool path strips bytes before persistence. */
class PhoneScreenCapture(private val service: AccessibilityService) {
    private val main = Handler(Looper.getMainLooper())
    private val encoder = Executors.newSingleThreadExecutor()
    private var cancel: (() -> Unit)? = null
    private var lastCaptureAt = 0L

    fun capture(observation: JSObject, bounds: Rect, redactions: List<Rect>, knownFrameId: String?, windowOnly: Int?, valid: () -> Boolean, complete: (Result<PhoneCapture>) -> Unit) {
        if (Build.VERSION.SDK_INT < 30) { complete(Result.failure(IllegalStateException("Screenshots require Android 11 or newer. Use accessibility nodes."))); return }
        if (cancel != null) { complete(Result.failure(IllegalStateException("A screenshot is already in progress."))); return }
        val metrics = service.getSystemService(android.view.WindowManager::class.java).maximumWindowMetrics
        val displayWidth = metrics.bounds.width()
        val displayHeight = metrics.bounds.height()
        val appBounds = service.phoneViewport(bounds)
        if (appBounds == null || displayWidth <= 0 || displayHeight <= 0) {
            complete(Result.failure(PhoneCaptureChanged("The active app has no visible capture area.")))
            return
        }
        val settled = AtomicBoolean(false)
        fun current() = try { valid() && service.phoneViewport(bounds) == appBounds &&
            service.getSystemService(android.view.WindowManager::class.java).maximumWindowMetrics.bounds == metrics.bounds
        } catch (_: Exception) { false }
        fun finish(error: String?, frame: PhoneCapture? = null, changed: Boolean = false) {
            if (!settled.compareAndSet(false, true)) return
            main.removeCallbacksAndMessages(settled)
            fun deliver() {
                cancel = null
                if (error != null) complete(Result.failure(if (changed) PhoneCaptureChanged(error) else IllegalStateException(error))) else complete(Result.success(requireNotNull(frame)))
            }
            if (Looper.myLooper() == Looper.getMainLooper()) deliver() else main.post { deliver() }
        }
        cancel = { finish("Screenshot cancelled because the accessibility service stopped.") }
        main.postDelayed({ finish("Android did not return a screenshot. Observe again before retrying.") }, settled, 8000)
        var retriedThrottle = false
        fun requestPixels() { try {
            if (settled.get()) return
            if (!current()) { finish("The active screen changed before capture. Observe again.", changed = true); return }
            lastCaptureAt = android.os.SystemClock.elapsedRealtime()
            val callback = object : AccessibilityService.TakeScreenshotCallback {
                override fun onFailure(errorCode: Int) {
                    if (settled.get()) return
                    when {
                        errorCode == AccessibilityService.ERROR_TAKE_SCREENSHOT_INTERVAL_TIME_SHORT && !retriedThrottle -> {
                            retriedThrottle = true
                            main.postDelayed({ requestPixels() }, settled, 500)
                        }
                        Build.VERSION.SDK_INT >= 34 && errorCode == AccessibilityService.ERROR_TAKE_SCREENSHOT_SECURE_WINDOW ->
                            finish("Android protects this window from capture. Continue manually. No alternative capture was attempted.")
                        else -> finish("Android could not capture this screen (code $errorCode). Use accessible controls or continue manually.")
                    }
                }
                override fun onSuccess(result: AccessibilityService.ScreenshotResult) {
                    val buffer = result.hardwareBuffer
                    if (settled.get()) { buffer.close(); return }
                    if (!current()) { buffer.close(); finish("The active screen changed during capture. Observe again.", changed = true); return }
                    try { encoder.execute {
                        // Full-resolution GPU readback can block the service's
                        // main thread. The worker owns this buffer until close.
                        val bitmap = try {
                            if (settled.get()) return@execute
                            val hardware = Bitmap.wrapHardwareBuffer(buffer, result.colorSpace) ?: error("Screenshot pixels are unavailable.")
                            try { hardware.copy(Bitmap.Config.ARGB_8888, true) ?: error("Screenshot copy failed.") } finally { hardware.recycle() }
                        } catch (error: Exception) { finish(error.message ?: "Screenshot copy failed."); return@execute } finally { buffer.close() }
                        var scaled: Bitmap? = null
                        try {
                            if (settled.get()) return@execute
                            // Only the observed app may leave the phone. Keep
                            // full-display coordinates but mask unrelated bars
                            // and content outside its accessibility bounds.
                            // Some devices return a compositor buffer at a
                            // different resolution from accessibility pixels.
                            val scaleX = bitmap.width.toDouble()/displayWidth
                            val scaleY = bitmap.height.toDouble()/displayHeight
                            if (kotlin.math.abs(scaleX-scaleY) > 2.0/minOf(displayWidth,displayHeight)) {
                                finish("Display orientation changed during capture.", changed = true)
                                return@execute
                            }
                            val visible = checkNotNull(appBounds.scale(scaleX,scaleY))
                            val canvas = android.graphics.Canvas(bitmap)
                            val paint = android.graphics.Paint().apply { color = android.graphics.Color.BLACK }
                            canvas.drawRect(0f,0f,bitmap.width.toFloat(),visible.top.toFloat(),paint)
                            canvas.drawRect(0f,visible.bottom.toFloat(),bitmap.width.toFloat(),bitmap.height.toFloat(),paint)
                            canvas.drawRect(0f,visible.top.toFloat(),visible.left.toFloat(),visible.bottom.toFloat(),paint)
                            canvas.drawRect(visible.right.toFloat(),visible.top.toFloat(),bitmap.width.toFloat(),visible.bottom.toFloat(),paint)
                            // Keep focused app editors usable while excluding
                            // keyboard suggestions and third-party IME pixels.
                            redactions.forEach { mask ->
                                mask.touchBox().scale(scaleX, scaleY, mask = true)?.let {
                                    canvas.drawRect(it.left.toFloat(), it.top.toFloat(), it.right.toFloat(), it.bottom.toFloat(), paint)
                                }
                            }
                            val ratio = minOf(1.0, 1280.0 / maxOf(bitmap.width, bitmap.height))
                            scaled = Bitmap.createScaledBitmap(bitmap, maxOf(1, (bitmap.width * ratio).toInt()), maxOf(1, (bitmap.height * ratio).toInt()), true)
                            val width = scaled!!.width; val height = scaled!!.height
                            // Hash actual app pixels, excluding unrelated system bars.
                            // A model delay alone cannot invalidate unchanged content.
                            val toX = width.toDouble()/displayWidth
                            val toY = height.toDouble()/displayHeight
                            val tile = PhonePixelGrid.TILE
                            val pixels = IntArray(tile * tile)
                            val pixelBytes = ByteBuffer.allocate(pixels.size * 4)
                            val ints = pixelBytes.asIntBuffer()
                            val digest = MessageDigest.getInstance("SHA-256")
                            val cell = MessageDigest.getInstance("SHA-256")
                            val hashes = ArrayList<ByteArray>()
                            digest.update("$appBounds,$width,$height,$displayWidth,$displayHeight".toByteArray())
                            for (y in 0 until height step tile) for (x in 0 until width step tile) {
                                val rows = minOf(tile,height-y)
                                val columns = minOf(tile,width-x)
                                scaled!!.getPixels(pixels,0,columns,x,y,columns,rows)
                                ints.position(0); ints.put(pixels,0,rows*columns)
                                cell.update(pixelBytes.array(),0,rows*columns*4)
                                val hash = cell.digest()
                                digest.update(hash)
                                hashes.add(hash)
                            }
                            val grid = PhonePixelGrid(width,height,hashes)
                            val fingerprint = Base64.encodeToString(digest.digest(), Base64.NO_WRAP)
                            if (settled.get()) return@execute
                            val frameId = observation.getString("packageName") + ":" + fingerprint
                            val encoded = if (frameId == knownFrameId) null else ByteArrayOutputStream().use { output ->
                                check(scaled!!.compress(Bitmap.CompressFormat.JPEG, 82, output))
                                check(output.size() <= 4 * 1024 * 1024) { "The screenshot is too large." }
                                Base64.encodeToString(output.toByteArray(), Base64.NO_WRAP)
                            }
                            main.post {
                                if (settled.get()) return@post
                                if (!current()) finish("The active screen changed during capture. Observe again.", changed = true)
                                else {
                                    observation.put("frameId", frameId)
                                    observation.put("captureSource", if (windowOnly == null) "display" else "window")
                                    observation.put("visibleAppBounds", org.json.JSONArray(appBounds.edges()))
                                    val nodes = observation.optJSONArray("nodes")
                                    if (nodes != null) for (index in 0 until nodes.length()) {
                                        val node = nodes.getJSONObject(index)
                                        val b = node.optJSONArray("visibleBounds") ?: continue
                                        val box = TouchBox(b.getInt(0),b.getInt(1),b.getInt(2),b.getInt(3)).scale(toX,toY) ?: continue
                                        node.put("screenshotBounds",org.json.JSONArray(box.edges()))
                                        node.put("tapPoint",org.json.JSONArray(listOf((box.left+box.right)/2,(box.top+box.bottom)/2)))
                                    }
                                    if (encoded == null) {
                                        observation.put("unchanged", true)
                                        observation.put("tapGrid", JSObject().apply {
                                            put("width", width); put("height", height)
                                            put("displayWidth", displayWidth); put("displayHeight", displayHeight)
                                        })
                                    }
                                    else observation.put("image", JSObject().apply {
                                        put("base64", encoded); put("mimeType", "image/jpeg"); put("width", width); put("height", height)
                                        put("displayWidth", displayWidth); put("displayHeight", displayHeight); put("coordinateSystem", "screenshot_pixels")
                                    })
                                    finish(null, PhoneCapture(observation, fingerprint, width, height, displayWidth, displayHeight,
                                        appBounds.edges()).also { it.grid = grid })
                                }
                            }
                        } catch (error: Exception) { finish(error.message ?: "Screenshot encoding failed.") }
                        finally { if (scaled !== bitmap) scaled?.recycle(); bitmap.recycle() }
                    } } catch (error: Exception) { buffer.close(); finish("Screenshot service is closed.") }
                }
            }
            if (windowOnly == null) {
                // Capture the display compositor, including SurfaceView/GL
                // layers which do not have readable accessibility children.
                service.takeScreenshot(Display.DEFAULT_DISPLAY, service.mainExecutor, callback)
            } else if (Build.VERSION.SDK_INT >= 34) {
                service.takeScreenshotOfWindow(windowOnly, service.mainExecutor, callback)
            } else finish("This Android version cannot isolate the active window.")
        } catch (error: Exception) { finish(error.message ?: "Screenshot permission is unavailable.") }
        }
        main.postDelayed({ requestPixels() }, settled, maxOf(0L, 360 - (android.os.SystemClock.elapsedRealtime() - lastCaptureAt)))
    }
    fun cancelPending() { cancel?.invoke() }
    // A queued worker must still run its finally block to close the buffer.
    fun close() { cancelPending(); encoder.shutdown() }
}
