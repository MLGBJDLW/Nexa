package com.nexa.mobile

import kotlin.math.ceil
import kotlin.math.floor
import kotlin.math.roundToInt

/** Half-open physical display pixels. No dp conversion or inset subtraction
 * is needed for gestures: the JPEG keeps the full display, including masks. */
internal data class TouchBox(val left: Int, val top: Int, val right: Int, val bottom: Int) {
    val width get() = right - left
    val height get() = bottom - top
    val valid get() = right > left && bottom > top
    fun edges() = listOf(left, top, right, bottom)
    fun contains(x: Float, y: Float) = x >= left && x < right && y >= top && y < bottom
    fun intersect(other: TouchBox) = TouchBox(
        maxOf(left, other.left), maxOf(top, other.top), minOf(right, other.right), minOf(bottom, other.bottom)
    ).takeIf { it.valid }

    /** Keep a single contiguous, usable rectangle. A floating keyboard may
     * split the target. A coordinate swipe must stay on the requested side. */
    fun visible(masks: List<TouchBox>, anchor: Pair<Float, Float>? = null): TouchBox? {
        if (!valid || masks.size > 12) return null
        var spans = listOf(this)
        for (mask in masks) {
            spans = spans.flatMap { box ->
                val overlap = box.intersect(mask) ?: return@flatMap listOf(box)
                listOf(
                    box.copy(bottom = overlap.top), box.copy(top = overlap.bottom),
                    TouchBox(box.left, overlap.top, overlap.left, overlap.bottom),
                    TouchBox(overlap.right, overlap.top, box.right, overlap.bottom)
                ).filter { it.valid }
            }
        }
        return spans.filter { anchor == null || it.contains(anchor.first, anchor.second) }
            .maxByOrNull { it.width.toLong() * it.height }
    }

    /** Round inwards for visible content and outwards for private masks. */
    fun scale(x: Double, y: Double, mask: Boolean = false): TouchBox? {
        require(x.isFinite() && x > 0 && y.isFinite() && y > 0)
        fun start(n: Double) = (if (mask) floor(n) else ceil(n)).toInt()
        fun end(n: Double) = (if (mask) ceil(n) else floor(n)).toInt()
        return TouchBox(start(left*x), start(top*y), end(right*x), end(bottom*y)).takeIf { it.valid }
    }

    companion object {
        fun from(edges: List<Int>) = edges.takeIf { it.size == 4 }
            ?.let { TouchBox(it[0], it[1], it[2], it[3]) }?.takeIf { it.valid }
    }
}

internal data class PhoneStroke(val x: Float, val y: Float, val endY: Float, val start: Long, val duration: Long)

/** Transient masked-image evidence. Never keep another bitmap or transmit
 * block digests. The whole contact path and its surrounding margin must
 * match; animation elsewhere (e.g. a scrollbar fading) isn't that path. */
internal class PhonePixelGrid(val width: Int, val height: Int, private val hashes: List<ByteArray>) {
    companion object { const val TILE = 32 }
    fun matches(next: PhonePixelGrid?, region: TouchBox): Boolean {
        if (next == null || width != next.width || height != next.height ||
            width !in 1..1280 || height !in 1..1280) return false
        val area = region.intersect(TouchBox(0,0,width,height)) ?: return false
        val stride = (width+TILE-1)/TILE
        if (hashes.size != stride*((height+TILE-1)/TILE) || hashes.size != next.hashes.size) return false
        for (y in area.top/TILE..(area.bottom-1)/TILE) for (x in area.left/TILE..(area.right-1)/TILE) {
            val index = y * stride + x
            if (!hashes[index].contentEquals(next.hashes[index])) return false
        }
        return true
    }
}

internal fun PhoneScreenEvidence.contactRegion(stroke: PhoneStroke, density: Float): TouchBox? {
    if (displayWidth <= 0 || displayHeight <= 0 || !density.isFinite() || density <= 0) return null
    val padding = ceil(44f * density).toInt()
    val area = TouchBox(
        floor(stroke.x).toInt()-padding, floor(minOf(stroke.y,stroke.endY)).toInt()-padding,
        ceil(stroke.x).toInt()+padding+1, ceil(maxOf(stroke.y,stroke.endY)).toInt()+padding+1
    )
    return area.scale(imageWidth.toDouble()/displayWidth,imageHeight.toDouble()/displayHeight, mask = true)
}

internal fun phoneTaps(x: Float, y: Float, count: Int): List<PhoneStroke> {
    require(count in 1..2 && x.isFinite() && y.isFinite())
    // Independent down/up strokes, in a single OS gesture. Never infer a
    // second tap from a delayed acknowledgement or a lack of screen change.
    return List(count) { PhoneStroke(x, y, y, it * 120L, 50L) }
}

/** An animated background must not veto a stable game control. Reuse only
 * the tap's contact tiles and a 44dp margin, never the old screenshot ID. */
internal fun PhoneScreenEvidence.gameContact(
    tap: PhoneStroke, density: Float, ageMillis: Long, gameCanvas: Boolean,
): TouchBox? {
    if (!gameCanvas || ageMillis !in 0..6000 || editorSignature != null || tap.y != tap.endY) return null
    val region = contactRegion(tap, density) ?: return null
    val sx = imageWidth.toDouble()/displayWidth
    val sy = imageHeight.toDouble()/displayHeight
    val viewport = TouchBox.from(appBounds)?.scale(sx,sy) ?: return null
    if (region.intersect(viewport) != region) return null
    for (mask in maskedBounds) {
        val rect = TouchBox.from(mask)?.scale(sx,sy,mask = true) ?: return null
        if (region.intersect(rect) != null) return null
    }
    return region
}

internal fun phoneSwipe(area: TouchBox, forward: Boolean, density: Float,
                       anchor: Pair<Float, Float>? = null): PhoneStroke? {
    if (!area.valid || !density.isFinite() || density <= 0 ||
        area.width < 16*density || area.height < 52*density) return null
    if (anchor != null && !area.contains(anchor.first, anchor.second)) return null
    val x = anchor?.first ?: (area.left + area.right) / 2f
    val inset = maxOf(1f, area.height * .16f)
    val upper = area.top + inset
    val lower = area.bottom - inset
    val distance = minOf(lower-upper, density*360)
    val center = anchor?.second ?: (area.top + area.bottom) / 2f
    val top = (center-distance/2).coerceIn(upper, maxOf(upper,lower-distance))
    val from = if (forward) top+distance else top
    val to = if (forward) top else top+distance
    return PhoneStroke(x, from, to, 0, (distance/density).roundToInt().coerceIn(220,360).toLong())
}
