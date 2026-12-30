package com.nexa.mobile

import org.junit.Assert.*
import org.junit.Test

class PhoneScreenEvidenceTest {
    @Test fun multipleLaunchersRequireTheRequestedActivityAndANewWindow() {
        val witness = LauncherWitness("phone.demo","phone.demo.Alarm",7,100)
        fun reject(owner:String,activity:String,window:Int,time:Long) {
            witness.windowChanged(owner,activity,window,time)
            assertFalse(witness.confirms("phone.demo",7))
            assertFalse(witness.confirms("phone.demo",8))
        }
        reject("phone.demo","phone.demo.Clock",8,101)
        reject("phone.demo","phone.demo.Alarm",7,101)
        reject("other.app","phone.demo.Alarm",8,101)
        reject("phone.demo","phone.demo.Alarm",8,99)
        witness.windowChanged("phone.demo","phone.demo.Alarm",8,102)
        assertFalse(witness.confirms("other.app",8))
        assertFalse(witness.confirms("phone.demo",7))
        assertTrue(witness.confirms("phone.demo",8))
    }

    @Test fun exactLauncherDoesNotFallBackToAPrefixOrResolveRepeatedLabels() {
        val inventory = listOf(
            LauncherEntry("demo.chat", "微信", "Chat"),
            LauncherEntry("demo.ime", "微信输入法", "Input"),
            LauncherEntry("demo.cook", "下厨房", "Cook"),
            LauncherEntry("demo.kitchen", "厨房", "Kitchen"),
        )
        assertEquals("demo.ime", inventory.exactLauncher("微信输入法")?.pkg)
        assertEquals("demo.cook", inventory.exactLauncher("下厨房")?.pkg)
        assertNull(inventory.exactLauncher("微信输入"))
        val duplicated = inventory + LauncherEntry("another.ime","微信输入法","Second")
        assertNull(duplicated.exactLauncher("微信输入法"))
    }
    @Test fun launcherLabelsAndPackagesCannotShadowEachOtherAcrossPages() {
        val entries = mutableListOf(Triple("org.example.clock", "Clock", "Main"))
        repeat(81) { entries.add(Triple("other.$it", "Other $it", "Main")) }
        entries.add(Triple("org.example.alias", "ORG.EXAMPLE.CLOCK", "Main"))
        entries.add(Triple("org.example.alone", "org.example.alone", "Main"))
        val inventory = entries.map { (pkg,name,activity) -> LauncherEntry(pkg,name,activity) }
        assertNull(inventory.exactLauncher("Clock"))
        assertNull(inventory.exactLauncher("org.example.alias"))
        assertNull(inventory.exactLauncher("org.example.clock"))
        assertEquals("org.example.alone",inventory.exactLauncher("org.example.alone")?.pkg)
    }

    @Test fun explicitLabelSelectsOneActivityButPackageAndDuplicateTranslationsStayAmbiguous() {
        val entries = listOf(
            LauncherEntry("phone.demo", "Clock", "ClockActivity", "时钟"),
            LauncherEntry("phone.demo", "Alarm", "AlarmActivity", "闹钟"),
            LauncherEntry("phone.other", "Clock Pro", "OtherActivity"),
        )
        assertEquals("ClockActivity", entries.exactLauncher("Ｃｌｏｃｋ")?.activity)
        assertEquals("AlarmActivity", entries.exactLauncher(" 闹钟 ")?.activity)
        assertNull(entries.exactLauncher("phone.demo"))
        assertNull(entries.exactLauncher("Clo"))
        val another = entries + LauncherEntry("other.alarm", "Other", "Alarm", "闹钟")
        assertNull(another.exactLauncher("闹钟"))
        assertEquals("Clock", entries.reversed().searchLaunchers("clock").first().name)
        assertEquals(2, entries.searchLaunchers("phone.demo").size)
    }

    @Test fun fastReadbackStillWaitsForTheOriginalTargetAndAQuietScreen() {
        assertTrue(waitForPhoneReadback(false, true, 180, 120))
        assertTrue(waitForPhoneReadback(true, false, 180, 120))
        assertTrue(waitForPhoneReadback(true, true, 180, 50))
        assertFalse(waitForPhoneReadback(true, true, 180, 120))
        assertTrue(waitForPhoneReadback(true, true, 350, 250, 220))
        assertFalse(waitForPhoneReadback(true, true, 800, 250, 650))
        assertFalse(waitForPhoneReadback(true, true, 1500, 10, 10))
        assertFalse(waitForPhoneReadback(true, false, 1500, 0))
    }
    private val editor = Any()
    private val original = PhoneScreenEvidence("app.test", 7, 0, 12L, listOf(0, 20, 1080, 2200), listOf(listOf(0, 1600, 1080, 2200)),
        540, 1100, 1080, 2200, "masked-pixel-fingerprint", listOf("node0:text:focused:editable"), "field1:text")
    private fun refreshed(current: PhoneScreenEvidence, previous: PhoneScreenEvidence? = original, currentEditor: Any? = editor, sameControls: Boolean = true) =
        retainPhoneObservationId("clicked-frame", previous, editor, "new-frame", current, currentEditor, sameControls)

    @Test fun heldClickRemainsValidAcrossUnchangedPreviewCapture() {
        assertEquals("clicked-frame", refreshed(original.copy(controls = original.controls.toList())))
    }

    @Test fun unrelatedAnimationOutsideTheTapNeighborhoodDoesNotInvalidateAStablePoint() {
        val game = original.copy(editorSignature = null)
        val tap = phoneTaps(512f, 768f, 1).single()
        val area = requireNotNull(game.contactRegion(tap,2f))
        assertEquals(TouchBox(244,372,269,397),area)
        assertNull(game.contactRegion(tap,Float.NaN))
        assertNull(game.tapPoint(256.0,800.0)) // keyboard stays masked
        val stride = (game.imageWidth+31)/32
        fun grid(changed: Int) = PhonePixelGrid(game.imageWidth,game.imageHeight,
            List(stride*((game.imageHeight+31)/32)){ byteArrayOf(if(it == changed) 1 else 0) })
        assertTrue(grid(-1).matches(grid(0),area))
        assertFalse(grid(-1).matches(grid(12*stride+8),area))
    }
    @Test fun onlyVisibleAppPixelsCanReceiveScreenTaps() {
        assertEquals(0f to 20f, original.tapPoint(0.0, 10.0))
        assertEquals(1079f to 1599f, original.tapPoint(539.5, 799.5))
        assertNull(original.tapPoint(1.0, 9.0)) // system bar
        assertNull(original.tapPoint(230.0, 800.0)) // keyboard
        assertNull(original.tapPoint(540.0, 12.0))
        assertNull(original.tapPoint(539.999999, 12.0)) // rounds outside as a gesture Float
        assertNull(original.tapPoint(Double.NaN, 15.0))
        assertNull(original.tapPoint(5.0, Double.POSITIVE_INFINITY))
        val floating = original.copy(appBounds=listOf(30,20,1080,2100), maskedBounds=listOf(listOf(400,700,800,1000)))
        assertNull(floating.tapPoint(14.0, 10.0))
        assertNull(floating.tapPoint(200.0, 1050.0))
        assertNull(floating.tapPoint(200.0, 350.0))
        assertEquals(800f to 700f, floating.tapPoint(400.0, 350.0))
    }

    @Test fun landscapeInsetsAndAResizedBufferUseDisplayPixelsOnlyOnce() {
        val display = TouchBox(95, 24, 2294, 1050)
        val box = TouchBox(2100,850,2240,960)
        val visible = display.intersect(box)!!
        val shot = original.copy(rotation=1, displayWidth=2400,displayHeight=1080,imageWidth=1280,
            imageHeight=576,appBounds=display.edges(),maskedBounds=emptyList())
        val projected = visible.scale(1280.0/2400,576.0/1080)!!
        val tap = shot.tapPoint((projected.left+projected.right)/2.0,(projected.top+projected.bottom)/2.0)!!
        assertTrue(visible.contains(tap.first,tap.second))
        assertEquals(2170f,tap.first,2f)
        assertEquals(905f,tap.second,2f)
        assertNull(shot.tapPoint(10.0,300.0))
        assertNull(shot.tapPoint(1278.0,300.0))
        assertNull(shot.tapPoint(600.0,572.0))
        assertNull(shot.copy(displayHeight=0).tapPoint(600.0,300.0))
        assertNull(shot.copy(maskedBounds=listOf(listOf(2))).tapPoint(600.0,300.0))
        assertNull(original.tapPoint(150.0,799.9)) // rounds onto keyboard
    }

    @Test fun privacyRoundsOutwardAndInteractionRoundsInward() {
        val box = TouchBox(21,35,101,115)
        assertEquals(TouchBox(10,17,51,58),box.scale(.5,.5,mask=true))
        assertEquals(TouchBox(11,18,50,57),box.scale(.5,.5))
        assertNull(TouchBox(1,1,2,2).scale(.25,.25))
    }

    @Test fun directionalGesturesStayWithinOneVisiblePaneAtDifferentDensities() {
        val app = TouchBox(0,84,1080,2010)
        val ime = TouchBox(110,990,900,1800)
        val above = app.visible(listOf(ime))!!
        assertEquals(990,above.bottom)
        assertNull(app.visible(listOf(ime),500f to 1200f))
        assertNull(app.visible(listOf(app)))
        val beside = app.visible(listOf(ime),1000f to 1200f)!!
        assertEquals(TouchBox(900,990,1080,1800),beside)
        for (density in listOf(.75f,1f,2.5f,4f)) {
            val down = phoneSwipe(beside,true,density,1000f to 1200f)!!
            val up = phoneSwipe(beside,false,density,1000f to 1200f)!!
            assertTrue(down.y>down.endY && up.y<up.endY)
            for (stroke in listOf(down,up)) {
                assertTrue(beside.contains(stroke.x,stroke.y))
                assertTrue(beside.contains(stroke.x,stroke.endY))
                assertTrue(stroke.duration in 220L..360L)
            }
        }
        assertNull(phoneSwipe(TouchBox(10,10,100,45),true,2f))
        assertNull(phoneSwipe(above,true,1f,500f to 1400f))
    }

    @Test fun doubleTapIsExactlyTwoDistinctStrokesAndARegularTapStaysSingle() {
        val single = phoneTaps(110f,200f,1).single()
        val pair = phoneTaps(110f,200f,2)
        assertEquals(2,pair.size)
        assertEquals(single,pair.first())
        assertEquals(single,pair.last().copy(start=0))
        assertTrue(pair.last().start-single.duration in 40L..200L)
        for (count in listOf(-1,0,3)) assertTrue(runCatching { phoneTaps(5f,10f,count) }.isFailure)
    }

    @Test fun swipeToleratesARepaintOnlyOutsideTheWholeContactPath() {
        val screen = original.copy(displayWidth=640,displayHeight=1280,imageWidth=320,imageHeight=640)
        val path = screen.contactRegion(PhoneStroke(320f,800f,320f,0,300),2f)!!
        fun grid(changed: Int) = PhonePixelGrid(320,640,List(200) {
            if (it == changed) byteArrayOf(1) else byteArrayOf(0)
        })
        val baseline = grid(-1)
        assertTrue(baseline.matches(grid(99),path)) // fading scrollbar
        assertFalse(baseline.matches(grid(85),path)) // middle of the swipe
        assertFalse(baseline.matches(grid(125),path)) // contact start
        assertFalse(baseline.matches(grid(55),path)) // contact end
        assertFalse(baseline.matches(null,path))
        assertFalse(baseline.matches(PhonePixelGrid(640,320,emptyList()),path))
    }
    @Test fun changingAnyCapturedTargetEvidenceRequiresNewObservation() {
        val changes = listOf(original.copy(packageName="other.app"), original.copy(windowId=8),
            original.copy(rotation=1), original.copy(revision=13L), original.copy(appBounds=listOf(0,0,1080,2200)),
            original.copy(maskedBounds=emptyList()), original.copy(imageWidth=1080), original.copy(imageHeight=2200), original.copy(displayWidth=1440),
            original.copy(displayHeight=2400), original.copy(fingerprint="different-pixels"),
            original.copy(controls=listOf("node0:other-editor:focused:editable")), original.copy(editorSignature="field2:text"))
        changes.forEach { assertEquals("new-frame", refreshed(it)) }
    }
    @Test fun identicalLookingReplacementEditorCannotInheritInput() {
        assertEquals("new-frame", refreshed(original, currentEditor=Any()))
        assertEquals("new-frame", refreshed(original, sameControls=false))
    }
    @Test fun explicitObservationActionOrCancellationCannotReviveOldEvidence() {
        assertEquals("new-frame", refreshed(original, previous=null))
        assertEquals("new-frame", retainPhoneObservationId("", original, editor, "new-frame", original, editor, true))
    }
}
