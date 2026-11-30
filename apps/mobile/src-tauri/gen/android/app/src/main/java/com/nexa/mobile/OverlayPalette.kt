package com.nexa.mobile

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.view.View
import android.view.ViewGroup
import android.widget.EditText
import android.widget.ImageButton
import android.widget.TextView
import org.json.JSONObject

internal class OverlayPalette(private val context: Context) {
    private val prefs get() = context.getSharedPreferences("phone-overlay-colors", Context.MODE_PRIVATE)
    private fun color(key: String, fallback: Int) = prefs.getInt(key, context.getColor(fallback))
    val surface get() = color("surface", R.color.nexa_background)
    val text get() = color("text", R.color.nexa_overlay_text)
    val border get() = color("border", R.color.nexa_overlay_border)
    val accent get() = color("accent", R.color.nexa_overlay_text)
    fun update(values: JSONObject) {
        val editor = prefs.edit()
        listOf("surface", "text", "border", "accent").forEach { key ->
            val raw = values.optString(key)
            if (raw.matches(Regex("#[0-9a-fA-F]{6}"))) editor.putInt(key, Color.parseColor(raw)) else editor.remove(key)
        }
        editor.apply()
    }
    fun applySystemBars(activity: android.app.Activity) {
        val light = androidx.core.graphics.ColorUtils.calculateContrast(Color.BLACK, surface) >= androidx.core.graphics.ColorUtils.calculateContrast(Color.WHITE, surface)
        androidx.core.view.WindowCompat.getInsetsController(activity.window, activity.window.decorView).apply {
            isAppearanceLightStatusBars = light
            isAppearanceLightNavigationBars = light
        }
        activity.window.setBackgroundDrawable(android.graphics.drawable.ColorDrawable(surface))
    }
    fun apply(view: View?) {
        when (view) {
            is ImageButton -> view.imageTintList = ColorStateList.valueOf(accent)
            is EditText -> { view.setTextColor(text); view.setHintTextColor(androidx.core.graphics.ColorUtils.setAlphaComponent(text, 128)) }
            is TextView -> view.setTextColor(text)
            is ViewGroup -> for (index in 0 until view.childCount) apply(view.getChildAt(index))
        }
    }
    fun surface(view: View?, stroke: Int) {
        (view?.background as? GradientDrawable)?.apply { setColor(surface); setStroke(stroke, border) }
    }
}
