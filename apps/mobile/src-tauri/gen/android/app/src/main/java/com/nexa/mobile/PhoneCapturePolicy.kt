package com.nexa.mobile

/** Display coordinates throughout, including in immersive mode. Layers
 * below a transparent target can contribute pixels without receiving input. */
internal enum class PhoneLayerKind { APP, SYSTEM, IME, ACCESSIBILITY, OTHER }

internal data class PhoneLayer(
    val id: Int,
    val layer: Int,
    val bounds: TouchBox,
    val kind: PhoneLayerKind,
    val foreground: Boolean = false,
    val own: Boolean = false,
    val pip: Boolean = false,
)

internal data class PhoneCapturePlan(
    val windowOnly: Int? = null,
    val masks: List<TouchBox> = emptyList(),
    val blocked: String? = null,
    val systemPrompt: Boolean = false,
)

/** An OEM edge handle may overlap the app by a few pixels. Only permit
 * bounded non-focused system strips if their entire footprint is masked. */
private fun TouchBox.passiveEdgeOf(viewport: TouchBox): Boolean {
    val vertical = (left == viewport.left || right == viewport.right) &&
        width <= viewport.width / 10
    val horizontal = (top == viewport.top || bottom == viewport.bottom) &&
        height <= viewport.height / 10
    // A floating game assistant often docks just INSIDE the screen edge.
    // Mask its complete bounds, including a small offset from the edge.
    val shortSide = minOf(viewport.width, viewport.height)
    val gap = minOf(left - viewport.left, viewport.right - right, top - viewport.top, viewport.bottom - bottom)
    val docked = gap in 0..(shortSide / 16) && maxOf(width, height) <= shortSide / 5 &&
        width.toLong() * height * 32 <= viewport.width.toLong() * viewport.height
    return vertical || horizontal || docked
}

internal fun phoneCapturePlan(
    display: TouchBox, viewport: TouchBox, targetId: Int,
    layers: List<PhoneLayer>, windowCapture: Boolean,
): PhoneCapturePlan {
    val target = layers.singleOrNull { it.id == targetId }
    // The immersive-mode tutorial and permission sheets can expose a full
    // screen accessibility root while the foreground system panel is small.
    // Never fall through that panel to capture or interact with the app.
    if (target?.kind == PhoneLayerKind.SYSTEM && target.foreground &&
        target.bounds.intersect(viewport) != viewport &&
        layers.any { it.kind == PhoneLayerKind.APP && it.layer < target.layer && it.bounds.intersect(viewport) != null }) {
        return PhoneCapturePlan(blocked = "A system prompt is in front of the app.", systemPrompt = true)
    }
    if (targetId < 0 || !display.valid || !viewport.valid || target == null || !target.foreground ||
        target.kind !in listOf(PhoneLayerKind.APP, PhoneLayerKind.SYSTEM) ||
        target.bounds.intersect(viewport) != viewport || display.intersect(viewport) != viewport) {
        return PhoneCapturePlan(blocked = "The active window or its display bounds changed. Observe the foreground app again.")
    }
    if (target.pip) return PhoneCapturePlan(blocked = "Open the app outside picture-in-picture before capturing.")
    val masks = mutableListOf<TouchBox>()
    var isolate = false
    for (other in layers) {
        if (other.id == targetId || other.kind == PhoneLayerKind.ACCESSIBILITY && other.own) continue
        val overlap = other.bounds.intersect(viewport) ?: continue
        when {
            other.kind == PhoneLayerKind.IME -> masks.add(overlap)
            other.layer < target.layer && !other.foreground -> {
                if (other.kind != PhoneLayerKind.SYSTEM) isolate = true
            }
            other.kind == PhoneLayerKind.SYSTEM && !other.foreground && !other.pip &&
                overlap.passiveEdgeOf(viewport) -> masks.add(overlap)
            other.pip -> return PhoneCapturePlan(blocked = "Picture-in-picture covers part of the active app. Move or close it.")
            other.kind == PhoneLayerKind.APP -> return PhoneCapturePlan(blocked = "Another application window overlaps the active app. Return to the intended app.")
            else -> return PhoneCapturePlan(blocked = "Another system or accessibility window covers the app. Dismiss it before capturing.")
        }
    }
    val stableMasks = masks.distinct().sortedWith(compareBy({ it.top }, { it.left }, { it.bottom }, { it.right }))
    if (stableMasks.size > 12 || viewport.visible(stableMasks) == null) {
        return PhoneCapturePlan(blocked = "No visible app area remains outside the protected regions.")
    }
    // Android 14 can isolate the app from underlying windows. Only use a
    // complete full-display target so a window-relative crop cannot shift taps.
    if (isolate && (!windowCapture || target.bounds != display)) {
        return PhoneCapturePlan(blocked = "Android cannot isolate this window from the app beneath it. Open it full-screen.")
    }
    return PhoneCapturePlan(if (isolate) targetId else null, stableMasks)
}
