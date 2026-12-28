package com.nexa.mobile

import android.app.Activity
import android.content.Intent
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.os.Build
import android.os.SystemClock
import android.util.Base64
import android.util.DisplayMetrics
import android.view.View
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import app.tauri.plugin.Invoke
import com.fasterxml.jackson.databind.ObjectMapper
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** Explicit opt-in only. The operator selects the entire display in Android's
 * system picker. No accessibility, auto-grant, network or file output. */
@RunWith(AndroidJUnit4::class)
class LiveScreenInstrumentedTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val token = UUID.randomUUID().toString()

    private class Pattern(activity: Activity) : View(activity) {
        val block = Paint().apply { color = Color.rgb(228, 42, 36) }
        override fun onDraw(canvas: Canvas) {
            canvas.drawColor(Color.rgb(18, 52, 175))
            canvas.drawRect(width * .25f, height * .25f, width * .75f, height * .75f, block)
        }
    }

    private fun command(owner: Activity, action: String, reject: Boolean = false): JSONObject {
        val done = CountDownLatch(1)
        var rejected = false
        var value = ""
        val args = JSONObject().put("token", token).put("action", action)
        val invoke = Invoke(1, "liveScreen", 1, 2, { callback, data ->
            rejected = callback == 2L
            value = data
            done.countDown()
        }, args.toString(), ObjectMapper())
        instrumentation.runOnMainSync { LiveScreenSession.command(owner, true, invoke) }
        val wait = if (action == "open") 75L else 8L
        assertTrue("Timed out waiting for $action", done.await(wait, TimeUnit.SECONDS))
        assertEquals("Unexpected screen sharing result for $action", reject, rejected)
        return if (rejected) JSONObject() else JSONObject(value)
    }

    @Suppress("DEPRECATION")
    private fun displaySize(activity: Activity): Pair<Int, Int> {
        val wm = activity.windowManager
        if (Build.VERSION.SDK_INT >= 30) {
            val bounds = wm.maximumWindowMetrics.bounds
            return bounds.width() to bounds.height()
        }
        val metrics = DisplayMetrics()
        wm.defaultDisplay.getRealMetrics(metrics)
        return metrics.widthPixels to metrics.heightPixels
    }

    private fun checkPattern(owner: Activity, size: Pair<Int, Int>, green: Boolean) {
        val end = SystemClock.elapsedRealtime() + 8_000
        do {
            val jpeg = command(owner, "read").getString("jpeg")
            if (jpeg.isNotEmpty()) {
                val bytes = Base64.decode(jpeg, Base64.NO_WRAP)
                assertTrue(bytes.size <= 190 * 1024)
                val image = checkNotNull(BitmapFactory.decodeByteArray(bytes, 0, bytes.size))
                try {
                    assertTrue(image.width in 1..960 && image.height in 1..960)
                    val center = image.getPixel(image.width / 2, image.height / 2)
                    val outer = image.getPixel(image.width / 8, image.height / 2)
                    val block = if (green) Color.green(center) > 155 && Color.red(center) < 100
                        else Color.red(center) > 155 && Color.green(center) < 100
                    if (block && Color.blue(outer) > 105 && Color.red(outer) < 90) {
                        assertEquals("Expected an entire-display projection", size, displaySize(owner))
                        assertEquals(liveScreenSize(size.first,size.second), image.width to image.height)
                        return
                    }
                } finally { image.recycle() }
            }
            SystemClock.sleep(260)
        } while (SystemClock.elapsedRealtime() < end)
        fail(if (green) "Updated synthetic pattern was not received" else "Initial synthetic pattern was not received")
    }

    @Test fun explicitProjectionReadsTwoSyntheticFramesAndStops() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("nexaProjectionFixture") == "1")
        val context = instrumentation.targetContext
        val owner = instrumentation.startActivitySync(
            Intent(context, PhoneControlFixtureActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        )
        lateinit var pattern: Pattern
        try {
            instrumentation.runOnMainSync {
                pattern = Pattern(owner)
                owner.setContentView(pattern)
            }
            val deadline = SystemClock.elapsedRealtime() + 8_000
            var focused = false
            do {
                SystemClock.sleep(50)
                instrumentation.runOnMainSync { focused = owner.hasWindowFocus() && pattern.isShown && pattern.width > 0 }
            } while (!focused && SystemClock.elapsedRealtime() < deadline)
            assertTrue("The local fixture must own the foreground", focused)
            val size = displaySize(owner)
            assertTrue(command(owner, "open").getBoolean("ready"))
            checkPattern(owner, size, false)
            instrumentation.runOnMainSync {
                pattern.block.color = Color.rgb(34, 208, 51)
                pattern.invalidate()
            }
            checkPattern(owner, size, true)
            command(owner, "stop")
            command(owner, "read", reject = true)
        } finally {
            instrumentation.runOnMainSync { LiveScreenSession.destroyOwner(owner); owner.finish() }
        }
    }
}
