package com.nexa.mobile

import org.junit.Assert.*
import org.junit.Test
import java.nio.ByteBuffer

class LiveScreenPolicyTest {
    @Test fun cancelledPickerAndLateGrantCannotReplaceTheNextSession() {
        val policy = LiveScreenPolicy()
        policy.open("old", 0)
        assertThrows(IllegalStateException::class.java) { policy.open("other", 1) }
        assertFalse(policy.ready("old",2))
        policy.stop("old")
        assertFalse(policy.granted("old", 3))
        assertThrows(IllegalStateException::class.java) { policy.open("old", 4) }
        policy.open("new", 5)
        assertFalse(policy.granted("old", 6))
        assertTrue(policy.granted("new", 6))
        assertFalse(policy.granted("new",7))
        policy.stop("old")
        assertTrue(policy.ready("new",8))
        assertFalse(policy.ready("new",9))
        assertEquals(LiveScreenPolicy.Read.END, policy.read("old",10,false))
        assertEquals(LiveScreenPolicy.Read.ENCODE, policy.read("new",10,false))
    }

    @Test fun watchdogCoversPickerForegroundStartAndIdleReader() {
        val lease = LiveScreenPolicy()
        lease.open("p", 5)
        assertFalse(lease.granted("p",60_005))
        lease.stop("p")
        lease.open("g", 100_000)
        assertTrue(lease.granted("g", 100_001))
        assertFalse(lease.ready("g", 110_001))
        lease.stop("g")
        lease.open("a",120_000)
        assertTrue(lease.granted("a",120_000))
        assertTrue(lease.ready("a",120_010))
        assertEquals(LiveScreenPolicy.Read.ENCODE,lease.read("a",120_020,false))
        assertEquals(LiveScreenPolicy.Read.EMPTY,lease.read("a",120_100,false))
        assertEquals(LiveScreenPolicy.Read.EMPTY,lease.read("a",120_800,true))
        assertEquals(LiveScreenPolicy.Read.END,lease.read("stale",130_000,false))
        assertEquals(LiveScreenPolicy.Read.END,lease.read("a",135_020,false))
    }

    @Test fun stopWinsOverServiceStartupAndRepeatedReads() {
        val lease=LiveScreenPolicy()
        lease.stop("stale")
        assertThrows(IllegalStateException::class.java) { lease.open("stale", 0) }
        lease.open("a",0)
        assertTrue(lease.granted("a",1))
        lease.stop("a")
        assertFalse(lease.ready("a",2))
        lease.open("b",3)
        assertTrue(lease.granted("b",4))
        assertTrue(lease.ready("b",5))
        assertEquals(LiveScreenPolicy.Read.ENCODE,lease.read("b",6,false))
        assertEquals(LiveScreenPolicy.Read.EMPTY,lease.read("b",255,false))
        assertEquals(LiveScreenPolicy.Read.ENCODE,lease.read("b",256,false))
        lease.stop("b")
        lease.stop("b")
        assertEquals(LiveScreenPolicy.Read.END,lease.read("b",600,false))
    }

    @Test fun rotationKeepsAspectAndBoundsWithoutUpscaling() {
        assertEquals(960 to 540, liveScreenSize(1920,1080))
        assertEquals(540 to 960, liveScreenSize(1080,1920))
        assertEquals(640 to 480, liveScreenSize(640,480))
        assertEquals(1 to 960, liveScreenSize(1,8192))
        assertThrows(IllegalArgumentException::class.java) { liveScreenSize(-10,1) }
    }

    @Test fun neverReturnsRowPaddingOrReadsBeyondThePlane() {
        val input = ByteBuffer.wrap(byteArrayOf(77,1,2,3,4,99,99,5,6,7,8))
        input.position(1)
        assertArrayEquals(byteArrayOf(1,2,3,4,5,6,7,8),liveScreenPixels(input,1,2,4,6).array())
        assertEquals(1,input.position())
        assertThrows(IllegalArgumentException::class.java) { liveScreenPixels(input,1,3,4,6) }
        assertThrows(IllegalArgumentException::class.java) { liveScreenPixels(input,1,2,3,6) }
        assertThrows(IllegalArgumentException::class.java) { liveScreenPixels(input,961,2,4,3844) }
    }
}
