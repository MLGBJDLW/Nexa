package com.nexa.mobile

// Activity and IME transitions can keep moving a focused editor after the
// last accessibility content event. Wait here, never relax node identity.
internal const val PHONE_WINDOW_SETTLE_MS = 480L

/** Fast can finish after an observed update and a quiet screen. A click
 * acknowledgement alone never shortens the normal post-input observation. */
internal fun waitForPhoneReadback(fast: Boolean, targetUpdated: Boolean, elapsedMs: Long, quietMs: Long,
                                 windowQuietMs: Long = Long.MAX_VALUE): Boolean {
    if (elapsedMs >= 1500L) return false
    if (windowQuietMs < PHONE_WINDOW_SETTLE_MS) return true
    return if (fast && targetUpdated) elapsedMs < 120L || quietMs < 90L
    else elapsedMs < 300L || quietMs < 180L
}

/** In-memory identity only; never persist native nodes, editor objects or pixels. */
internal data class PhoneScreenEvidence(
    val packageName: String,
    val windowId: Int,
    val rotation: Int,
    val revision: Long,
    val appBounds: List<Int>,
    val maskedBounds: List<List<Int>>,
    val imageWidth: Int,
    val imageHeight: Int,
    val displayWidth: Int,
    val displayHeight: Int,
    val fingerprint: String,
    val controls: List<String>,
    val editorSignature: String?,
) {
    /** Map exactly as dispatchGesture does, then reject every masked display pixel. */
    fun tapPoint(x: Double, y: Double): Pair<Float, Float>? {
        if (displayWidth <= 0 || displayHeight <= 0 || !x.isFinite() || !y.isFinite() ||
            x < 0 || y < 0 || x >= imageWidth || y >= imageHeight) return null
        val px = (x * displayWidth / imageWidth).toFloat()
        val py = (y * displayHeight / imageHeight).toFloat()
        val visible = TouchBox.from(appBounds)?.intersect(TouchBox(0,0,displayWidth,displayHeight)) ?: return null
        // The OS rounds injected touch positions to integral screen pixels.
        // An edge must be safe before and after that conversion.
        val rx = kotlin.math.floor(px+.5f)
        val ry = kotlin.math.floor(py+.5f)
        if (!visible.contains(px,py) || !visible.contains(rx,ry)) return null
        for (mask in maskedBounds) {
            val area = TouchBox.from(mask) ?: return null
            if (area.contains(px,py) || area.contains(rx,ry)) return null
        }
        return px to py
    }
}

/** A preview refresh cannot revoke a queued click if all native evidence is unchanged. */
internal fun retainPhoneObservationId(
    previousId: String,
    previous: PhoneScreenEvidence?,
    previousEditor: Any?,
    nextId: String,
    current: PhoneScreenEvidence,
    currentEditor: Any?,
    nativeControlsUnchanged: Boolean,
): String = if (previousId.isNotEmpty() && previous == current && previousEditor === currentEditor && nativeControlsUnchanged) previousId else nextId
