package com.nexa.mobile

import java.nio.ByteBuffer
import kotlin.math.roundToInt

/** All transitions are serialized on the main looper. No grant is reusable. */
internal class LiveScreenPolicy {
    enum class Phase { CHOOSING, STARTING, READY }
    enum class Read { END, EMPTY, ENCODE }
    private val retired = linkedSetOf<String>()
    private var token: String? = null
    var phase: Phase? = null
        private set
    private var deadline = 0L
    private var nextRead = 0L

    fun owns(id: String) = id == token
    fun open(id: String, now: Long) {
        require(id.length in 1..256 && id.isNotBlank() && id.none { it.isISOControl() }) { "live_screen_invalid" }
        check(token == null) { "live_screen_busy" }
        check(id !in retired) { "live_screen_ended" }
        token = id
        phase = Phase.CHOOSING
        deadline = now + 60_000
    }

    fun granted(id: String, now: Long): Boolean {
        if (!owns(id) || expired(now) || phase != Phase.CHOOSING) return false
        phase = Phase.STARTING
        deadline = now + 10_000
        return true
    }

    fun ready(id: String, now: Long): Boolean {
        if (!owns(id) || expired(now) || phase != Phase.STARTING) return false
        phase = Phase.READY
        nextRead = now
        deadline = now + 15_000
        return true
    }

    fun expired(now: Long) = token == null || now >= deadline

    fun read(id: String, now: Long, busy: Boolean): Read {
        if (!owns(id) || phase != Phase.READY || expired(now)) return Read.END
        if (busy || now < nextRead) return Read.EMPTY
        nextRead = now + 250
        deadline = now + 15_000
        return Read.ENCODE
    }

    fun stop(id: String) {
        if (id.isNotBlank() && id.length <= 256) {
            retired.add(id)
            if (retired.size > 64) retired.remove(retired.first())
        }
        if (!owns(id)) return
        token = null
        phase = null
    }
}

internal fun liveScreenSize(width: Int, height: Int): Pair<Int, Int> {
    require(width > 0 && height > 0)
    val scale = minOf(1.0, 960.0 / maxOf(width, height))
    return (width * scale).roundToInt().coerceAtLeast(1) to (height * scale).roundToInt().coerceAtLeast(1)
}

// ImageReader can pad each scanline, including a short final row. Never
// encode the unused bytes of a native graphics buffer as extra columns.
internal fun liveScreenPixels(buffer: ByteBuffer, width: Int, height: Int, pixelStride: Int, rowStride: Int): ByteBuffer {
    require(width in 1..960 && height in 1..960 && pixelStride == 4 && rowStride >= width * 4)
    require((height - 1L) * rowStride + width * 4L <= buffer.remaining())
    val pixels = ByteBuffer.allocate(width * height * 4)
    val source = buffer.duplicate()
    val base = source.position()
    for (row in 0 until height) {
        val start = base + row * rowStride
        source.limit(start + 4 * width)
        source.position(start)
        pixels.put(source)
    }
    pixels.rewind()
    return pixels
}
