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
)
class PhoneCaptureChanged(message: String) : IllegalStateException(message)

/** Current-call pixels only. The shared Rust tool path strips bytes before persistence. */
class PhoneScreenCapture(private val service: AccessibilityService) {
    private val main = Handler(Looper.getMainLooper())
    private val encoder = Executors.newSingleThreadExecutor()
    private var cancel: (() -> Unit)? = null
    private var lastCaptureAt = 0L

    fun capture(observation: JSObject, bounds: Rect, redactions: List<Rect>, knownFrameId: String?, valid: () -> Boolean, complete: (Result<PhoneCapture>) -> Unit) {
        if (Build.VERSION.SDK_INT < 30) { complete(Result.failure(IllegalStateException("Screenshots require Android 11 or newer. Use accessibility nodes."))); return }
        if (cancel != null) { complete(Result.failure(IllegalStateException("A screenshot is already in progress."))); return }
        val appBounds = Rect(bounds)
        // Edge-to-edge app roots may cover the clock and navigation bar.
        // Exclude system insets; keyboard rectangles are separately redacted.
        val metrics = service.getSystemService(android.view.WindowManager::class.java).maximumWindowMetrics
        val insets = metrics.windowInsets.getInsetsIgnoringVisibility(android.view.WindowInsets.Type.systemBars() or android.view.WindowInsets.Type.displayCutout())
        if (!appBounds.intersect(metrics.bounds.left + insets.left, metrics.bounds.top + insets.top,
                metrics.bounds.right - insets.right, metrics.bounds.bottom - insets.bottom)) {
            complete(Result.failure(PhoneCaptureChanged("The active app has no visible capture area.")))
            return
        }
        val settled = AtomicBoolean(false)
        fun current() = try { valid() } catch (_: Exception) { false }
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
        main.postDelayed({ try {
            if (settled.get()) return@postDelayed
            if (!current()) { finish("The active screen changed before capture. Observe again.", changed = true); return@postDelayed }
            lastCaptureAt = android.os.SystemClock.elapsedRealtime()
            service.takeScreenshot(Display.DEFAULT_DISPLAY, service.mainExecutor, object : AccessibilityService.TakeScreenshotCallback {
                override fun onFailure(errorCode: Int) {
                    finish("Android could not capture this screen (code $errorCode). Protected screens cannot be captured; use accessible controls or ask the user to continue.")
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
                            val visible = Rect(appBounds)
                            check(visible.intersect(0,0,bitmap.width,bitmap.height) && !visible.isEmpty) { "The active app capture area is unavailable." }
                            val canvas = android.graphics.Canvas(bitmap)
                            val paint = android.graphics.Paint().apply { color = android.graphics.Color.BLACK }
                            canvas.drawRect(0f,0f,bitmap.width.toFloat(),visible.top.toFloat(),paint)
                            canvas.drawRect(0f,visible.bottom.toFloat(),bitmap.width.toFloat(),bitmap.height.toFloat(),paint)
                            canvas.drawRect(0f,visible.top.toFloat(),visible.left.toFloat(),visible.bottom.toFloat(),paint)
                            canvas.drawRect(visible.right.toFloat(),visible.top.toFloat(),bitmap.width.toFloat(),visible.bottom.toFloat(),paint)
                            // Keep focused app editors usable while excluding
                            // keyboard suggestions and third-party IME pixels.
                            redactions.forEach { canvas.drawRect(it, paint) }
                            val ratio = minOf(1.0, 1280.0 / maxOf(bitmap.width, bitmap.height))
                            scaled = Bitmap.createScaledBitmap(bitmap, maxOf(1, (bitmap.width * ratio).toInt()), maxOf(1, (bitmap.height * ratio).toInt()), true)
                            val width = scaled!!.width; val height = scaled!!.height
                            val displayWidth = bitmap.width; val displayHeight = bitmap.height
                            // Hash actual app pixels, excluding unrelated system bars.
                            // A model delay alone cannot invalidate unchanged content.
                            val left = (appBounds.left * ratio).toInt().coerceIn(0, width - 1)
                            val top = (appBounds.top * ratio).toInt().coerceIn(0, height - 1)
                            val right = (appBounds.right * ratio).toInt().coerceIn(left + 1, width)
                            val bottom = (appBounds.bottom * ratio).toInt().coerceIn(top + 1, height)
                            val stride = right - left
                            val pixels = IntArray(stride * minOf(32, bottom - top))
                            val pixelBytes = ByteBuffer.allocate(pixels.size * 4)
                            val ints = pixelBytes.asIntBuffer()
                            val digest = MessageDigest.getInstance("SHA-256")
                            digest.update("$left,$top,$right,$bottom,$width,$height".toByteArray())
                            for (y in top until bottom step 32) {
                                val rows = minOf(32, bottom - y)
                                scaled!!.getPixels(pixels, 0, stride, left, y, stride, rows)
                                ints.position(0); ints.put(pixels, 0, rows * stride)
                                digest.update(pixelBytes.array(), 0, rows * stride * 4)
                            }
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
                                    if (encoded == null) observation.put("unchanged", true)
                                    else observation.put("image", JSObject().apply {
                                        put("base64", encoded); put("mimeType", "image/jpeg"); put("width", width); put("height", height)
                                        put("displayWidth", displayWidth); put("displayHeight", displayHeight); put("coordinateSystem", "screenshot_pixels")
                                    })
                                    finish(null, PhoneCapture(observation, fingerprint, width, height, displayWidth, displayHeight,
                                        listOf(visible.left, visible.top, visible.right, visible.bottom)))
                                }
                            }
                        } catch (error: Exception) { finish(error.message ?: "Screenshot encoding failed.") }
                        finally { if (scaled !== bitmap) scaled?.recycle(); bitmap.recycle() }
                    } } catch (error: Exception) { buffer.close(); finish("Screenshot service is closed.") }
                }
            })
        } catch (error: Exception) { finish(error.message ?: "Screenshot permission is unavailable.") }
        }, settled, maxOf(0L, 360 - (android.os.SystemClock.elapsedRealtime() - lastCaptureAt)))
    }
    fun cancelPending() { cancel?.invoke() }
    // A queued worker must still run its finally block to close the buffer.
    fun close() { cancelPending(); encoder.shutdown() }
}
