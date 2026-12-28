package com.nexa.mobile

import org.junit.Assert.*
import org.junit.Test

class PhoneCapturePolicyTest {
    private val display = TouchBox(0,0,2400,1080)
    private val target = PhoneLayer(7,10,display,PhoneLayerKind.APP,foreground = true)
    private fun plan(vararg layers: PhoneLayer, modern: Boolean = true, viewport: TouchBox = display) =
        phoneCapturePlan(display,viewport,7,listOf(target) + layers, modern)

    @Test fun immersiveRendererKeepsDisplayOriginWithItsOwnSuspendedOverlay() {
        val glow = PhoneLayer(9,14,display,PhoneLayerKind.ACCESSIBILITY,own = true)
        assertEquals(PhoneCapturePlan(),plan(glow))
        assertNotNull(plan(glow.copy(own = false)).blocked)
        assertNotNull(plan(glow.copy(kind = PhoneLayerKind.APP)).blocked)
        assertEquals(PhoneCapturePlan(),plan(glow.copy(own = false, bounds = TouchBox(2400,0,2500,100))))
    }

    @Test fun onlyFullDisplayWindowCanIsolateAnotherAppBelowIt() {
        val background = target.copy(id = 3,layer = 5, foreground = false)
        assertEquals(7,plan(background).windowOnly)
        assertNotNull(plan(background,modern = false).blocked)
        assertNotNull(plan(background.copy(layer = 10)).blocked)
        assertNotNull(plan(background.copy(layer = 12,pip = true)).blocked)
        val pane = TouchBox(0,0,1200,1080)
        val split = target.copy(bounds = pane)
        val other = background.copy(bounds = TouchBox(1200,0,2400,1080))
        assertEquals(PhoneCapturePlan(),phoneCapturePlan(display,pane,7,listOf(split,other),true))
        assertNotNull(phoneCapturePlan(display,pane,7,listOf(split,background),true).blocked)
    }

    @Test fun maskedSystemEdgesAndImeRemainOutsideGestureAndPixelArea() {
        val ime = PhoneLayer(1,13, TouchBox(0,800,2400,1080),PhoneLayerKind.IME)
        val bar = PhoneLayer(2,11, TouchBox(0,0,2400,40),PhoneLayerKind.SYSTEM)
        val edge = bar.copy(id = 4, bounds = TouchBox(2360,100,2400,330))
        val capture = plan(ime,edge,bar)
        assertNull(capture.blocked)
        assertEquals(capture,plan(bar,ime,edge))
        assertEquals(listOf(bar.bounds,edge.bounds,ime.bounds),capture.masks)
        assertNull(display.visible(capture.masks,2380f to 199f))
        assertNull(display.visible(capture.masks,100f to 15f))
        assertNotNull(display.visible(capture.masks,1100f to 450f))
        assertNotNull(plan(edge.copy(foreground = true)).blocked)
        assertNotNull(plan(edge.copy(bounds = TouchBox(800,400,865,520))).blocked)
        assertNotNull(plan(bar.copy(bounds = display)).blocked)
        assertTrue(plan(bar,viewport = display.copy(top = 40)).masks.isEmpty())
    }

    @Test fun changedOrMissingTargetCannotBeInferredFromVisiblePixels() {
        assertNotNull(phoneCapturePlan(display,display,7,emptyList(),true).blocked)
        assertNotNull(phoneCapturePlan(display,display,7,listOf(target.copy(foreground = false)),true).blocked)
        assertNotNull(phoneCapturePlan(display,display,7,listOf(target.copy(pip = true)),true).blocked)
        assertNotNull(phoneCapturePlan(display,display,7,listOf(target.copy(bounds = display.copy(left = 16))),true).blocked)
    }

    @Test fun fullScreenTutorialRemainsAUserDecision() {
        val sheet = PhoneLayer(12, 15, TouchBox(0,0,2400,310), PhoneLayerKind.SYSTEM, foreground = true)
        val decision = phoneCapturePlan(display,display,12,listOf(target.copy(foreground=false),sheet),true)
        assertTrue(decision.systemPrompt)
        assertNotNull(decision.blocked)
        assertNull(decision.windowOnly)
    }

    @Test fun dockedGameHelperIsFullyMaskedButDialogAndFocusedBubbleStillBlock() {
        val bubble = PhoneLayer(3, 13, TouchBox(24,330,154,460), PhoneLayerKind.SYSTEM)
        assertEquals(listOf(bubble.bounds), plan(bubble).masks)
        assertNull(display.visible(plan(bubble).masks, 60f to 360f))
        assertNotNull(plan(bubble.copy(foreground = true)).blocked)
        assertNotNull(plan(bubble.copy(bounds = TouchBox(24,300,600,860))).blocked)
        assertNotNull(plan(bubble.copy(kind = PhoneLayerKind.ACCESSIBILITY)).blocked)
    }
}
