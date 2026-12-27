package com.nexa.mobile

import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import app.tauri.plugin.JSObject
import org.json.JSONArray
import org.json.JSONObject

private const val PAGE_SIZE = 80

private fun PackageManager.launchers(pkg: String? = null) =
    queryIntentActivities(Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER).setPackage(pkg), 0)
        .filter { it.activityInfo.exported && it.activityInfo.enabled && it.activityInfo.applicationInfo.enabled }

/** Resolve labels off the main thread. Check ambiguity against the entire
 * launcher inventory before filtering or paging a search result. */
internal fun PackageManager.phoneApps(query: String, offset: Int, local: Boolean): JSObject {
    require(offset >= 0)
    val entries = launchers().map {
        Triple(it.activityInfo.packageName, it.loadLabel(this).toString().trim(), it.activityInfo.name)
    }
    val names = entries.groupingBy { it.second.lowercase() }.eachCount()
    val packages = entries.groupingBy { it.first }.eachCount()
    val matches = entries.filter { (pkg, name) ->
        pkg.contains(query, ignoreCase = true) || name.contains(query, ignoreCase = true)
    }.distinctBy { it.first }.sortedWith(compareBy({ it.second }, { it.first }))
    val page = matches.drop(offset).take(PAGE_SIZE)
    return JSObject().apply {
        put("apps", JSONArray(page.map { (pkg, name, activity) ->
            JSONObject().put("packageName", pkg).put("name", name).apply {
                if (local && name.isNotBlank() && names[name.lowercase()] == 1 && packages[pkg] == 1) {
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
internal fun PackageManager.checkedLauncherIntent(pkg: String, activity: String): Intent {
    val entry = launchers(pkg).singleOrNull()?.activityInfo
    require(entry != null && entry.name == activity && entry.packageName == pkg) {
        "The launcher entry changed. Check list_apps again."
    }
    return Intent.makeMainActivity(ComponentName(pkg, entry.name))
}
