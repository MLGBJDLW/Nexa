package com.nexa.mobile

/** Fast can finish after an observed update and a quiet screen. A click
 * acknowledgement alone never shortens the normal post-input observation. */
internal fun waitForPhoneReadback(fast: Boolean, targetUpdated: Boolean, elapsedMs: Long, quietMs: Long): Boolean {
    if (elapsedMs >= 1500L) return false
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
        if (!x.isFinite() || !y.isFinite() || x < 0 || y < 0 || x >= imageWidth || y >= imageHeight) return null
        val px = (x * displayWidth / imageWidth).toFloat()
        val py = (y * displayHeight / imageHeight).toFloat()
        fun contains(bounds: List<Int>) = px >= bounds[0] && py >= bounds[1] && px < bounds[2] && py < bounds[3]
        return if (contains(appBounds) && maskedBounds.none(::contains)) px to py else null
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
