package com.nexa.mobile

import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import app.tauri.plugin.JSObject
import org.json.JSONArray
import org.json.JSONObject
import java.text.Normalizer
import java.util.Locale

private const val PAGE_SIZE = 40
private val spaces = Regex("[\\s\\p{Z}]+")
internal fun launcherKey(raw: String) =
    Normalizer.normalize(raw, Normalizer.Form.NFKC).trim().replace(spaces, " ").lowercase(Locale.ROOT)

internal data class LauncherEntry(
    val pkg: String, val name: String, val activity: String, val otherName: String? = null
) {
    val keys = listOfNotNull(pkg, name, otherName).map(::launcherKey).filter(String::isNotBlank).toSet()
}

// Use only the installed package's own resources. Never load its code or
// guess a package ID from a translated name. Exact matches are checked
// against the complete current-user inventory before ranking or paging.
@Suppress("DEPRECATION")
private fun Context.launchers(query: String): List<LauncherEntry> {
    val locale = when {
        query.any { it in '\u3400'..'\u9fff' } -> Locale.SIMPLIFIED_CHINESE
        query.any { it in 'a'..'z' || it in 'A'..'Z' } -> Locale.ENGLISH
        else -> null
    }?.takeUnless { it.language == resources.configuration.locales[0].language }
    val pm = packageManager
    val intent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
    return pm.queryIntentActivities(intent, 0).asSequence()
        .filter { it.activityInfo.exported && it.activityInfo.enabled && it.activityInfo.applicationInfo.enabled }
        .distinctBy { it.activityInfo.packageName to it.activityInfo.name }
        .map { item ->
            val info = item.activityInfo
            val pkg = info.packageName
            val label = runCatching { item.loadLabel(pm).toString().trim() }.getOrDefault("")
            val resId = info.labelRes.takeIf { it != 0 } ?: info.applicationInfo.labelRes
            val alternative = if (locale == null || resId == 0 || info.nonLocalizedLabel != null) null else runCatching {
                val config = Configuration().apply { setLocale(locale) }
                createPackageContext(pkg, Context.CONTEXT_RESTRICTED).createConfigurationContext(config)
                    .resources.getText(resId).toString().trim()
            }.getOrNull()
            LauncherEntry(pkg, label, info.name, alternative)
        }.toList()
}

internal fun List<LauncherEntry>.exactLauncher(request: String): LauncherEntry? {
    val key = launcherKey(request)
    val selected = singleOrNull { key in it.keys } ?: return null
    val pkg = launcherKey(selected.pkg)
    // Never let another app's label shadow the selected package name.
    if (selected.name.isBlank() || any {
            it.pkg != selected.pkg && (pkg in it.keys || launcherKey(it.pkg) in selected.keys)
        }) return null
    return selected
}

internal fun List<LauncherEntry>.searchLaunchers(query: String): List<LauncherEntry> {
    val key = launcherKey(query)
    return filter { item -> item.keys.any { it.contains(key) } }
        .sortedWith(compareBy<LauncherEntry>({ key !in it.keys }, { it.name }, { it.pkg }, { it.activity }))
}

internal fun Context.phoneApps(query: String, offset: Int, local: Boolean, requested: String?): JSObject {
    require(offset >= 0)
    val entries = launchers(requested ?: query)
    val exact = if (local) entries.exactLauncher(requested ?: query) else null
    val matches = entries.searchLaunchers(query)
    val page = matches.drop(offset).take(PAGE_SIZE)
    return JSObject().apply {
        put("apps", JSONArray(page.map { item ->
            JSONObject().put("packageName", item.pkg).put("name", item.name).apply {
                if (item === exact) {
                    put("launcherActivity", item.activity)
                    put("nexaMatchedName", launcherKey(requested ?: query))
                }
            }
        }))
        val next = offset + page.size
        put("offset", offset)
        put("totalMatches", matches.size)
        put("hasMore", next < matches.size)
        if (next < matches.size) put("nextOffset", next)
    }
}

internal data class CheckedLaunch(val intent: Intent, val singleEntry: Boolean)

/** A package can own several launcher entries. Its old foreground window
 * cannot establish that the requested entry was actually activated. */
internal class LauncherWitness(
    private val pkg: String, private val activity: String, private val previousWindow: Int?,
    private val startedAt: Long,
) {
    private var observedWindow: Int? = null

    fun windowChanged(owner: String?, className: String?, window: Int, eventTime: Long) {
        if (eventTime < startedAt || owner != pkg || className != activity ||
            window < 0 || window == previousWindow) return
        observedWindow = window
    }

    fun confirms(owner: String?, window: Int): Boolean =
        owner == pkg && observedWindow == window && window != previousWindow
}

internal fun Context.checkedLauncherIntent(pkg: String, activity: String, requested: String): CheckedLaunch {
    val entries = launchers(requested)
    val current = entries.exactLauncher(requested)
    require(current != null && current.pkg == pkg && current.activity == activity) {
        "The launcher entry changed. Check list_apps again."
    }
    return CheckedLaunch(Intent.makeMainActivity(ComponentName(pkg, activity)), entries.count { it.pkg == pkg } == 1)
}
