package com.nexa.mobile

import android.animation.ValueAnimator
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.PathMeasure
import android.graphics.PixelFormat
import android.graphics.Rect
import android.graphics.RectF
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.Gravity
import android.view.View
import android.view.WindowManager

/** One noninteractive mark over one already verified native node. It never
 * handles a gesture, changes focus, shows supplied text or opens an app. */
internal class PhoneGuide(private val service: PhoneAccessibilityService) {
    private val manager = service.getSystemService(WindowManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private var mark: View? = null
    private var request: String? = null
    private var check: Runnable? = null

    @Suppress("DEPRECATION")
    fun owns(window: Int): Boolean {
        val layer = mark ?: return false
        if (window < 0 || !layer.isAttachedToWindow) return false
        val info = layer.createAccessibilityNodeInfo() ?: return false
        return try { info.windowId == window } finally { info.recycle() }
    }

    fun showing() = mark?.isAttachedToWindow == true

    fun dismiss(id: String? = null) {
        if (id != null && request != id) return
        val old = mark
        mark = null
        request = null
        check?.let(main::removeCallbacks)
        check = null
        if (old != null) runCatching { manager.removeViewImmediate(old) }
    }

    fun point(id: String, target: Rect, surface: Rect, style: String,
              valid: () -> Boolean, complete: (Boolean) -> Unit) {
        dismiss()
        require(style == "arrow" || style == "ring" || style == "box")
        val density = service.resources.displayMetrics.density
        fun dp(n: Int) = (n * density + 0.5f).toInt()
        val centerX = target.centerX()
        val centerY = target.centerY()
        require(!target.isEmpty && surface.contains(centerX, centerY))
        val area = Rect(centerX-dp(164),centerY-dp(116),centerX+dp(164),centerY+dp(116))
        require(area.intersect(surface) && area.width() > dp(32) && area.height() > dp(32))
        val params = WindowManager.LayoutParams(
            area.width(), area.height(), WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE or
                WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
                WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN, PixelFormat.TRANSLUCENT
        ).apply {
            gravity = Gravity.LEFT or Gravity.TOP
            x = area.left
            y = area.top
            title = "Nexa guide"
        }
        val start = SystemClock.uptimeMillis()
        var reported = false
        var drew = false
        val animate = ValueAnimator.areAnimatorsEnabled()
        val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            this.style = Paint.Style.STROKE
            strokeCap = Paint.Cap.ROUND
            strokeJoin = Paint.Join.ROUND
        }
        val path = Path()
        val shown = Path()
        val cursor = IntArray(2)
        val layer = object: View(service) {
            override fun onDraw(canvas: Canvas) {
                if (mark !== this) return
                getLocationOnScreen(cursor)
                val cx = (centerX - cursor[0]).toFloat()
                val cy = (centerY - cursor[1]).toFloat()
                if (cx !in 0f..width.toFloat() || cy !in 0f..height.toFloat()) return
                val elapsed = SystemClock.uptimeMillis() - start
                val t = if (animate) (elapsed/180f).coerceIn(0.05f,1f) else 1f
                path.reset()
                if (style == "arrow") {
                    val sx = if (centerX <= surface.centerX()) 1f else -1f
                    val sy = if (centerY <= surface.centerY()) 1f else -1f
                    val dx = sx * minOf(dp(82).toFloat(), (if (sx > 0) width - cx else cx) - dp(4))
                    val dy = sy * minOf(dp(42).toFloat(), (if (sy > 0) height - cy else cy) - dp(4))
                    val endX = cx + sx * dp(4)
                    val endY = cy + sy * dp(3)
                    path.moveTo(cx + dx, cy + dy)
                    path.cubicTo(cx + dx * .50f, cy + dy, cx + dx * .55f, endY, endX, endY)
                    path.lineTo(endX + sx * dp(11), endY - sy * dp(5))
                    path.lineTo(endX, endY)
                    path.lineTo(endX + sx * dp(10), endY + sy * dp(7))
                } else {
                    val rx = maxOf(dp(14).toFloat(), minOf(target.width()/2f+dp(4), dp(140).toFloat()))
                    val ry = maxOf(dp(14).toFloat(), minOf(target.height()/2f+dp(4), dp(86).toFloat()))
                    val rect = RectF(cx-rx,cy-ry,cx+rx,cy+ry)
                    if (style == "ring") path.addOval(rect,Path.Direction.CW)
                    else path.addRoundRect(rect,dp(8).toFloat(),dp(8).toFloat(),Path.Direction.CW)
                }
                val stroke = if (t >= 1f) path else {
                    shown.reset()
                    val measure = PathMeasure(path,false)
                    measure.getSegment(0f,measure.length*(1f-(1f-t)*(1f-t)),shown,true)
                    shown
                }
                val original = canvas.save()
                canvas.clipRect(surface.left-cursor[0],surface.top-cursor[1],
                    surface.right-cursor[0],surface.bottom-cursor[1])
                for ((color, thickness) in listOf(0x55202F36 to 6f, Color.WHITE to 4.6f, Color.rgb(0,132,123) to 2.6f)) {
                    paint.color = color
                    paint.strokeWidth = thickness*density
                    canvas.drawPath(stroke,paint)
                }
                canvas.restoreToCount(original)
                if (t < 1f) postInvalidateOnAnimation() else drew = true
            }
        }
        layer.importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS
        layer.isClickable = false
        layer.isFocusable = false
        mark = layer
        request = id
        try { manager.addView(layer,params) } catch (error: Exception) { dismiss(); throw error }
        val monitor = object: Runnable {
            override fun run() {
                if (mark !== layer) return
                val age = SystemClock.uptimeMillis() - start
                if (age > 5200L || (!drew && age > 1000L) || !runCatching(valid).getOrDefault(false)) {
                    dismiss()
                    if (!reported) complete(false)
                    return
                }
                if (!reported && drew) {
                    reported = true
                    complete(true)
                }
                if (mark === layer) main.postDelayed(this, if (reported) 130L else 32L)
            }
        }
        check = monitor
        main.post(monitor)
    }
}

internal fun eligibleForPhoneGuide(app: String, isSensitive: Boolean, ageMs: Long): Boolean =
    app.isNotBlank() && !isSensitive && ageMs in 0L..24_000L &&
        app != "com.android.systemui" && app != "com.android.settings" &&
        !app.contains("permissioncontroller", true) && !app.contains("packageinstaller", true)

// A delayed UI dismissal is tied to a single completed local request.
// A user stop, replacement request or remote-control grant retires it.
internal fun ownsPhoneGuideRelease(expected: String?, active: String?, remote: String?): Boolean =
    !expected.isNullOrBlank() && expected == active && remote == null
