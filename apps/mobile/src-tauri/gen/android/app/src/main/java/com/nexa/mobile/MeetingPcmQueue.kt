package com.nexa.mobile

import java.util.ArrayDeque

/** AudioRecord produces PCM on one thread. Only the native Rust consumer
 * reads it. No network request or WebView callback is in the capture path. */
internal class MeetingPcmQueue(val rate: Int, now: Long) {
    init { require(rate == 16000 || rate == 24000) }

    data class Packet(val sequence: Long, val atMs: Long, val bytes: ByteArray)

    val packetBytes = rate / 10 * 2
    private val pending = ArrayDeque<Packet>()
    private var sequence = 0L
    private var lastRead = now
    @Volatile var muted = false
        private set
    @Volatile var epoch = 0L
        private set
    @Volatile var stopping = false
        private set

    @Synchronized fun mute(value: Boolean, discardPending: Boolean = false) {
        if (stopping || value == muted) return
        muted = value
        epoch++
        if (discardPending) pending.clear()
    }

    @Synchronized fun stop(discardPending: Boolean = false) {
        stopping = true
        if (discardPending) { epoch++; pending.clear() }
    }

    // Discard any packet spanning a mute boundary, even after a rapid unmute.
    // Overflow ends capture explicitly and leaves the entire prefix drainable.
    @Synchronized fun offer(version: Long, atMs: Long, data: ByteArray): Boolean {
        if (muted || version != epoch) return true
        require(data.isNotEmpty() && data.size <= packetBytes && data.size % 2 == 0)
        if (pending.size >= 80) return false
        pending.add(Packet(++sequence, atMs, data))
        return true
    }

    @Synchronized fun read(now: Long): Packet? {
        // A late read may drain the remaining prefix but must never revive
        // a recorder whose owner has already missed its heartbeat.
        if (!expired(now)) lastRead = now
        return pending.poll()
    }

    @Synchronized fun expired(now: Long) = now - lastRead >= 10_000
}
