package com.nexa.mobile

import android.app.NotificationManager
import android.content.Intent
import android.os.SystemClock
import android.view.GestureDetector
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import com.fasterxml.jackson.databind.ObjectMapper
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

@RunWith(AndroidJUnit4::class)
class PhoneControlInstrumentedTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private lateinit var service: PhoneAccessibilityService
    @Test fun feedbackUsesFullDisplayWithoutStealingInputOrEnteringTheCapture() {
        org.junit.Assume.assumeTrue(android.os.Build.VERSION.SDK_INT >= 30)
        lateinit var glow: PhoneControlGlow
        instrumentation.runOnMainSync {
            // A previous gesture test can leave the service's 4.5-second
            // readback indicator alive. Exercise just one border here.
            service.cancelAllRequests()
            glow = PhoneControlGlow(service)
            glow.beginOperation(true)
        }
        try {
            val manager = service.getSystemService(android.view.WindowManager::class.java)
            val expected = manager.maximumWindowMetrics.bounds
            val deadline = SystemClock.elapsedRealtime() + 2500
            var rect: android.graphics.Rect? = null
            do {
                SystemClock.sleep(40)
                instrumentation.runOnMainSync { rect = glow.boundsOnDisplay() }
            } while (rect == null && SystemClock.elapsedRealtime() < deadline)
            assertEquals("Border must reach y=0 and both display edges", expected, rect)
            val automation = instrumentation.getUiAutomation(android.app.UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
            fun topEdge(label:String): IntArray {
                SystemClock.sleep(500)
                val bitmap = requireNotNull(automation.takeScreenshot())
                return try {
                    java.io.File(instrumentation.targetContext.getExternalFilesDir(null),"edge-$label.png").outputStream().use { bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG,100,it) }
                    assertEquals(expected.width(), bitmap.width)
                    assertEquals(expected.height(), bitmap.height)
                    IntArray(bitmap.width / 2) { x -> bitmap.getPixel(x + bitmap.width / 4, 1) }
                } finally { bitmap.recycle() }
            }
            val visibleTop = topEdge("active")
            instrumentation.runOnMainSync {
                val flags = physicalOverlayLayout().flags
                assertTrue(flags and android.view.WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE != 0)
                assertTrue(flags and android.view.WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE != 0)
                assertTrue(PhoneControlFixtureActivity.current?.hasWindowFocus() == true)
                glow.suspend()
                assertNull(glow.boundsOnDisplay())
            }
            val hiddenTop = topEdge("hidden")
            assertTrue("The visible border must reach the top system bar, not just its layout bounds",
                visibleTop.indices.count { visibleTop[it] != hiddenTop[it] } > visibleTop.size / 2)
            instrumentation.runOnMainSync {
                glow.restore()
            }
            instrumentation.waitForIdleSync()
            instrumentation.runOnMainSync { assertEquals(expected, glow.boundsOnDisplay()) }
        } finally {
            instrumentation.runOnMainSync { glow.close() }
        }
    }
    // Optional end-to-end driver for an offline, app-private two-field
    // fixture. Only counters enter from the host. It cannot supply commands,
    // text, package names or positions, or see anything outside this activity.
    @Test fun controlBenchmarkFields() {
        val options=InstrumentationRegistry.getArguments()
        val key=options.getString("nexaBenchmark")
        org.junit.Assume.assumeTrue(key?.matches(Regex("[a-f0-9]{32}"))==true)
        val dir=java.io.File(instrumentation.targetContext.cacheDir, "accept-$key")
        check(dir.mkdir())
        fun write(name:String,value:String){
            val tmp=java.io.File(dir,"pending")
            tmp.writeText(value)
            check(tmp.renameTo(java.io.File(dir,name)))
        }
        val activity=requireNotNull(PhoneControlFixtureActivity.current)
        lateinit var fields:List<android.widget.EditText>
        val labels=listOf("标题","城市")
        val values=listOf("春天","杭州")
        try {
            instrumentation.runOnMainSync {
                val form=android.widget.LinearLayout(activity).apply {
                    orientation=android.widget.LinearLayout.VERTICAL
                    setPadding(30,100,30,30)
                    isFocusableInTouchMode=true
                }
                fields=labels.map { name-> android.widget.EditText(activity).apply {
                    hint=name; inputType=android.text.InputType.TYPE_CLASS_TEXT
                    showSoftInputOnFocus=false;form.addView(this)
                }}
                activity.setContentView(form); form.requestFocus()
            }
            instrumentation.waitForIdleSync()
            SystemClock.sleep(500)
            var frame=call(JSONObject().put("action","observe"))
            fun ids():org.json.JSONArray {
                check(frame.getString("packageName")==activity.packageName)
                val nodes=frame.getJSONArray("nodes")
                return org.json.JSONArray(labels.map { label ->
                    (0 until nodes.length()).map { nodes.getJSONObject(it) }
                        .single { it.optString("fieldLabel")==label }.getInt("nodeId")
                })
            }
            ids()
            write("0.json",frame.toString())
            val deadline=SystemClock.elapsedRealtime()+90000
            var batch:Boolean?=null
            for(i in fields.indices) {
                val trigger=java.io.File(dir,"step$i")
                while(!trigger.exists() && SystemClock.elapsedRealtime()<deadline)SystemClock.sleep(12)
                val mode=trigger.readText().trim()
                check(mode=="batch" || mode=="single")
                if(batch==null)batch=mode=="batch"
                check(batch==(mode=="batch"))
                val targets=ids()
                val action=args(frame,"set_text").put("text",values[i]).put("nodeId",targets.getInt(i)).put("nexaFastFeedback",true)
                if(batch==true) action.put("nexaSequence",JSONObject().put("index",i).put("nodeIds",targets).put("labels",org.json.JSONArray(labels)))
                instrumentation.runOnMainSync {
                    check(PhoneControlFixtureActivity.current===activity && activity.hasWindowFocus())
                    check(fields[i].text.isEmpty() && fields[i].hint==labels[i])
                }
                frame=call(action)
                assertTrue(summary(frame),frame.optBoolean("textMatched"))
                check(frame.getString("packageName")==activity.packageName)
                instrumentation.runOnMainSync {assertEquals(values[i],fields[i].text.toString())}
                write("${i+1}.json",frame.toString())
            }
            val done=java.io.File(dir,"done")
            while(!done.exists() && SystemClock.elapsedRealtime()<deadline)SystemClock.sleep(20)
            instrumentation.runOnMainSync {assertEquals(values,fields.map{it.text.toString()})}
        } finally {
            dir.listFiles()?.filter { it.isFile }?.forEach {it.delete()}
            dir.delete()
        }
    }

    @Test fun namedEditorThenScrollUsesFreshNodesAndOnlyTargetEvents() {
        val activity=requireNotNull(PhoneControlFixtureActivity.current)
        lateinit var editor:android.widget.EditText
        lateinit var pane:android.widget.ScrollView
        lateinit var fields:android.widget.LinearLayout
        var deliveries=0
        instrumentation.runOnMainSync {
            fields=android.widget.LinearLayout(activity).apply{
                orientation=android.widget.LinearLayout.VERTICAL
                isFocusableInTouchMode=true
                setPadding(20,90,20,25)
            }
            editor=android.widget.EditText(activity).apply{
                hint="客户"
                inputType=android.text.InputType.TYPE_CLASS_TEXT
                showSoftInputOnFocus=false
                setOnClickListener{deliveries++}
            }
            fields.addView(editor)
            repeat(48){ i ->fields.addView(android.widget.TextView(activity).apply{text="Entry $i";minHeight=80})}
            pane=android.widget.ScrollView(activity).apply{addView(fields)}
            activity.setContentView(pane)
            fields.requestFocus()
        }
        instrumentation.waitForIdleSync()
        fun id(frame: JSONObject,prop:String):Int{
            val nodes=frame.getJSONArray("nodes")
            return (0 until nodes.length()).map {nodes.getJSONObject(it)}.single{it.optBoolean(prop)}.getInt("nodeId")
        }
        val before=call(JSONObject().put("action","observe"))
        val old=id(before,"editable")
        instrumentation.runOnMainSync {
            fields.addView(android.widget.TextView(activity).apply{text="Contacts";minHeight=55},0)
        }
        instrumentation.waitForIdleSync()
        val stale=call(args(before,"click").put("nodeId",old).put("nexaFastFeedback",true))
        assertEquals(summary(stale),"stale_observation",stale.optString("code"))
        assertFalse(stale.getBoolean("actionPerformed"))
        assertEquals(0,deliveries)
        val observed=call(JSONObject().put("action","observe"))
        val current=id(observed,"editable")
        assertNotEquals(old,current)
        val focus=call(args(observed,"click").put("nodeId",current).put("nexaFastFeedback",true))
        assertEquals(summary(focus),"editor_focused",focus.optString("nativeEffect"))
        assertEquals(current,focus.getInt("effectNodeId"))
        assertTrue(focus.getBoolean("verified"))
        val write=call(args(focus,"set_text").put("nodeId",id(focus,"editable")).put("text","杭州").put("nexaFastFeedback",true))
        assertTrue(summary(write),write.optBoolean("textMatched"))
        val scrollId=id(write,"scrollable")
        val moved=call(args(write,"scroll_forward").put("nodeId",scrollId).put("nexaFastFeedback",true))
        assertEquals(summary(moved),"target_scrolled",moved.optString("nativeEffect"))
        assertEquals(scrollId,moved.getInt("effectNodeId"))
        assertTrue(moved.getBoolean("verified"))
        instrumentation.runOnMainSync {
            assertTrue(pane.scrollY>0)
            assertEquals(1,deliveries)
            assertEquals("杭州",editor.text.toString())
        }
    }

    @Test fun sixFieldSequenceChecksEveryTargetBeforeContinuing() {
        org.junit.Assume.assumeTrue(android.os.Build.VERSION.SDK_INT >= 30)
        val activity = requireNotNull(PhoneControlFixtureActivity.current)
        val labels = (1..6).map { "Field $it" }
        instrumentation.runOnMainSync {
            val panel = android.widget.LinearLayout(activity).apply {
                orientation = android.widget.LinearLayout.VERTICAL
                setPadding(30,60,30,30)
                isFocusableInTouchMode = true
            }
            for (label in labels) panel.addView(android.widget.EditText(activity).apply {
                hint = label
                inputType = android.text.InputType.TYPE_CLASS_TEXT
                showSoftInputOnFocus = false
            })
            activity.setContentView(panel)
            panel.requestFocus()
        }
        instrumentation.waitForIdleSync()
        var state = call(JSONObject().put("action","observe"))
        val nodes = state.getJSONArray("nodes")
        var ids = org.json.JSONArray(labels.map { label ->
            (0 until nodes.length()).map { nodes.getJSONObject(it) }
                .single { it.optString("fieldLabel")==label }.getInt("nodeId")
        })
        for (i in labels.indices) {
            val marker = JSONObject().put("index",i).put("nodeIds",ids).put("labels",org.json.JSONArray(labels))
            state = call(args(state,"set_text").put("text","Value $i").put("nodeId",ids.getInt(i))
                .put("nexaFastFeedback",true).put("nexaSequence",marker))
            assertTrue(summary(state), state.optBoolean("textMatched") && state.has("nativeSequence"))
            ids = state.getJSONObject("nativeSequence").getJSONArray("nodeIds")
            assertEquals(6, ids.length())
        }
    }

    @Test fun verifiedSequenceRebindsTwoBlankFieldsAndBlocksAChangedPurpose() {
        org.junit.Assume.assumeTrue(android.os.Build.VERSION.SDK_INT >= 30)
        val activity = requireNotNull(PhoneControlFixtureActivity.current)
        lateinit var city: android.widget.EditText
        lateinit var title: android.widget.EditText
        instrumentation.runOnMainSync {
            val panel = android.widget.LinearLayout(activity).apply {
                orientation = android.widget.LinearLayout.VERTICAL
                setPadding(60,160,60,60)
                isFocusableInTouchMode = true
            }
            fun field(label: String) = android.widget.EditText(activity).apply {
                hint = label
                inputType = android.text.InputType.TYPE_CLASS_TEXT
                showSoftInputOnFocus = false
                panel.addView(this)
            }
            title = field("Title")
            city = field("City")
            activity.setContentView(panel)
            panel.requestFocus()
        }
        instrumentation.waitForIdleSync()
        SystemClock.sleep(400)
        fun nodeId(state: JSONObject, label: String): Int {
            val nodes = state.getJSONArray("nodes")
            return (0 until nodes.length()).map { nodes.getJSONObject(it) }
                .single { it.optString("fieldLabel") == label }.getInt("nodeId")
        }
        val baseline = call(JSONObject().put("action","observe"))
        val t0 = SystemClock.elapsedRealtime()
        val plainFirst = call(args(baseline,"set_text").put("text","Example").put("nodeId",nodeId(baseline,"Title"))
            .put("nexaFastFeedback",true))
        val t1 = SystemClock.elapsedRealtime()
        val plainSecond = call(args(plainFirst,"set_text").put("text","Hangzhou").put("nodeId",nodeId(plainFirst,"City"))
            .put("nexaFastFeedback",true))
        val t2 = SystemClock.elapsedRealtime()
        assertTrue(summary(plainFirst),plainFirst.optBoolean("textMatched"))
        assertTrue(summary(plainSecond),plainSecond.optBoolean("textMatched"))
        instrumentation.runOnMainSync {
            title.text.clear()
            city.text.clear()
            (title.parent as android.view.View).requestFocus()
        }
        val initial = call(JSONObject().put("action","observe"))
        val ids = org.json.JSONArray(listOf(nodeId(initial,"Title"), nodeId(initial,"City")))
        fun write(state:JSONObject, step:Int, fields:org.json.JSONArray, value:String):JSONObject {
            return call(args(state,"set_text").put("text",value).put("nodeId",fields.getInt(step))
                .put("nexaFastFeedback",true).put("nexaSequence",JSONObject().put("index",step)
                    .put("nodeIds",fields).put("labels",org.json.JSONArray(listOf("Title","City")))))
        }
        val t3 = SystemClock.elapsedRealtime()
        val first = write(initial,0,ids,"Example")
        val t4 = SystemClock.elapsedRealtime()
        assertTrue(summary(first),first.has("nativeSequence") && first.has("image") && first.optBoolean("textMatched"))
        val second = write(first,1,first.getJSONObject("nativeSequence").getJSONArray("nodeIds"),"Hangzhou")
        val t5 = SystemClock.elapsedRealtime()
        android.util.Log.i("NexaSequenceTest", "Native fixture two plain calls ms=[${t1-t0},${t2-t1}] total=${t2-t0}, two witnessed calls with fresh screenshots ms=[${t4-t3},${t5-t4}] total=${t5-t3}")
        assertTrue(summary(second),second.has("nativeSequence") && second.has("image") && second.optBoolean("textMatched"))
        instrumentation.runOnMainSync {
            assertEquals("Example",title.text.toString())
            assertEquals("Hangzhou",city.text.toString())
            title.text.clear()
            city.text.clear()
            city.hint = "Changed"
        }
        val changed = call(JSONObject().put("action","observe"))
        val stale = write(changed,0,org.json.JSONArray(listOf(nodeId(changed,"Title"),nodeId(changed,"Changed"))),"blocked")
        assertFalse(summary(stale), stale.optBoolean("actionPerformed"))
        instrumentation.runOnMainSync { assertTrue(title.text.isEmpty()) }
    }

    @Test fun gameSurfaceCapturesActualCompositorPixelsWithAssistantOverlay() {
        org.junit.Assume.assumeTrue(android.os.Build.VERSION.SDK_INT >= 30)
        val ready = CountDownLatch(1)
        val activity = requireNotNull(PhoneControlFixtureActivity.current)
        val prior = service.getSharedPreferences("phone-assistant", android.content.Context.MODE_PRIVATE).getBoolean("overlay",false)
        try {
            instrumentation.runOnMainSync {
                // Render outside the ordinary View tree, as a GL game would.
                val surface = android.view.SurfaceView(activity)
                surface.holder.addCallback(object : android.view.SurfaceHolder.Callback {
                    override fun surfaceCreated(holder: android.view.SurfaceHolder) {}
                    override fun surfaceDestroyed(holder: android.view.SurfaceHolder) {}
                    override fun surfaceChanged(holder: android.view.SurfaceHolder, format: Int, width: Int, height: Int) {
                        val canvas = holder.lockCanvas() ?: return
                        try {
                            canvas.drawColor(android.graphics.Color.rgb(12, 175, 90))
                            val color = android.graphics.Paint().apply { this.color = android.graphics.Color.rgb(235, 54, 31) }
                            canvas.drawRect(width * .5f, 0f, width.toFloat(), height.toFloat(), color)
                        } finally { holder.unlockCanvasAndPost(canvas) }
                        ready.countDown()
                    }
                })
                activity.setContentView(surface)
                activity.window.insetsController?.hide(android.view.WindowInsets.Type.systemBars())
                service.setOverlay(true)
            }
            assertTrue("Surface renderer did not initialize",ready.await(4,TimeUnit.SECONDS))
            instrumentation.waitForIdleSync()
            SystemClock.sleep(600)
            val state = call(JSONObject().put("action","screenshot"))
            assertTrue(summary(state), state.has("image"))
            val image = state.getJSONObject("image")
            val display = service.getSystemService(android.view.WindowManager::class.java).maximumWindowMetrics.bounds
            assertEquals(display.width(), image.getInt("displayWidth"))
            assertEquals(display.height(), image.getInt("displayHeight"))
            val bytes = android.util.Base64.decode(image.getString("base64"), android.util.Base64.DEFAULT)
            val frame = requireNotNull(android.graphics.BitmapFactory.decodeByteArray(bytes,0,bytes.size))
            try {
                val left = frame.getPixel(frame.width/4,frame.height/2)
                val right = frame.getPixel(3*frame.width/4,frame.height/2)
                assertTrue("No green renderer pixels",android.graphics.Color.green(left) > 145 && android.graphics.Color.red(left) < 60)
                assertTrue("No red renderer pixels",android.graphics.Color.red(right) > 200 && android.graphics.Color.green(right) < 85)
            } finally {frame.recycle()}
            assertFalse(state.optBoolean("actionPerformed"))
        } finally {
            instrumentation.runOnMainSync {
                service.setOverlay(prior)
                activity.window.insetsController?.show(android.view.WindowInsets.Type.systemBars())
            }
        }
    }

    @Test fun floatingAssistantAnimatesAndReleasesItsWindow() {
        val automation = instrumentation.getUiAutomation(android.app.UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
        automation.serviceInfo = automation.serviceInfo.apply { flags = flags or android.accessibilityservice.AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS }
        fun durationScale(value: Int) { android.os.ParcelFileDescriptor.AutoCloseInputStream(automation.executeShellCommand("settings put global animator_duration_scale $value")).use { it.readBytes() } }
        fun capture(name: String): android.graphics.Bitmap {
            val bitmap = requireNotNull(automation.takeScreenshot())
            java.io.File(instrumentation.targetContext.getExternalFilesDir(null), name).outputStream().use { bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }
            return bitmap
        }
        lateinit var overlay: PhoneAssistantOverlay
        durationScale(1)
        try {
            instrumentation.runOnMainSync { service.setOverlay(false); overlay = PhoneAssistantOverlay(service); overlay.show() }
            val bounds = android.graphics.Rect()
            val attachDeadline = SystemClock.elapsedRealtime() + 3000
            fun attached() = automation.windows.firstOrNull {
                it.type == android.view.accessibility.AccessibilityWindowInfo.TYPE_ACCESSIBILITY_OVERLAY
            }
            var found = attached()
            while (found == null && SystemClock.elapsedRealtime() < attachDeadline) {
                SystemClock.sleep(40)
                found = attached()
            }
            val window = requireNotNull(found) { "The floating assistant never attached" }
            window.getBoundsInScreen(bounds)
            fun pixels(bitmap: android.graphics.Bitmap): IntArray { val result = IntArray(bounds.width()*bounds.height()); bitmap.getPixels(result,0,bounds.width(),bounds.left,bounds.top,bounds.width(),bounds.height()); bitmap.recycle(); return result }
            val first = pixels(capture("overlay-floating-first.png"))
            SystemClock.sleep(1100)
            val floating = pixels(capture("overlay-floating-second.png"))
            assertTrue("Floating surface should visibly move while idle", first.indices.count { first[it] != floating[it] } > 50)
            instrumentation.runOnMainSync { overlay.suspend() }
            SystemClock.sleep(100)
            val hidden = pixels(capture("overlay-suspended.png"))
            assertTrue("Suspended overlay must disappear during phone control", hidden.indices.count { hidden[it] != floating[it] } > 100)
            instrumentation.runOnMainSync { overlay.restore() }
            SystemClock.sleep(150)
            val restored = pixels(capture("overlay-restored.png"))
            assertTrue("Restoring resumes the visible surface", hidden.indices.count { hidden[it] != restored[it] } > 100)
            instrumentation.runOnMainSync { overlay.hide() }
            val deadline = SystemClock.elapsedRealtime() + 2000
            while (automation.windows.any { it.id == window.id } && SystemClock.elapsedRealtime() < deadline) SystemClock.sleep(40)
            assertFalse("The assistant window must detach on hide", automation.windows.any { it.id == window.id })
        } finally { instrumentation.runOnMainSync { runCatching { overlay.hide() } }; durationScale(0) }
    }

    @Test fun settingsEncryptionKeySurvivesStoreReopen() {
        val store = SecretStore(instrumentation.targetContext)
        val previous = store.read("settings-key")
        try {
            store.write("settings-key", "native-settings-key-fixture")
            assertEquals("native-settings-key-fixture", SecretStore(instrumentation.targetContext).read("settings-key"))
            val raw = instrumentation.targetContext.getSharedPreferences("nexa_secrets", android.content.Context.MODE_PRIVATE).getString("settings-key", "")
            assertFalse(raw.orEmpty().contains("native-settings-key-fixture"))
        } finally { store.write("settings-key", previous) }
    }
    @Before fun openFixture() {
        val automation = instrumentation.getUiAutomation(android.app.UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
        // Replacing a debug APK can leave the emulator binding to a dead
        // instance. Writing the identical component again cannot rebind it.
        val enabled = android.provider.Settings.Secure.getString(instrumentation.targetContext.contentResolver,
            android.provider.Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES)
        if (PhoneAccessibilityService.instance == null &&
            enabled?.let { android.content.ComponentName.unflattenFromString(it) } ==
                android.content.ComponentName(instrumentation.targetContext, PhoneAccessibilityService::class.java)) {
            android.os.ParcelFileDescriptor.AutoCloseInputStream(
                automation.executeShellCommand("settings delete secure enabled_accessibility_services")
            ).use { it.readBytes() }
        }
        for (command in listOf("settings put global window_animation_scale 0", "settings put global transition_animation_scale 0", "settings put global animator_duration_scale 0", "settings put secure enabled_accessibility_services com.nexa.mobile/.PhoneAccessibilityService", "settings put secure accessibility_enabled 1")) {
            android.os.ParcelFileDescriptor.AutoCloseInputStream(automation.executeShellCommand(command)).use { it.readBytes() }
        }
        val previous = PhoneControlFixtureActivity.current
        instrumentation.targetContext.startActivity(Intent(instrumentation.targetContext, PhoneControlFixtureActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK))
        val deadline = SystemClock.elapsedRealtime() + 10_000
        var ready = false
        do {
            instrumentation.runOnMainSync { ready = PhoneAccessibilityService.instance != null && PhoneControlFixtureActivity.current?.let { it !== previous && it.hasWindowFocus() } == true }
            if (!ready) SystemClock.sleep(50)
        } while (!ready && SystemClock.elapsedRealtime() < deadline)
        assertTrue("Phone control fixture did not receive focus", ready)
        service = requireNotNull(PhoneAccessibilityService.instance)
        TaskService.stopRequested.set(false)
        instrumentation.waitForIdleSync()
        automation.waitForIdle(300, 5_000)
    }
    private fun call(args: JSONObject, interrupt: Boolean = false): JSONObject {
        val done = CountDownLatch(1)
        var result = JSONObject()
        val invoke = Invoke(1, "phoneControl", 1, 2, { callback, data ->
            result = JSONObject(data).apply { if (callback == 2L) put("nativeError", true) }
            done.countDown()
        }, args.toString(), ObjectMapper())
        instrumentation.runOnMainSync {
            service.execute(invoke)
            if (interrupt) android.os.Handler(android.os.Looper.getMainLooper()).post { service.onInterrupt() }
        }
        assertTrue("Native operation timed out", done.await(15, TimeUnit.SECONDS))
        return result
    }
    private fun node(state: JSONObject, description: String): JSONObject {
        val nodes = state.getJSONArray("nodes")
        return (0 until nodes.length()).map { nodes.getJSONObject(it) }.firstOrNull { it.optString("description").equals(description, true) || it.optString("text").equals(description, true) }
            ?: throw AssertionError("Missing $description in $nodes")
    }
    private fun args(state: JSONObject, action: String) = JSONObject().put("action", action).put("observationId", state.getString("observationId")).put("packageName", state.getString("packageName"))
    private fun summary(state: JSONObject) = JSONObject(state.toString()).apply { optJSONObject("image")?.remove("base64") }.toString()

    @Test fun releasedComposerRequestCannotCaptureOrStopALaterDictation() {
        val automation = instrumentation.getUiAutomation(android.app.UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
        android.os.ParcelFileDescriptor.AutoCloseInputStream(automation.executeShellCommand("pm grant com.nexa.mobile android.permission.RECORD_AUDIO")).use { it.readBytes() }
        lateinit var plugin: PhonePlugin
        instrumentation.runOnMainSync { plugin = PhonePlugin(requireNotNull(PhoneControlFixtureActivity.current)) }
        fun send(action: String, id: String, callback: (Long, String) -> Unit = { code, _ -> assertEquals(1L, code) }) {
            val args = JSONObject().put("action", action).put("requestId", id).put("mode", "cloud")
            val invoke = Invoke(1, "speech", 1, 2, callback, args.toString(), ObjectMapper())
            instrumentation.runOnMainSync { plugin.speech(invoke) }
        }
        send("configure", "old"); send("prepare", "old"); send("finish", "old")
        send("listen", "old") { code, data -> assertEquals(2L, code); assertTrue(data.contains("speech_cancelled")) }
        send("prepare", "new")
        val done = CountDownLatch(1); var audio = ""; var code = 0L
        send("listen", "new") { resultCode, data -> code = resultCode; audio = data; done.countDown() }
        try {
            send("cancel", "old")
            assertFalse("Stale cancellation interrupted a newer capture", done.await(650, TimeUnit.MILLISECONDS))
            send("finish", "new")
            assertTrue(done.await(8, TimeUnit.SECONDS)); assertEquals(1L, code)
            assertTrue(JSONObject(audio).getString("audioBase64").isNotBlank())
        } finally { send("cancel", "new") }
    }

    @Test fun cloudDictationCapturesBoundedWavAndCancellationDiscardsAudio() {
        assertEquals(0f, PhoneAudioRecorder.pcmLevel(ByteArray(16), 16), 0f)
        val halfVolume = PhoneAudioRecorder.pcmLevel(byteArrayOf(0, 64), 2)
        assertTrue(halfVolume in .89f.. .91f)
        assertEquals(halfVolume, PhoneAudioRecorder.pcmLevel(byteArrayOf(64, 0), 2, bigEndian = true), 0f)
        val automation = instrumentation.getUiAutomation(android.app.UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
        android.os.ParcelFileDescriptor.AutoCloseInputStream(automation.executeShellCommand("pm grant com.nexa.mobile android.permission.RECORD_AUDIO")).use { it.readBytes() }
        lateinit var speech: PhoneSpeech
        val done = CountDownLatch(1); var result = JSONObject(); var rejected = false
        val invoke = Invoke(1, "speech", 1, 2, { callback, data -> rejected = callback == 2L; result = JSONObject(data); done.countDown() }, "{}", ObjectMapper())
        instrumentation.runOnMainSync {
            speech = PhoneSpeech(requireNotNull(PhoneControlFixtureActivity.current))
            speech.configure(JSObject().apply { put("mode", "cloud") })
            speech.listen(invoke)
        }
        try {
            SystemClock.sleep(650)
            instrumentation.runOnMainSync { speech.finishListening() }
            assertTrue(done.await(8, TimeUnit.SECONDS)); assertFalse(result.toString(), rejected)
            val wav = android.util.Base64.decode(result.getString("audioBase64"), android.util.Base64.DEFAULT)
            assertEquals("RIFF", String(wav.copyOfRange(0, 4)))
            assertEquals("WAVE", String(wav.copyOfRange(8, 12)))
            assertTrue(wav.size > 44 && wav.size <= PhoneAudioRecorder.MAX_BYTES + 44)
            assertEquals(wav.size - 44, java.nio.ByteBuffer.wrap(wav, 40, 4).order(java.nio.ByteOrder.LITTLE_ENDIAN).int)
            val cancelled = CountDownLatch(1); var cancelledResult = ""
            val second = Invoke(2, "speech", 3, 4, { callback, data -> assertEquals(4L, callback); cancelledResult = data; cancelled.countDown() }, "{}", ObjectMapper())
            instrumentation.runOnMainSync { speech.listen(second); speech.cancelListening() }
            assertTrue(cancelled.await(8, TimeUnit.SECONDS)); assertTrue(cancelledResult.contains("speech_cancelled")); assertFalse(cancelledResult.contains("audioBase64"))
        } finally { instrumentation.runOnMainSync { speech.configure(JSObject().apply { put("mode", "system"); put("outputMode", "system") }); speech.destroy() } }
    }

    @Test fun cloudReadAloudPlaysProviderWavWithoutAWebViewOrDiskFile() {
        val complete = CountDownLatch(1); var rejected = false; var result = ""
        val args = JSONObject().put("audioBase64", android.util.Base64.encodeToString(PhoneAudioRecorder.wav(ByteArray(8000)), android.util.Base64.NO_WRAP))
        val invoke = Invoke(1, "speech", 1, 2, { callback, data -> rejected = callback == 2L; result = data; complete.countDown() }, args.toString(), ObjectMapper())
        val player = PhoneAudioPlayer()
        try {
            val cancelled = CountDownLatch(1)
            val previous = Invoke(2, "speech", 3, 4, { _, _ -> cancelled.countDown() }, args.toString(), ObjectMapper())
            instrumentation.runOnMainSync { player.play(previous); player.stop(); player.play(invoke) }
            assertTrue(cancelled.await(1, TimeUnit.SECONDS))
            assertTrue("Native playback did not finish", complete.await(10, TimeUnit.SECONDS))
            assertFalse(result, rejected)
        } finally { instrumentation.runOnMainSync { player.close() } }
    }

    @Test fun emptyRecognitionIsNotReportedAsSuccessfulDictation() {
        var callbackId = 0L
        var payload = ""
        instrumentation.runOnMainSync {
            val speech = PhoneSpeech(requireNotNull(PhoneControlFixtureActivity.current))
            try {
                val invoke = Invoke(1, "speech", 1, 2, { id, data -> callbackId = id; payload = data }, "{}", ObjectMapper())
                PhoneSpeech::class.java.getDeclaredField("listening").apply { isAccessible = true }.set(speech, invoke)
                PhoneSpeech::class.java.getDeclaredMethod("finishRecognition", String::class.java, String::class.java,
                    Float::class.javaObjectType).apply { isAccessible = true }.invoke(speech, "", null, null)
                assertEquals("Empty recognition must explain why the microphone stopped: $payload", 2L, callbackId)
                assertTrue(payload, payload.contains("speech_no_match"))
            } finally { speech.destroy() }
        }
    }

    @Test fun recoveryNavigationDoesNotRequireAnUnreadableObservation() {
        // A null root invalidates the previous observation. Recovery navigation
        // must remain possible without authorizing a stale click or send.
        instrumentation.runOnMainSync {
            PhoneAccessibilityService::class.java.getDeclaredMethod("invalidate").apply { isAccessible = true }.invoke(service)
        }
        val home = call(JSONObject().put("action", "home"))
        assertTrue(summary(home), home.optBoolean("actionAccepted"))
        val opened = call(JSONObject().put("action", "open_app").put("packageName", "com.android.settings"))
        assertTrue(summary(opened), opened.optBoolean("actionAccepted"))
        val click = call(JSONObject().put("action", "click").put("nodeId", 0).put("packageName", "com.android.settings"))
        assertEquals(summary(click), "stale_observation", click.optString("code"))
        assertFalse(click.optBoolean("actionPerformed"))
    }

    @Test fun reverseControlStopsAndRejectsAnotherComputer() {
        val automation = instrumentation.getUiAutomation(android.app.UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
        android.os.ParcelFileDescriptor.AutoCloseInputStream(automation.executeShellCommand("pm grant com.nexa.mobile android.permission.POST_NOTIFICATIONS")).use { it.readBytes() }
        lateinit var plugin: PhonePlugin
        instrumentation.runOnMainSync { plugin = PhonePlugin(requireNotNull(PhoneControlFixtureActivity.current)) }
        fun blocked(channel: String) = Intent(NotificationManager.ACTION_NOTIFICATION_CHANNEL_BLOCK_STATE_CHANGED)
            .putExtra(NotificationManager.EXTRA_NOTIFICATION_CHANNEL_ID, channel)
            .putExtra(NotificationManager.EXTRA_BLOCKED_STATE, true)
        fun remote(action: String, host: String, interrupt: Boolean = false): JSONObject {
            val done = CountDownLatch(1); var result = JSONObject()
            val args = JSONObject().put("action",action).put("hostId",host).put("requestId",java.util.UUID.randomUUID().toString()).put("arguments",JSONObject().put("action", if (interrupt) "screenshot" else "observe"))
            val invoke = Invoke(1,"remoteControl",1,2,{ callback,data -> result=JSONObject(data).apply { if(callback==2L)put("nativeError",true) }; done.countDown() },args.toString(),ObjectMapper())
            instrumentation.runOnMainSync {
                plugin.remoteControl(invoke)
                // Deliver the channel event while the screenshot is pending.
                // Leave the emulator's real notification preferences intact.
                if (interrupt) android.os.Handler(android.os.Looper.getMainLooper()).post {
                    TaskService.refreshControlAccess(service, blocked(TaskService.STATUS_CHANNEL))
                }
            }
            assertTrue(done.await(8,TimeUnit.SECONDS)); return result
        }
        fun enable() {
            val enabled = remote("enable","computer-a")
            assertFalse(enabled.toString(), enabled.optBoolean("nativeError"))
            val deadline = SystemClock.elapsedRealtime() + 5_000
            while (!remote("status","computer-a").optBoolean("enabled")) {
                assertTrue("The foreground Stop notification was never posted", SystemClock.elapsedRealtime() < deadline)
                SystemClock.sleep(50)
            }
        }
        try {
            enable()
            assertTrue(remote("enable","computer-b").optBoolean("nativeError"))
            assertTrue(remote("status","computer-a").optBoolean("enabled"))
            assertTrue(remote("execute","computer-b").optBoolean("nativeError"))
            assertEquals("com.nexa.mobile",remote("execute","computer-a").optString("packageName"))
            assertFalse(remote("disable","computer-a").optBoolean("nativeError"))
            assertFalse(remote("status","computer-a").optBoolean("enabled"))
            assertTrue(remote("execute","computer-a").optBoolean("nativeError"))
            enable()
            instrumentation.runOnMainSync { TaskService.refreshControlAccess(service, blocked(TaskService.CHANNEL)) }
            assertTrue(remote("status","computer-a").optBoolean("enabled"))
            val stopped = remote("execute","computer-a", interrupt = true)
            assertEquals(summary(stopped), "phone_control_cancelled", stopped.optString("code"))
            assertFalse(stopped.has("nodes") || stopped.has("image"))
            assertTrue(PhoneAccess.status(service).getBoolean("taskNotifications"))
            assertNull(TaskService.remoteHost)
            assertFalse(remote("status","computer-a").optBoolean("enabled"))
            assertTrue(remote("execute","computer-a").optBoolean("nativeError"))
        } finally { remote("disable","computer-a") }
    }

    @Test fun speechPreferencesSurviveRecreationAndValidateNativeMode() {
        instrumentation.runOnMainSync {
            val activity = requireNotNull(PhoneControlFixtureActivity.current)
            val speech = PhoneSpeech(activity)
            try {
                speech.configure(JSObject().apply { put("mode","on_device"); put("language","zh-CN") })
                val restored = PhoneSpeech(activity)
                try {
                    assertEquals("on_device", restored.status().getString("mode"))
                    assertEquals("zh-CN", restored.status().getString("language"))
                    assertTrue(restored.status().has("systemAvailable"))
                    assertTrue(restored.status().has("onDeviceAvailable"))
                    try { restored.configure(JSObject().apply { put("mode","invalid") }); fail("Invalid engines must be rejected") } catch (_: IllegalArgumentException) {}
                    restored.configure(JSObject().apply { put("mode","system"); put("language","") })
                } finally { restored.destroy() }
            } finally { speech.destroy() }
        }
    }

    @Test fun coldTaskStartCanImmediatelyObserveThroughThePlugin() {
        val automation = instrumentation.getUiAutomation(android.app.UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
        if (android.os.Build.VERSION.SDK_INT >= 33) {
            android.os.ParcelFileDescriptor.AutoCloseInputStream(automation.executeShellCommand(
                "pm grant com.nexa.mobile android.permission.POST_NOTIFICATIONS")).use { it.readBytes() }
        }
        val activity = requireNotNull(PhoneControlFixtureActivity.current)
        val done = CountDownLatch(1)
        var result = JSONObject()
        try {
            instrumentation.runOnMainSync {
                val plugin = PhonePlugin(activity)
                // Send the next command synchronously when the bridge reports
                // readiness. A model round trip must not be required for this.
                val read = Invoke(1, "phoneControl", 1, 2, { _, data ->
                    result = JSONObject(data)
                    done.countDown()
                }, """{"action":"observe","nexaControlSession":"cold"}""", ObjectMapper())
                val start = Invoke(2, "taskService", 1, 2, { code, data ->
                    if (code == 1L) plugin.phoneControl(read)
                    else { result = JSONObject(data); done.countDown() }
                }, """{"active":true}""", ObjectMapper())
                plugin.taskService(start)
            }
            assertTrue(done.await(10,TimeUnit.SECONDS))
            assertTrue(summary(result),result.has("observationId"))
            assertEquals(activity.packageName, result.getString("packageName"))
        } finally {
            activity.stopService(Intent(activity, TaskService::class.java))
            instrumentation.waitForIdleSync()
        }
    }

    @Test fun buttonTapSurvivesUnrelatedRepaintAndTintButNotAnOverlay() {
        val activity = requireNotNull(PhoneControlFixtureActivity.current)
        val paint = android.graphics.Paint().apply { color = android.graphics.Color.BLUE }
        lateinit var decoration: android.view.View
        instrumentation.runOnMainSync {
            val form = activity.findViewById<android.widget.TextView>(1003).parent as android.widget.LinearLayout
            decoration = object : android.view.View(activity) {
                override fun onDraw(canvas: android.graphics.Canvas) { canvas.drawPaint(paint) }
            }.apply { importantForAccessibility = android.view.View.IMPORTANT_FOR_ACCESSIBILITY_NO }
            form.addView(decoration, -1, 50)
            (decoration.layoutParams as android.widget.LinearLayout.LayoutParams).topMargin = 100
        }
        instrumentation.waitForIdleSync()
        val screen = call(JSONObject().put("action","screenshot"))
        val point = node(screen, "Apply message").getJSONArray("tapPoint")
        instrumentation.runOnMainSync { paint.color = android.graphics.Color.GREEN; decoration.invalidate() }
        instrumentation.waitForIdleSync()
        val result = call(args(screen, "tap").put("x", point.getInt(0)).put("y", point.getInt(1))
            .put("nexaFastFeedback", true))
        assertEquals(summary(result),"accessibility_click",result.optString("inputMethod"))
        assertEquals("Applied 1",node(result,"Applied 1").getString("text"))
        // Repaint the actual button without changing its label or node identity.
        val after = call(JSONObject().put("action","screenshot"))
        val target = node(after, "Apply message").getJSONArray("tapPoint")
        instrumentation.runOnMainSync {
            val parent = activity.findViewById<android.widget.TextView>(1003).parent as android.widget.LinearLayout
            val button = parent.getChildAt(parent.indexOfChild(activity.findViewById(1003)) - 1)
            button.background.setTint(android.graphics.Color.RED)
            button.invalidate()
        }
        instrumentation.waitForIdleSync()
        val changed = call(args(after, "tap").put("x",target.getInt(0)).put("y",target.getInt(1))
            .put("nexaFastFeedback",true))
        assertEquals(summary(changed),"accessibility_click",changed.optString("inputMethod"))
        assertEquals("Applied 2",node(changed,"Applied 2").getString("text"))
        val blocked = java.util.concurrent.atomic.AtomicBoolean()
        instrumentation.runOnMainSync {
            activity.addContentView(android.widget.Button(activity).apply {
                text = "Different action"
                setOnClickListener { blocked.set(true) }
            }, android.view.ViewGroup.LayoutParams(-1,-1))
        }
        instrumentation.waitForIdleSync()
        val covered = call(args(changed, "tap").put("x",target.getInt(0)).put("y",target.getInt(1))
            .put("nexaFastFeedback",true))
        assertEquals(summary(covered), "stale_observation", covered.optString("code"))
        assertFalse(covered.getBoolean("actionPerformed"))
        assertFalse(blocked.get())
    }

    @Test fun delayedScreenshotTapRevalidatesPixelsAndReturnsNextObservation() {
        val screen = call(JSONObject().put("action", "screenshot"))
        assertFalse(summary(screen), screen.optBoolean("nativeError"))
        val point = node(screen, "Apply message").getJSONArray("tapPoint")
        // Reproduce model/approval latency without a slow wall-clock test.
        instrumentation.runOnMainSync {
            val field = PhoneAccessibilityService::class.java.getDeclaredField("observedAt").apply { isAccessible = true }
            field.setLong(service, SystemClock.elapsedRealtime() - 20_000)
        }
        val tapped = call(args(screen, "tap").put("x", point.getInt(0)).put("y", point.getInt(1))
            .put("nexaFastFeedback", true))
        assertEquals(summary(tapped), "accessibility_click", tapped.optString("inputMethod"))
        assertFalse(summary(tapped), tapped.optBoolean("nativeError"))
        assertTrue(summary(tapped), tapped.optBoolean("actionAccepted"))
        assertNotEquals(screen.getString("observationId"), tapped.optString("observationId"))
        assertEquals("Applied 1", node(tapped, "Applied 1").getString("text"))
    }

    @Test fun physicalSingleTapsWithOverlayReachTheRequestedPointOncePerFrame() {
        val contacts = java.util.concurrent.CopyOnWriteArrayList<Pair<Float, Float>>()
        val prior = service.getSharedPreferences("phone-assistant", android.content.Context.MODE_PRIVATE)
            .getBoolean("overlay",false)
        try {
            instrumentation.runOnMainSync {
                val activity = requireNotNull(PhoneControlFixtureActivity.current)
                val label = activity.findViewById<android.widget.TextView>(1003)
                val parent = label.parent as android.widget.LinearLayout
                parent.getChildAt(parent.indexOfChild(label)-1).setOnTouchListener { _, event ->
                    if (event.actionMasked == MotionEvent.ACTION_DOWN) contacts.add(event.rawX to event.rawY)
                    false
                }
                service.setOverlay(true)
            }
            instrumentation.waitForIdleSync()
            var frame = call(JSONObject().put("action","screenshot"))
            for (step in 1..3) {
                val point = node(frame,"Apply message").getJSONArray("tapPoint")
                val x = point.getInt(0)+step*2
                val y = point.getInt(1)
                val image = frame.getJSONObject("image")
                frame = call(args(frame,"tap").put("x",x).put("y",y).put("nexaFastFeedback",true))
                assertEquals(summary(frame),"tap",frame.optString("inputMethod"))
                assertEquals(step,contacts.size)
                assertEquals(x*image.getInt("displayWidth").toFloat()/image.getInt("width"), contacts.last().first, 1f)
                assertEquals(y*image.getInt("displayHeight").toFloat()/image.getInt("height"), contacts.last().second, 1f)
                assertEquals("Applied $step",node(frame,"Applied $step").getString("text"))
            }
        } finally { instrumentation.runOnMainSync { service.setOverlay(prior) } }
    }

    @Test fun explicitDoubleTapUsesTheProjectedPointOfOneScreenshot() {
        // Android can coalesce View.performClick callbacks under load.
        // Verify actual target contacts and system double-tap recognition.
        val contacts = java.util.concurrent.CopyOnWriteArrayList<Int>()
        val doubles = java.util.concurrent.atomic.AtomicInteger()
        instrumentation.runOnMainSync {
            val activity = requireNotNull(PhoneControlFixtureActivity.current)
            val result = activity.findViewById<android.widget.TextView>(1003)
            val form = result.parent as android.widget.LinearLayout
            val detector = GestureDetector(activity, object : GestureDetector.SimpleOnGestureListener() {
                override fun onDown(e: MotionEvent) = true
                override fun onDoubleTap(e: MotionEvent): Boolean { doubles.incrementAndGet(); return true }
            })
            form.getChildAt(form.indexOfChild(result) - 1).setOnTouchListener { _, event ->
                if (event.actionMasked != MotionEvent.ACTION_MOVE) contacts.add(event.actionMasked)
                detector.onTouchEvent(event)
                false
            }
        }
        val before = call(JSONObject().put("action","screenshot"))
        val button = node(before,"Apply message")
        val bounds = button.getJSONArray("screenshotBounds")
        val point = button.getJSONArray("tapPoint")
        assertTrue(point.getInt(0) in bounds.getInt(0) until bounds.getInt(2))
        assertTrue(point.getInt(1) in bounds.getInt(1) until bounds.getInt(3))
        val result = call(args(before,"tap").put("x",point.getInt(0)).put("y",point.getInt(1))
            .put("tapCount",2).put("nexaFastFeedback",true))
        assertTrue(summary(result),result.optBoolean("actionPerformed"))
        assertFalse(result.getBoolean("actionOutcomeUnknown"))
        assertTrue(result.getBoolean("screenChanged"))
        assertEquals("double_tap",result.getString("inputMethod"))
        assertEquals(listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP, MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP), contacts)
        assertEquals(1, doubles.get())
    }

    @Test fun containerWithoutClickActionCannotTapItsSendChild() {
        val clicks = java.util.concurrent.atomic.AtomicInteger()
        instrumentation.runOnMainSync {
            val activity = requireNotNull(PhoneControlFixtureActivity.current)
            val container = object : android.widget.FrameLayout(activity) {
                override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
                    super.onInitializeAccessibilityNodeInfo(info)
                    info.removeAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_CLICK)
                }
            }
            container.contentDescription = "Message panel"
            container.setOnClickListener { clicks.incrementAndGet() }
            container.addView(android.widget.Button(activity).apply {
                text = "Send"
                setOnClickListener { clicks.incrementAndGet() }
            }, android.widget.FrameLayout.LayoutParams(-1, -1))
            activity.setContentView(container)
        }
        instrumentation.waitForIdleSync()
        val before = call(JSONObject().put("action","screenshot"))
        val panel = node(before, "Message panel")
        assertTrue(panel.getBoolean("clickable"))
        assertNotEquals(panel.getInt("nodeId"), node(before, "Send").getInt("clickNodeId"))
        val reply = call(args(before, "click").put("nodeId", panel.getInt("nodeId")).put("nexaFastFeedback", true))
        assertFalse(summary(reply), reply.getBoolean("actionPerformed"))
        assertEquals("phone_action_unavailable", reply.getString("code"))
        assertEquals(0, clicks.get())
    }

    @Test fun captionFindsItsOriginalClickableRowAndScrollContainer() {
        lateinit var scroll: android.widget.ScrollView
        val count = java.util.concurrent.atomic.AtomicInteger()
        instrumentation.runOnMainSync {
            val activity = requireNotNull(PhoneControlFixtureActivity.current)
            val list = android.widget.LinearLayout(activity).apply { orientation = android.widget.LinearLayout.VERTICAL }
            repeat(60) { i ->
                val row = android.widget.LinearLayout(activity).apply {
                    minimumHeight = 150
                    setOnClickListener { count.incrementAndGet() }
                    addView(android.widget.TextView(activity).apply {
                        text = "Synthetic row $i"
                        minimumHeight = 130
                        importantForAccessibility = android.view.View.IMPORTANT_FOR_ACCESSIBILITY_YES
                    })
                }
                list.addView(row)
            }
            scroll = android.widget.ScrollView(activity).apply { addView(list) }
            activity.setContentView(scroll)
        }
        instrumentation.waitForIdleSync()
        val state = call(JSONObject().put("action","observe"))
        val row = node(state,"Synthetic row 2")
        val id = row.getInt("nodeId")
        assertNotEquals(id,row.getInt("clickNodeId"))
        assertNotEquals(id,row.getInt("scrollNodeId"))
        val clicked = call(args(state,"click").put("nodeId",id))
        assertEquals(summary(clicked),"accessibility_click_ancestor",clicked.optString("inputMethod"))
        assertEquals(1,count.get())
        val moved = call(args(clicked,"scroll_forward").put("nodeId",node(clicked,"Synthetic row 2").getInt("nodeId")))
        assertTrue(summary(moved),moved.optBoolean("actionPerformed"))
        assertTrue(summary(moved),moved.optBoolean("screenChanged"))
        var offset = 0
        instrumentation.runOnMainSync { offset = scroll.scrollY }
        assertTrue(offset > 0)
        val screen = call(JSONObject().put("action","screenshot"))
        val image = screen.getJSONObject("image")
        val back = call(args(screen,"scroll_backward").put("x",image.getInt("width")/2)
            .put("y",image.getInt("height")/2))
        assertEquals(summary(back),"swipe",back.optString("inputMethod"))
        assertTrue(summary(back),back.optBoolean("screenChanged"))
        instrumentation.runOnMainSync { assertTrue(scroll.scrollY < offset) }
        assertEquals(1,count.get())
    }

    @Test fun aShortPaneCanScrollNativelyWithoutSpaceForASwipe() {
        lateinit var pane: android.widget.ScrollView
        instrumentation.runOnMainSync {
            val activity = requireNotNull(PhoneControlFixtureActivity.current)
            val form = android.widget.FrameLayout(activity)
            pane = android.widget.ScrollView(activity).apply {
                contentDescription = "Narrow reader"
                isVerticalScrollBarEnabled = false
                addView(android.widget.TextView(activity).apply { text = "Line\n".repeat(80) })
            }
            val height = (42 * activity.resources.displayMetrics.density).toInt()
            form.addView(pane, android.widget.FrameLayout.LayoutParams(-1, height, android.view.Gravity.CENTER))
            activity.setContentView(form)
        }
        instrumentation.waitForIdleSync()
        val screen = call(JSONObject().put("action", "screenshot"))
        val point = node(screen,"Narrow reader").getJSONArray("tapPoint")
        val moved = call(args(screen, "scroll_forward").put("x",point.getInt(0)).put("y",point.getInt(1))
            .put("nexaFastFeedback",true))
        assertEquals(summary(moved), "accessibility_scroll", moved.optString("inputMethod"))
        instrumentation.runOnMainSync { assertTrue(pane.scrollY > 0) }
    }

    @Test fun missingSemanticAcknowledgementNeverTriggersASecondGesture() {
        val deliveries = java.util.concurrent.atomic.AtomicInteger()
        instrumentation.runOnMainSync {
            val activity = requireNotNull(PhoneControlFixtureActivity.current)
            activity.setContentView(object : android.widget.Button(activity) {
                override fun performAccessibilityAction(action: Int, arguments: android.os.Bundle?): Boolean {
                    if (action != AccessibilityNodeInfo.ACTION_CLICK) return super.performAccessibilityAction(action, arguments)
                    deliveries.incrementAndGet()
                    return false
                }
            }.apply {
                text = "Unacknowledged"
                setOnClickListener { deliveries.incrementAndGet() }
            })
        }
        instrumentation.waitForIdleSync()
        val screen = call(JSONObject().put("action", "screenshot"))
        val point = node(screen, "Unacknowledged").getJSONArray("tapPoint")
        val receipt = call(args(screen,"tap").put("x", point.getInt(0)).put("y", point.getInt(1))
            .put("nexaFastFeedback", true))
        assertTrue(summary(receipt), receipt.optBoolean("actionOutcomeUnknown"))
        assertFalse(receipt.getBoolean("retryable"))
        assertEquals(1, deliveries.get())
    }

    @Test fun localNotificationDismissalOnlyRetiresTheScreenOwner() {
        val automation = instrumentation.getUiAutomation(android.app.UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
        android.os.ParcelFileDescriptor.AutoCloseInputStream(automation.executeShellCommand("pm grant com.nexa.mobile android.permission.POST_NOTIFICATIONS")).use { it.readBytes() }
        val context = instrumentation.targetContext
        val manager = context.getSystemService(NotificationManager::class.java)
        val intent = Intent(context, TaskService::class.java)
        fun status() = manager.activeNotifications.firstOrNull { it.id == TaskService.NOTIFICATION }?.notification
        fun waitFor(condition: () -> Boolean) {
            val deadline = SystemClock.elapsedRealtime() + 4_000
            while (!condition()) {
                assertTrue("The task notification did not reflect its owner", SystemClock.elapsedRealtime() < deadline)
                SystemClock.sleep(50)
            }
        }
        try {
            TaskService.localTaskActive = true
            context.startForegroundService(intent)
            waitFor { status() != null }
            assertNull(status()?.deleteIntent)
            instrumentation.runOnMainSync { assertTrue(TaskService.claimLocalControl("current")) }
            waitFor { status()?.deleteIntent != null }
            requireNotNull(status()?.deleteIntent).send()
            waitFor { status()?.deleteIntent == null }
            instrumentation.runOnMainSync {
                assertTrue(TaskService.localTaskActive)
                assertFalse(TaskService.stopRequested.get())
                assertFalse(TaskService.claimLocalControl("current"))
                assertTrue(TaskService.claimLocalControl("next"))
                TaskService.releaseLocalControl("current")
            }
            waitFor { status()?.deleteIntent != null }
        } finally { context.stopService(intent) }
    }

    @Test fun userStartedVoiceCallKeepsNativePcmAcrossHomeAndStopsFromItsNotification() {
        val automation = instrumentation.getUiAutomation(android.app.UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
        for (permission in listOf("RECORD_AUDIO", "POST_NOTIFICATIONS")) {
            android.os.ParcelFileDescriptor.AutoCloseInputStream(automation.executeShellCommand(
                "pm grant com.nexa.mobile android.permission.$permission")).use { it.readBytes() }
        }
        val context = instrumentation.targetContext
        val id = java.util.UUID.randomUUID().toString()
        lateinit var plugin: PhonePlugin
        instrumentation.runOnMainSync { plugin = PhonePlugin(requireNotNull(PhoneControlFixtureActivity.current)) }
        fun command(action: String, muted: Boolean = false): JSONObject {
            val result = CountDownLatch(1)
            var response = JSONObject()
            val args = JSONObject().put("id",id).put("action",action).put("nativePcm",true)
                .put("sampleRate",24000).put("muted",muted)
            val invoke = Invoke(1, "voiceCall", 1, 2, { code, data ->
                response = JSONObject(data).apply { if (code != 1L) put("nativeError", true) }
                result.countDown()
            }, args.toString(), ObjectMapper())
            instrumentation.runOnMainSync { plugin.voiceCall(invoke) }
            assertTrue(result.await(6, TimeUnit.SECONDS))
            assertFalse(response.toString(), response.optBoolean("nativeError"))
            assertEquals(id, response.getString("id"))
            return response
        }
        fun next(sequence: Long): Long {
            val deadline = SystemClock.elapsedRealtime() + 4000
            do {
                val packet = command("read")
                assertFalse(packet.getBoolean("stopped"))
                if (packet.optLong("sequence") > sequence && packet.getString("pcm").isNotEmpty()) return packet.getLong("sequence")
                SystemClock.sleep(40)
            } while (SystemClock.elapsedRealtime() < deadline)
            error("No fresh native PCM for the active call")
        }
        try {
            assertFalse(command("start").getBoolean("foregroundOnly"))
            val first = next(0)
            assertTrue(call(JSONObject().put("action","home")).optBoolean("actionAccepted"))
            instrumentation.runOnMainSync { MeetingCaptureService.visibility(false) }
            val away = next(first + 2)
            assertTrue(command("mute",true).getBoolean("muted"))
            assertEquals("", command("read").optString("pcm"))
            assertFalse(command("mute").getBoolean("muted"))
            val resumed = next(away)
            context.startActivity(Intent(context, PhoneControlFixtureActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_REORDER_TO_FRONT))
            instrumentation.runOnMainSync { MeetingCaptureService.visibility(true) }
            assertTrue(next(resumed) > resumed)
            val notice = context.getSystemService(NotificationManager::class.java).activeNotifications.single { it.id == 73 }
            notice.notification.actions.last().actionIntent.send()
            val deadline = SystemClock.elapsedRealtime() + 3000
            while (!command("status").getBoolean("stopped")) {
                assertTrue(SystemClock.elapsedRealtime() < deadline)
                SystemClock.sleep(40)
            }
            assertEquals("", command("read").optString("pcm"))
        } finally { command("stop") }
    }

    @Test fun fastModeOpensOnlyTheSelectedLauncherActivityAndVerifiesForeground() {
        val result = call(JSONObject().put("action","open_app").put("packageName","com.nexa.mobile")
            .put("nexaFastFeedback", true))
        assertEquals("phone_action_unavailable",result.optString("code"))
        assertFalse(result.getBoolean("actionPerformed"))
        instrumentation.runOnMainSync { assertTrue(PhoneControlFixtureActivity.current?.hasWindowFocus() == true) }
        val pkg = "com.android.settings"
        val listed = call(JSONObject().put("action", "list_apps").put("query", pkg).put("nexaLocalInventory", true))
        val apps = listed.getJSONArray("apps")
        val entry = (0 until apps.length()).map { apps.getJSONObject(it) }.single { it.getString("packageName") == pkg }
        val request = JSONObject().put("action", "open_app").put("packageName", pkg).put("nexaFastFeedback", true)
        request.put("nexaLauncherName", entry.getString("name").lowercase())
        assertFalse(call(request.put("nexaLauncherActivity", "Other")).getBoolean("actionPerformed"))
        request.put("nexaLauncherActivity", entry.getString("launcherActivity"))
        assertFalse(call(request.put("nexaLauncherName", "other")).getBoolean("actionPerformed"))
        val opened = call(request.put("nexaLauncherName", entry.getString("name").lowercase()))
        assertTrue(summary(opened), opened.optBoolean("verified"))
        assertEquals(pkg, opened.getString("packageName"))
        assertEquals("package_intent", opened.getString("inputMethod"))
        val reused = call(request)
        assertEquals(summary(reused), "already_foreground", reused.optString("inputMethod"))
        assertFalse(reused.getBoolean("actionPerformed"))
        assertTrue(reused.getBoolean("verified"))
        assertEquals(pkg, reused.getString("packageName"))
        assertNotEquals(opened.getString("observationId"), reused.getString("observationId"))
    }

    @Test fun translatedLauncherLabelIsSearchableWithoutExposingLaunchAuthorityToOtherClients() {
        val name = "设置"
        val search = JSONObject().put("action","list_apps").put("query", name)
        val publicList = call(search)
        val apps = publicList.getJSONArray("apps")
        assertTrue(publicList.toString(), (0 until apps.length()).any {
            apps.getJSONObject(it).getString("packageName") == "com.android.settings"
        })
        assertFalse(publicList.toString().contains("launcherActivity"))
        val matches = call(search.put("nexaLocalInventory", true).put("nexaLauncherName",name)).getJSONArray("apps")
        val entry = (0 until matches.length()).map { matches.getJSONObject(it) }.single { it.has("launcherActivity") }
        assertEquals("com.android.settings", entry.getString("packageName"))
        val result = call(JSONObject().put("action","open_app").put("packageName",entry.getString("packageName"))
            .put("nexaLauncherActivity",entry.getString("launcherActivity")).put("nexaLauncherName",name).put("nexaFastFeedback",true))
        assertTrue(summary(result),result.optBoolean("verified"))
        assertEquals("com.android.settings",result.optString("packageName"))
    }

    @Test fun interruptCancelsPendingCaptureAndReleasesTheNextRequest() {
        val stopped = call(JSONObject().put("action", "screenshot"), interrupt = true)
        assertEquals(summary(stopped), "phone_control_cancelled", stopped.optString("code"))
        assertFalse(stopped.has("image"))
        val fresh = call(JSONObject().put("action", "screenshot"))
        assertTrue(summary(fresh), fresh.has("image"))
    }

    @Test fun identicalLookingReplacementCannotReceiveOldGesture() {
        val screen = call(JSONObject().put("action", "screenshot"))
        val target = node(screen, "Apply message").getJSONArray("bounds")
        val image = screen.getJSONObject("image")
        instrumentation.runOnMainSync {
            val activity = requireNotNull(PhoneControlFixtureActivity.current)
            val result = activity.findViewById<android.widget.TextView>(1003)
            val layout = result.parent as android.widget.LinearLayout
            val index = layout.indexOfChild(result) - 1
            val old = layout.getChildAt(index) as android.widget.Button
            layout.removeViewAt(index)
            layout.addView(android.widget.Button(activity).apply {
                text = old.text
                contentDescription = old.contentDescription
                setOnClickListener { result.text = "Unexpected replacement click" }
            }, index)
        }
        instrumentation.waitForIdleSync()
        instrumentation.getUiAutomation(android.app.UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
            .waitForIdle(350, 5_000)
        val response = call(args(screen, "tap")
            .put("x", (target.getDouble(0) + target.getDouble(2)) / 2 * image.getInt("width") / image.getInt("displayWidth"))
            .put("y", (target.getDouble(1) + target.getDouble(3)) / 2 * image.getInt("height") / image.getInt("displayHeight")))
        assertEquals(summary(response), "stale_observation", response.optString("code"))
        assertFalse(response.optBoolean("actionPerformed"))
        assertEquals(screen.getString("frameId"), response.getString("frameId"))
        assertEquals("Applied 0", node(response, "Applied 0").getString("text"))
    }

    @Test fun webEditorReadbackAcceptsOneVisibleLeafAndRejectsAnAmbiguousSuffix() {
        val activity = requireNotNull(PhoneControlFixtureActivity.current)
        lateinit var editable: android.widget.LinearLayout
        instrumentation.runOnMainSync {
            val root = object : android.widget.LinearLayout(activity) {
                override fun getAccessibilityClassName(): CharSequence = "android.webkit.WebView"
            }.apply {
                importantForAccessibility = android.view.View.IMPORTANT_FOR_ACCESSIBILITY_YES
                setPadding(20,100,20,20)
            }
            val leaf = android.widget.TextView(activity).apply { text="N" }
            editable = object : android.widget.LinearLayout(activity) {
                override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
                    super.onInitializeAccessibilityNodeInfo(info)
                    info.className="android.widget.EditText"
                    info.isEditable=true
                    info.text="N"
                    info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_TEXT)
                }
                override fun performAccessibilityAction(action: Int, arguments: android.os.Bundle?): Boolean {
                    if (action!=AccessibilityNodeInfo.ACTION_SET_TEXT) return super.performAccessibilityAction(action,arguments)
                    leaf.text=arguments?.getCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE)
                    return true
                }
            }.apply {
                importantForAccessibility = android.view.View.IMPORTANT_FOR_ACCESSIBILITY_YES
                isFocusableInTouchMode=true
                orientation=android.widget.LinearLayout.VERTICAL
                addView(leaf)
            }
            root.addView(editable, -1, 300)
            activity.setContentView(root)
            editable.requestFocus()
        }
        instrumentation.waitForIdleSync()
        fun write(expected: String): JSONObject {
            val frame=call(JSONObject().put("action","observe"))
            val nodes=frame.getJSONArray("nodes")
            val editor=(0 until nodes.length()).map { nodes.getJSONObject(it) }.single { it.optBoolean("editable") }
            return call(args(frame,"set_text").put("text",expected).put("nodeId",editor.getInt("nodeId")))
        }
        val first=write("NexaTapCheck")
        assertTrue(summary(first),first.optBoolean("textMatched"))
        instrumentation.runOnMainSync { editable.addView(android.widget.TextView(activity).apply { text="suffix" }) }
        instrumentation.waitForIdleSync()
        val ambiguous=write("NexaOther")
        assertEquals(summary(ambiguous),"text_not_verified",ambiguous.optString("code"))
        assertFalse(ambiguous.getBoolean("retryable"))
    }

    @Test fun fastInputCannotReportAnEarlyValueAfterTheFormRejectsIt() {
        val initial = call(JSONObject().put("action", "observe"))
        instrumentation.runOnMainSync {
            val field = requireNotNull(PhoneControlFixtureActivity.current).findViewById<android.widget.EditText>(1001)
            field.addTextChangedListener(object : android.text.TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
                override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
                override fun afterTextChanged(text: android.text.Editable?) {
                    if (text?.toString() == "candidate") field.postDelayed({ field.setText("reverted") }, 110)
                }
            })
        }
        val result = call(args(initial, "set_text").put("nodeId", node(initial, "Semantic message").getInt("nodeId"))
            .put("text", "candidate").put("nexaFastFeedback", true))
        assertEquals(summary(result), "text_not_verified", result.optString("code"))
        assertFalse(result.getBoolean("verified"))
        assertFalse(result.getBoolean("retryable"))
        assertEquals("reverted", node(result, "Semantic message").getString("text"))
    }

    @Test fun semanticUnicodeInputReturnsVerifiedTextAndReusableNextObservation() {
        val initial = call(JSONObject().put("action", "observe"))
        val text = "你好 Nexa 🐼\n第二行 — café"
        val result = call(args(initial, "set_text").put("nodeId", node(initial, "Semantic message").getInt("nodeId")).put("text", text).put("nexaFastFeedback", true))
        assertTrue(result.toString(), result.optBoolean("textMatched"))
        assertNotEquals(initial.getString("observationId"), result.optString("observationId"))
        assertEquals(text, node(result, "Semantic message").getString("text"))
        val clicked = call(args(result, "click").put("nodeId", node(result, "Apply message").getInt("nodeId")))
        assertTrue(clicked.toString(), clicked.optBoolean("actionAccepted"))
        assertEquals("Applied 1", node(clicked, "Applied 1").getString("text"))
        if (android.os.Build.VERSION.SDK_INT >= 29) {
            fun glow() = android.view.inspector.WindowInspector.getGlobalWindowViews().singleOrNull {
                (it.layoutParams as? android.view.WindowManager.LayoutParams)?.title == "Nexa phone control status" && it.isShown
            }
            lateinit var shown: android.view.View
            instrumentation.runOnMainSync { shown = requireNotNull(glow()) }
            call(JSONObject().put("action", "observe"))
            instrumentation.runOnMainSync {
                assertSame("Input and verification share the same visible status surface", shown, glow())
            }
        }
    }

    @Test fun nativeEditorFallbackReplacesUnicodeTextAcrossSuccessiveActions() {
        val initial = call(JSONObject().put("action", "observe"))
        var state = call(args(initial, "click").put("nodeId", node(initial, "Native message").getInt("nodeId")))
        assertTrue(state.toString(), state.optBoolean("nativeTextInput"))
        for (text in listOf("原生输入 🐼 café", "替换内容\n第二行")) {
            state = call(args(state, "set_text").put("nodeId", node(state, "Native message").getInt("nodeId")).put("text", text))
            assertTrue(state.toString(), state.optBoolean("textMatched"))
            assertEquals("native_input_connection", state.optString("inputMethod"))
            assertEquals(text, node(state, "Native message").getString("text"))
        }
    }

    @Test fun focusChangeCannotRedirectNodeLessTextInput() {
        val initial = call(JSONObject().put("action", "observe"))
        val focused = call(args(initial,"click").put("nodeId",node(initial,"Semantic message").getInt("nodeId")))
        instrumentation.runOnMainSync { PhoneControlFixtureActivity.current!!.findViewById<android.widget.EditText>(1002).requestFocus() }
        val result = call(args(focused,"set_text").put("text","Must not reach another field"))
        assertEquals(summary(result),"stale_observation",result.optString("code"))
        assertFalse(result.optBoolean("actionPerformed"))
        instrumentation.runOnMainSync {
            assertEquals("",PhoneControlFixtureActivity.current!!.findViewById<android.widget.EditText>(1001).text.toString())
            assertEquals("",PhoneControlFixtureActivity.current!!.findViewById<android.widget.EditText>(1002).text.toString())
        }
    }

    @Test fun changedPixelsReturnFreshEvidenceWithoutPerformingTheOldTap() {
        val screen = call(JSONObject().put("action", "screenshot"))
        assertTrue(summary(screen), screen.has("image"))
        val target = node(screen, "Apply message").getJSONArray("bounds")
        val image = screen.getJSONObject("image")
        val known = screen.getString("frameId")
        val unchanged = call(JSONObject().put("action", "screenshot").put("knownFrameId", known))
        assertTrue(summary(unchanged), unchanged.optBoolean("unchanged"))
        assertFalse(unchanged.has("image"))
        assertEquals(known, unchanged.getString("frameId"))
        assertTrue(unchanged.getString("observationId").isNotBlank())
        instrumentation.runOnMainSync {
            val label = requireNotNull(PhoneControlFixtureActivity.current).findViewById<android.widget.TextView>(1003)
            val parent = label.parent as android.widget.LinearLayout
            (parent.getChildAt(parent.indexOfChild(label)-1) as android.widget.Button).text = "Changed before tap"
        }
        val result = call(args(unchanged, "tap")
            .put("x", (target.getDouble(0) + target.getDouble(2)) / 2 * image.getInt("width") / image.getInt("displayWidth"))
            .put("y", (target.getDouble(1) + target.getDouble(3)) / 2 * image.getInt("height") / image.getInt("displayHeight")))
        assertEquals("stale_observation", result.optString("code"))
        assertFalse(result.optBoolean("actionPerformed"))
        assertNotEquals(screen.getString("observationId"), result.getString("observationId"))
        assertTrue(node(result, "Changed before tap").getString("text").equals("Changed before tap", ignoreCase = true))
        val changed = call(JSONObject().put("action", "screenshot").put("knownFrameId", known))
        assertNotEquals(known, changed.getString("frameId"))
        assertTrue(changed.getJSONObject("image").getString("base64").isNotEmpty())
    }
}
