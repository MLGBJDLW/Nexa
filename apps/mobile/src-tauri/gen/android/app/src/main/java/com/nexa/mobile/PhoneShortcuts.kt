package com.nexa.mobile

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.Context
import android.content.Intent
import android.os.Build
import android.service.quicksettings.TileService
import android.widget.RemoteViews

private const val PREFIX = "com.nexa.mobile.shortcut."
private fun token(context: Context): String = synchronized(WorkspaceWidget::class.java) {
    val preferences = context.getSharedPreferences("shortcuts", Context.MODE_PRIVATE)
    preferences.getString("launchToken", null) ?: java.util.UUID.randomUUID().toString().also {
        preferences.edit().putString("launchToken", it).apply()
    }
}

internal fun shortcut(context: Context, action: String) = Intent(context, MainActivity::class.java)
    .setAction(PREFIX + action).putExtra("launchToken", token(context))
    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)

internal fun consumeShortcut(context: Context, intent: Intent?): String? {
    val action = intent?.action?.takeIf { it.startsWith(PREFIX) } ?: return null
    intent.action = null
    if (intent.getStringExtra("launchToken") != token(context)) return null
    return action.removePrefix(PREFIX).takeIf { it in setOf("notes", "voice", "pair", "schedule", "fast") }
}

class FieldNotesTile : TileService() {
    override fun onClick() {
        super.onClick()
        val intent = shortcut(this, "notes")
        if (Build.VERSION.SDK_INT >= 34) startActivityAndCollapse(PendingIntent.getActivity(this, 81, intent, PendingIntent.FLAG_IMMUTABLE))
        else @Suppress("DEPRECATION") startActivityAndCollapse(intent)
    }
}

class WorkspaceWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        for (id in ids) {
            val views = RemoteViews(context.packageName, R.layout.workspace_widget)
            for ((view, action) in listOf(R.id.notes to "notes", R.id.voice to "voice", R.id.pair to "pair", R.id.schedule to "schedule")) {
                views.setOnClickPendingIntent(view, PendingIntent.getActivity(context, view, shortcut(context, action), PendingIntent.FLAG_IMMUTABLE))
            }
            manager.updateAppWidget(id, views)
        }
    }
}
