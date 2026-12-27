package com.nexa.mobile

import org.junit.Assert.*
import org.junit.Test

class MeetingPcmQueueTest {
    @Test fun bothRatesKeepPcmAndShortTailInOrderAfterStop() {
        for (rate in listOf(16000, 24000)) {
            val queue = MeetingPcmQueue(rate, 0)
            val frame = ByteArray(rate / 5) { it.toByte() }
            assertEquals(frame.size, queue.packetBytes)
            assertTrue(queue.offer(0, 0, frame))
            queue.stop()
            assertTrue(queue.offer(0, 100, byteArrayOf(3, 5)))
            val first = queue.read(105)!!
            assertArrayEquals(frame, first.bytes)
            assertEquals(1L, first.sequence)
            val last = queue.read(106)!!
            assertEquals(2L, last.sequence)
            assertEquals(100L, last.atMs)
            assertArrayEquals(byteArrayOf(3, 5), last.bytes)
            assertNull(queue.read(107))
        }
    }

    @Test fun rapidMuteAndResumeInvalidateTheInFlightPacketAndPreserveWallTime() {
        val queue = MeetingPcmQueue(16000, 0)
        val before = queue.epoch
        queue.mute(true)
        queue.offer(queue.epoch, 0, byteArrayOf(1, 1))
        queue.mute(false)
        queue.offer(before, 100, byteArrayOf(2, 2))
        queue.offer(queue.epoch, 2000, byteArrayOf(3, 3))
        val after = queue.read(2100)!!
        assertEquals(1L, after.sequence)
        assertEquals(2000L, after.atMs)
        assertArrayEquals(byteArrayOf(3, 3), after.bytes)
        assertNull(queue.read(2101))

        val voice = MeetingPcmQueue(24000, 0)
        voice.offer(0, 0, byteArrayOf(9, 8))
        voice.mute(true, discardPending = true)
        voice.mute(false, discardPending = true)
        voice.offer(0, 1, byteArrayOf(7, 6))
        assertNull(voice.read(100))
        voice.offer(voice.epoch, 100, byteArrayOf(1, 2))
        voice.stop(discardPending = true)
        assertNull(voice.read(200))
    }

    @Test fun overflowRejectsNewAudioAndLeavesEightSecondsDrainable() {
        val queue = MeetingPcmQueue(24000, 0)
        repeat(80) { assertTrue(queue.offer(0, it * 100L, ByteArray(queue.packetBytes))) }
        assertFalse(queue.offer(0, 8000, ByteArray(queue.packetBytes)))
        repeat(80) { assertEquals(it + 1L, queue.read(8100)!!.sequence) }
        assertNull(queue.read(8200))
    }

    @Test fun mutedCaptureStillRequiresTheNativeReaderHeartbeat() {
        val queue = MeetingPcmQueue(16000, 50)
        queue.mute(true)
        assertNull(queue.read(6000))
        assertFalse(queue.expired(15999))
        assertTrue(queue.expired(16000))
        assertNull(queue.read(16001))
        assertTrue(queue.expired(16001))
        queue.stop()
        queue.mute(false)
        assertTrue(queue.muted)
    }
}
