package com.nexa.mobile

import android.accessibilityservice.AccessibilityService
import android.animation.ValueAnimator
import android.graphics.PixelFormat
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.view.Gravity
import android.view.View
import android.view.WindowManager

/** Non-intercepting feedback. Hidden while evidence pixels are captured. */
class PhoneControlGlow(private val service: AccessibilityService) {
    private val manager = service.getSystemService(WindowManager::class.java)
    private var view: View? = null
    private var pulse: ValueAnimator? = null
    private var active = false
    private val main = android.os.Handler(android.os.Looper.getMainLooper())
    private val idle = Runnable { close() }
    internal fun overlayId() = view.phoneOverlayId()
    fun beginOperation(input: Boolean) {
        main.removeCallbacks(idle)
        if (!input) return
        active = true
        if (view == null) {
            val density = service.resources.displayMetrics.density
            val border = View(service).apply {
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
                background = GradientDrawable().apply { setColor(android.graphics.Color.TRANSPARENT); cornerRadius=28*density; setStroke((4*density).toInt(), android.graphics.Color.rgb(126,102,246)) }
            }
            val params = physicalOverlayLayout()
            params.title = "Nexa phone control status"
            manager.addView(border,params); view=border
            if (ValueAnimator.areAnimatorsEnabled()) pulse=ValueAnimator.ofFloat(.45f,1f).apply { duration=1000; repeatCount=ValueAnimator.INFINITE; repeatMode=ValueAnimator.REVERSE; addUpdateListener { border.alpha=it.animatedValue as Float }; start() }
        }
    }
    internal fun boundsOnDisplay(): android.graphics.Rect? {
        val border = view?.takeIf { it.isShown && it.isLaidOut } ?: return null
        val origin = IntArray(2)
        border.getLocationOnScreen(origin)
        return android.graphics.Rect(origin[0], origin[1], origin[0] + border.width, origin[1] + border.height)
    }
    fun finishOperation() {
        main.removeCallbacks(idle)
        // The local task service owns a definite end. A paired viewer has no
        // task lifetime on this device, so bridge its verification/poll gap.
        if (active && !TaskService.localTaskActive) main.postDelayed(idle, 4500)
    }
    fun suspend() { view?.visibility=View.GONE; pulse?.pause() }
    fun restore() { if (active) { view?.visibility=View.VISIBLE; pulse?.resume() } }
    fun close() {
        main.removeCallbacks(idle); active = false
        pulse?.cancel(); pulse=null; view?.let { manager.removeView(it) }; view=null
    }
}

/** Decorative layers use physical display coordinates, even across a cutout
 * or a transient status bar. Never use this for a touchable panel, to derive
 * the input viewport, or to remove the screenshot's privacy masks. */
@Suppress("DEPRECATION")
internal fun physicalOverlayLayout(
    width: Int = WindowManager.LayoutParams.MATCH_PARENT,
    height: Int = WindowManager.LayoutParams.MATCH_PARENT,
) = WindowManager.LayoutParams(
    width, height, WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
    WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE or
        WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
    PixelFormat.TRANSLUCENT
).apply {
    gravity = Gravity.TOP or Gravity.LEFT
    if (Build.VERSION.SDK_INT >= 30) {
        setFitInsetsTypes(0)
        layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
    } else {
        flags = flags or WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS
        layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
    }
}
