package com.nexa.mobile

import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import app.tauri.plugin.JSObject
import org.json.JSONArray
import org.json.JSONObject

private const val PAGE_SIZE = 80

private fun PackageManager.launchers() =
    queryIntentActivities(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER), 0)
        .filter { it.activityInfo.exported && it.activityInfo.enabled && it.activityInfo.applicationInfo.enabled }
        .map { Triple(it.activityInfo.packageName, it.loadLabel(this).toString().trim(), it.activityInfo.name) }

// Both names and package IDs can match the caller's words. Count their
// shared namespace once per launcher, before any query, deduplication or page.
internal fun uniquePhoneLaunchers(entries: List<Triple<String, String, String>>): Set<String> {
    val counts = entries.asSequence().flatMap { (pkg, label) ->
        setOf(pkg.lowercase(), label.lowercase())
    }.groupingBy { it }.eachCount()
    return entries.mapNotNullTo(mutableSetOf()) { (pkg, label) ->
        pkg.takeIf { label.isNotBlank() && counts[label.lowercase()] == 1 && counts[pkg.lowercase()] == 1 }
    }
}

/** Resolve labels off the main thread. Check ambiguity against the entire
 * launcher inventory before filtering or paging a search result. */
internal fun PackageManager.phoneApps(query: String, offset: Int, local: Boolean): JSObject {
    require(offset >= 0)
    val entries = launchers()
    val unique = if (local) uniquePhoneLaunchers(entries) else emptySet()
    val matches = entries.filter { (pkg, name) ->
        pkg.contains(query, ignoreCase = true) || name.contains(query, ignoreCase = true)
    }.distinctBy { it.first }.sortedWith(compareBy({ it.second }, { it.first }))
    val page = matches.drop(offset).take(PAGE_SIZE)
    return JSObject().apply {
        put("apps", JSONArray(page.map { (pkg, name, activity) ->
            JSONObject().put("packageName", pkg).put("name", name).apply {
                if (pkg in unique) {
                    put("launcherActivity", activity)
                }
            }
        }))
        val next = offset + page.size
        put("hasMore", next < matches.size)
        if (next < matches.size && local) put("nextOffset", next)
    }
}

/** Launch only the exported entry the local host selected from the user's
 * request. A package update or a changed launcher invalidates that choice. */
internal fun PackageManager.checkedLauncherIntent(pkg: String, activity: String, requested: String): Intent {
    val entries = launchers()
    require(pkg in uniquePhoneLaunchers(entries) && entries.any { (id, label, currentActivity) ->
        id == pkg && currentActivity == activity &&
            (requested == label.lowercase() || requested == id.lowercase())
    }) {
        "The launcher entry changed. Check list_apps again."
    }
    return Intent.makeMainActivity(ComponentName(pkg, activity))
}
