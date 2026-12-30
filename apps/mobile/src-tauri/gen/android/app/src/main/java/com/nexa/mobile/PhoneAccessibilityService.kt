package com.nexa.mobile

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.GestureDescription
import android.app.KeyguardManager
import android.content.Intent
import android.graphics.Path
import android.graphics.Rect
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.WindowManager
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityWindowInfo
import app.tauri.plugin.JSObject
import app.tauri.plugin.Invoke
import org.json.JSONArray
import org.json.JSONObject
import java.util.UUID
import java.util.concurrent.Executors

private class PhoneUiUnavailable : IllegalStateException("Android does not expose this screen's accessible UI. Wait for a transition to finish, then observe again. System permission and other protected screens may require the user to operate them manually; accessibility does not need to be re-enabled.")
private class PhoneStale(message: String) : IllegalStateException(message)
private class SystemPromptInFront(message: String) : IllegalStateException(message)

class PhoneAccessibilityService : AccessibilityService() {
    companion object { @Volatile var instance: PhoneAccessibilityService? = null }
    private data class Target(
        val node: AccessibilityNodeInfo, val signature: String, val focused: Boolean,
        val visible: TouchBox?, val clickOwner: Int?, val scrollOwner: Int?,
        val forwardOwner: Int? = null, val backwardOwner: Int? = null
    )
    private val nodes = mutableMapOf<Int, Target>()
    private var observation = ""
    // Owned only until the current native operation returns. A subsequent
    // step can use only IDs from fresh, individually matched native nodes.
    private data class StepTarget(
        val node: AccessibilityNodeInfo, val label: String?, val bounds: Rect,
        val signature: String, val focused: Boolean,
    )
    private data class StepWitness(
        val targets: List<StepTarget>, val index: Int, val operation: String,
        val windowId: Int, val app: String, val rotation: Int,
        var scrolled: Boolean = false,
    )
    private var stepWitness: StepWitness? = null
    // A single local action may cross a layout rebuild. Keep the actual
    // Android receiver until readback, never a reusable list index or click.
    private data class ActionWitness(
        val receiver: AccessibilityNodeInfo, val requested: Int, val scroll: Boolean,
        val focused: Boolean, val selected: Boolean, val checked: Boolean,
        val navigationTitle: String?,
        var matchedEvent: Boolean = false,
        var forwardMoved: Boolean = false,
    )
    private var actionWitness: ActionWitness? = null
    private var launchWitness: LauncherWitness? = null
    private var observedPackage = ""
    private var observedAt = 0L
    private var observedWindow = -1
    private var revision = 0L
    private var screenshotEvidence: PhoneScreenEvidence? = null
    private var pixelGrid: PhonePixelGrid? = null
    private val observedBounds = Rect()
    private var observedRotation = 0
    private var observedViewport: TouchBox? = null
    private var observedMasks = emptyList<TouchBox>()
    private var scrollRevision = 0L
    private var incompleteTree = false
    private data class Readback(val controls: List<String>, val pixels: String?, val scroll: Long)
    private fun readback() = Readback(nodes.values.map { it.signature + "|" + it.focused },
        screenshotEvidence?.fingerprint,scrollRevision)
    private var sensitive = false
    private var observedEditor: android.view.inputmethod.EditorInfo? = null
    private var observedEditorSignature: String? = null
    private var lastActionAt = 0L
    private var lastUiEventAt = 0L
    private var lastWindowEventAt = 0L
    private var lastTargetUpdateAt = 0L
    private var fastFeedback = false
    private var approvalResolvedAt = 0L
    private data class ApprovalWait(val id: String, val observation: String, val revision: Long, val started: Long, val resolved: Boolean = false)
    private var approvalWait: ApprovalWait? = null
    private val main = Handler(Looper.getMainLooper())
    private val capture by lazy { PhoneScreenCapture(this) }
    private val overlay by lazy { PhoneAssistantOverlay(this) }
    private val guide by lazy { PhoneGuide(this) }
    private val nativeWorker = Executors.newSingleThreadExecutor()
    private var activeRequest: Invoke? = null
    private var activeRequestId: String? = null
    private var activeRemoteHost: String? = null
    private var overlayCapturing = false
    @Volatile private var cancellationEpoch = 0L
    override fun onServiceConnected() {
        instance = this
        if (android.os.Build.VERSION.SDK_INT >= 33) serviceInfo = serviceInfo.apply { flags = flags or android.accessibilityservice.AccessibilityServiceInfo.FLAG_INPUT_METHOD_EDITOR }
        if (getSharedPreferences("phone-assistant", MODE_PRIVATE).getBoolean("overlay", false)) overlay.show()
    }
    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        if (event != null) lastUiEventAt = android.os.SystemClock.elapsedRealtime()
        if (event != null) {
            if (event.eventType == AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED) {
                launchWitness?.windowChanged(event.packageName?.toString(), event.className?.toString(),
                    event.windowId, event.eventTime)
            }
            val windowChanged = event.eventType == AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED || event.eventType == AccessibilityEvent.TYPE_WINDOWS_CHANGED
            if (windowChanged || event.eventType == AccessibilityEvent.TYPE_VIEW_FOCUSED) lastWindowEventAt = lastUiEventAt
            val contentChanged = event.eventType in listOf(AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED,
                AccessibilityEvent.TYPE_VIEW_SCROLLED, AccessibilityEvent.TYPE_VIEW_TEXT_CHANGED,
                AccessibilityEvent.TYPE_VIEW_TEXT_SELECTION_CHANGED, AccessibilityEvent.TYPE_VIEW_SELECTED,
                AccessibilityEvent.TYPE_VIEW_CLICKED, AccessibilityEvent.TYPE_VIEW_LONG_CLICKED)
            // Our overlay and the explicit approval shade are separate from
            // target content. Foreground identity is checked again on return.
            val targetChanged = contentChanged && event.packageName?.toString() == observedPackage && event.windowId == observedWindow
            actionWitness?.takeIf { witness ->
                targetChanged && event.eventType == (if (witness.scroll) AccessibilityEvent.TYPE_VIEW_SCROLLED
                    else AccessibilityEvent.TYPE_VIEW_CLICKED)
            }?.let { witness ->
                val source=event.source
                @Suppress("DEPRECATION")
                try {
                    if (source != null && source == witness.receiver) {
                        witness.matchedEvent = true
                        if (witness.scroll && event.scrollDeltaY > 0) witness.forwardMoved = true
                    }
                } finally {source?.recycle()}
            }
            if (targetChanged && event.eventType == AccessibilityEvent.TYPE_VIEW_SCROLLED) {
                scrollRevision++
                stepWitness?.takeIf { it.operation.startsWith("scroll_") }?.let { step ->
                    val source = event.source
                    @Suppress("DEPRECATION")
                    try {
                        if (source != null && source == step.targets.single().node) step.scrolled = true
                    } finally { source?.recycle() }
                }
            }
            if (targetChanged && event.eventType in listOf(AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED,
                AccessibilityEvent.TYPE_VIEW_SCROLLED, AccessibilityEvent.TYPE_VIEW_TEXT_CHANGED, AccessibilityEvent.TYPE_VIEW_SELECTED)) {
                lastTargetUpdateAt = lastUiEventAt
            }
            if (targetChanged
                || (windowChanged && (!foregroundMatchesObservation() || !captureWindowsSafe()) && !approvalShadeVisible())) revision++
        }
    }
    override fun onInterrupt() = cancelAllRequests()
    override fun onConfigurationChanged(newConfig: android.content.res.Configuration) {
        super.onConfigurationChanged(newConfig)
        // Delayed verification may still hold the nodes invalidate() recycles.
        if (activeRequest != null || overlayCapturing) cancelAllRequests() else invalidate()
        overlay.reposition()
        overlay.refreshTheme()
    }
    override fun onDestroy() {
        activeRequest?.let { reply(it, JSObject().apply { put("code", "control_disconnected"); put("retryable", false); put("message", "Phone control disconnected. Observe after reconnecting; do not repeat an uncertain action.") }) }
        capture.close(); nativeWorker.shutdownNow(); main.removeCallbacksAndMessages(null); overlay.hide(); invalidate()
        if (instance === this) {
            instance = null
            TaskService.refreshControlAccess(this)
        }
        super.onDestroy()
    }
    fun refreshOverlayTheme() = overlay.refreshTheme()
    fun setOverlay(enabled: Boolean) { if (enabled) overlay.show() else overlay.hide() }
    fun overlayResult(result: JSObject) = overlay.result(result)
    fun isScreenRequestActive(id: String) = overlay.isScreenRequestActive(id)
    fun overlayCapture(complete: (Result<PhoneCapture>) -> Unit) {
        try {
            ensureOverlayIdle(); overlayCapturing = true
            captureObservation { result -> overlayCapturing = false; overlay.restore(); complete(result) }
        } catch (error: Exception) { overlayCapturing = false; overlay.restore(); complete(Result.failure(error)) }
    }

    fun ensureOverlayIdle() {
        checkUnlocked()
        check(activeRequest == null && !overlayCapturing) { getString(R.string.overlay_busy) }
    }

    @Suppress("DEPRECATION") private fun rotation() = getSystemService(WindowManager::class.java).defaultDisplay.rotation
    // Some OEMs transiently omit rootInActiveWindow while still publishing the
    // active application window. Never fall through to a background app.
    private fun activeRoot(): AccessibilityNodeInfo? = rootInActiveWindow ?: windows.firstOrNull { it.isActive }?.root
    @Suppress("DEPRECATION") private fun foregroundMatchesObservation(): Boolean {
        if (PhoneAccess.screenRecovery(this) != null) return false
        val root = activeRoot() ?: return false
        return try { root.packageName?.toString() == observedPackage && root.windowId == observedWindow }
        finally { root.recycle() }
    }
    @Suppress("DEPRECATION") private fun approvalShadeVisible(): Boolean {
        if (approvalWait == null || PhoneAccess.screenRecovery(this) != null) return false
        val root = activeRoot() ?: return false
        return try { root.packageName?.toString() == "com.android.systemui" } finally { root.recycle() }
    }
    fun beginApproval(id: String) { approvalWait = ApprovalWait(id, observation, revision, android.os.SystemClock.elapsedRealtime()) }
    fun finishApproval(id: String) {
        val wait = approvalWait ?: return
        if (wait.id != id || wait.resolved) return
        // Human review time is not model delay. Any underlying content/app
        // change still invalidates the screenshot, including while waiting.
        if (wait.observation == observation && wait.revision == revision) observedAt += android.os.SystemClock.elapsedRealtime() - wait.started
        approvalResolvedAt = android.os.SystemClock.elapsedRealtime()
        approvalWait = wait.copy(resolved = true)
        main.postDelayed({ if (approvalWait?.id == id && approvalWait?.resolved == true) approvalWait = null }, 1500)
    }
    private fun checkUnlocked() { check(!getSystemService(KeyguardManager::class.java).isKeyguardLocked) { "Unlock the phone before using phone control." } }
    // Approval is an explicit user action. Dismiss its shade before the already
    // approved target is checked; never relax the foreground identity check.
    fun dismissApprovalShade() {
        val root = activeRoot() ?: return
        val shade = root.packageName?.toString() == "com.android.systemui"
        @Suppress("DEPRECATION") root.recycle()
        if (shade) performGlobalAction(if (android.os.Build.VERSION.SDK_INT >= 31) GLOBAL_ACTION_DISMISS_NOTIFICATION_SHADE else GLOBAL_ACTION_BACK)
    }
    @Suppress("DEPRECATION") private fun invalidate() {
        guide.dismiss()
        nodes.values.forEach { it.node.recycle() }
        nodes.clear()
        observation = ""
        screenshotEvidence = null
        pixelGrid = null
        observedEditor = null
        observedEditorSignature = null
    }
    private fun isProtected(node: AccessibilityNodeInfo): Boolean {
        if (node.isPassword || (android.os.Build.VERSION.SDK_INT >= 34 && node.isAccessibilityDataSensitive)) return true
        return protectedField(node.inputType, node.isEditable, node.viewIdResourceName, node.hintText, node.contentDescription)
    }
    // WebView contenteditable may expose only a stale prefix on EditText
    // while its single visible, non-interactive text leaf has the full value.
    // Never concatenate siblings, read a hint or borrow another editor's text.
    @Suppress("DEPRECATION")
    private fun displayedText(node: AccessibilityNodeInfo): String? {
        val reported = node.text?.toString()
        if (!node.isEditable || !node.isFocused || node.childCount != 1 || reported.isNullOrEmpty() ||
            node.isShowingHintText || node.className?.toString() != "android.widget.EditText") return reported
        val leaf = node.getChild(0) ?: return reported
        try {
            if (!leaf.refresh() || leaf.windowId != node.windowId || leaf.packageName != node.packageName ||
                !leaf.isVisibleToUser || leaf.isEditable || leaf.isClickable || leaf.isFocusable || leaf.childCount != 0 ||
                leaf.className?.toString() != "android.widget.TextView" || leaf.isShowingHintText ||
                !leaf.contentDescription.isNullOrBlank() || isProtected(leaf)) return reported
            val value = leaf.text?.toString() ?: return reported
            if (value.length <= reported.length || value.length > 64000 || !value.startsWith(reported) ||
                value == node.hintText?.toString()) return reported
            val bounds = Rect().also { node.getBoundsInScreen(it) }
            if (!bounds.contains(Rect().also { leaf.getBoundsInScreen(it) })) return reported
            var ancestor = node.parent
            try {
                repeat(12) {
                    val current = ancestor ?: return reported
                    if (current.packageName != node.packageName || current.windowId != node.windowId ||
                        isProtected(current)) return reported
                    if (current.className?.toString() == "android.webkit.WebView") return value
                    ancestor = current.parent
                    current.recycle()
                }
            } finally { ancestor?.recycle() }
            return reported
        } finally { leaf.recycle() }
    }
    private fun signature(node: AccessibilityNodeInfo, displayed: String? = displayedText(node)): String {
        val bounds = Rect(); node.getBoundsInScreen(bounds)
        val protected = android.os.Build.VERSION.SDK_INT >= 34 && node.isAccessibilityDataSensitive
        val scroll = if (node.isScrollable) "${node.semanticAction(true, true)}:${node.semanticAction(true, false)}" else ""
        return "${node.windowId}|${node.packageName}|${node.viewIdResourceName}|${node.className}|$displayed|${node.contentDescription}|${bounds.flattenToString()}|${node.isEnabled}|${node.isPassword}|$protected|${node.isClickable}|${node.isScrollable}|${node.isChecked}|${node.isSelected}|$scroll"
    }
    private fun AccessibilityNodeInfo.supports(id: Int) = actionList.any { it.id == id }
    private fun AccessibilityNodeInfo.canScroll() = isScrollable ||
        supports(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD) || supports(AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD) ||
        supports(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_DOWN.id) ||
        supports(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_UP.id)
    private fun AccessibilityNodeInfo.semanticAction(scroll: Boolean, forward: Boolean): Int? {
        if (!scroll) return AccessibilityNodeInfo.ACTION_CLICK.takeIf { supports(it) }
        val primary = if (forward) AccessibilityNodeInfo.ACTION_SCROLL_FORWARD else AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD
        val vertical = if (forward) AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_DOWN.id
            else AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_UP.id
        return when {
            supports(primary) -> primary
            supports(vertical) -> vertical
            else -> null
        }
    }
    @Synchronized fun observe(): JSObject {
        checkUnlocked()
        invalidate()
        // Explicit observations must not replay Android's cached subtree from
        // the previous activity instance or a just-completed text mutation.
        if (android.os.Build.VERSION.SDK_INT >= 33) clearCache()
        val root = activeRoot() ?: throw PhoneUiUnavailable()
        observedPackage = root.packageName?.toString() ?: error("The active app cannot be identified.")
        observedWindow = root.windowId; observedRotation = rotation(); sensitive = false
        root.getBoundsInScreen(observedBounds)
        // A renderer may expose a valid app root with no node bounds, or
        // report the backing surface larger than its physical touch region.
        // Never borrow a different window when the active root is missing.
        if (android.os.Build.VERSION.SDK_INT >= 30) {
            windows.singleOrNull { it.id == observedWindow && it.displayId == android.view.Display.DEFAULT_DISPLAY &&
                it.type == AccessibilityWindowInfo.TYPE_APPLICATION && (it.isActive || it.isFocused) }?.let { target ->
                val bounds = Rect().also { target.getBoundsInScreen(it) }
                if (observedBounds.isEmpty) observedBounds.set(bounds)
                else if (!observedBounds.intersect(bounds)) observedBounds.setEmpty()
            }
        }
        val viewport = phoneViewport(observedBounds)
        observedViewport = viewport
        observedMasks = displayMasks()
        observation = UUID.randomUUID().toString(); observedAt = android.os.SystemClock.elapsedRealtime()
        val result = JSONArray(); var visited = 0; var truncated = false
        fun walk(node: AccessibilityNodeInfo, depth: Int, clickParent: Int?, scrollParent: Int?) {
            if (visited++ >= 512 || depth > 40) { truncated = true; return }
            if (isProtected(node)) { sensitive = true; return }
            var click = clickParent
            var scroll = scrollParent
            if (node.isVisibleToUser && !node.isPassword) {
                val id = nodes.size
                val bounds = Rect(); node.getBoundsInScreen(bounds)
                @Suppress("DEPRECATION") val copy = AccessibilityNodeInfo.obtain(node)
                val visible = viewport?.intersect(bounds.touchBox())?.visible(observedMasks)
                if (!node.isEnabled || visible == null || node.windowId != observedWindow ||
                    node.packageName?.toString() != observedPackage) {
                    click = null
                    scroll = null
                } else {
                    if (node.isClickable || node.supports(AccessibilityNodeInfo.ACTION_CLICK)) click = id
                    if (node.canScroll()) scroll = id
                }
                // Android Settings exposes BACKWARD on the inner RecyclerView
                // and FORWARD on the wrapping ScrollView. Follow only a
                // verified ancestor in the same viewport, never a sibling.
                fun nativeOwner(forward: Boolean): Int? {
                    val owner = scroll ?: return null
                    if (owner == id && node.semanticAction(true, forward) != null) return id
                    val parent = nodes[scrollParent ?: return null] ?: return null
                    if (owner == id && parent.visible != visible) return null
                    return if (forward) parent.forwardOwner else parent.backwardOwner
                }
                val forward = nativeOwner(true)
                val backward = nativeOwner(false)
                val displayed = displayedText(node)
                nodes[id] = Target(copy, signature(node,displayed), node.isFocused, visible, click, scroll, forward, backward)
                result.put(JSONObject().put("nodeId",id).put("text",displayed?.take(2000) ?: "")
                    .put("description",node.contentDescription?.toString()?.take(1000) ?: "").put("class",node.className)
                    .put("clickable",node.isClickable).put("editable",node.isEditable).put("focused",node.isFocused).put("scrollable",node.isScrollable)
                    .put("enabled",node.isEnabled)
                    .put("canScrollForward", if (scroll == id && node.isScrollable) node.semanticAction(true, true) != null else null)
                    .put("scrollForwardNodeId", forward?.takeIf { it != scroll })
                    .put("scrollBackwardNodeId", backward?.takeIf { it != scroll })
                    .put("fieldLabel", formLabel(node))
                    .put("editorHint", if (node.isEditable) node.hintText?.toString()?.take(120) else null)
                    .put("showingHint", node.isShowingHintText)
                    .put("clickNodeId",click).put("scrollNodeId",scroll)
                    .put("visibleBounds",visible?.let { JSONArray(it.edges()) })
                    .put("bounds",JSONArray(listOf(bounds.left,bounds.top,bounds.right,bounds.bottom))))
            }
            for (i in 0 until node.childCount) {
                if (visited >= 512) { truncated = true; break }
                val child = node.getChild(i) ?: continue
                walk(child,depth+1,click,scroll)
                @Suppress("DEPRECATION") child.recycle()
            }
        }
        walk(root,0,null,null)
        incompleteTree = truncated
        @Suppress("DEPRECATION") root.recycle()
        if (android.os.Build.VERSION.SDK_INT >= 33 && safeNativeEditor()) {
            observedEditor = inputMethod?.currentInputEditorInfo
            observedEditorSignature = observedEditor?.let { editorSignature(it) }
        }
        return JSObject().apply {
            put("observationId",observation); put("packageName",observedPackage)
            put("boundsUnit","display_pixels"); put("rotation",observedRotation)
            put("nodes",result); put("truncated",truncated); put("sensitiveFieldsOmitted",true)
            put("containsSensitiveFields",sensitive); put("nativeTextInput", safeNativeEditor())
        }
    }
    private fun controlAllowed(): Boolean = !TaskService.stopRequested.get() &&
        (activeRemoteHost?.let { TaskService.remoteEnabled(this, it) }
            ?: (!TaskService.localTaskActive || TaskService.canShowStatus(this)))
    private fun cancelled() = JSObject().apply {
        put("code", "phone_control_cancelled"); put("retryable", false); put("actionOutcomeUnknown", true)
        put("message", "Phone control stopped. Observe before continuing; never repeat an uncertain send.")
    }
    private fun reply(invoke: Invoke, value: JSObject) {
        if (activeRequest !== invoke) return
        @Suppress("DEPRECATION")
        actionWitness?.receiver?.recycle()
        actionWitness = null
        launchWitness = null
        val step = stepWitness
        stepWitness = null
        if (step != null) {
            try {
                if (!value.has("code")) runCatching { verifyStep(step, value) }
            } finally {
                @Suppress("DEPRECATION")
                step.targets.forEach { it.node.recycle() }
            }
        }
        // Clear ownership before rechecking. Revocation can synchronously
        // cancel all requests and must not resolve the same IPC twice.
        val host = activeRemoteHost
        activeRequest = null; activeRequestId = null; activeRemoteHost = null; fastFeedback = false
        overlay.finishControl(); overlay.restore()
        invoke.resolve(if (host == null || TaskService.remoteEnabled(this, host)) value else cancelled())
    }
    fun holdingGuide(): Boolean = activeRequest == null && activeRemoteHost == null && guide.showing()
    fun dismissCompletedGuide() {
        if (activeRequest == null && !overlayCapturing) invalidate() else guide.dismiss()
    }
    fun cancelAllRequests() {
        fun cancel() {
            cancellationEpoch++
            activeRequest?.let { reply(it, cancelled()) }
            overlay.stopControl(); invalidate(); capture.cancelPending()
        }
        if (Looper.myLooper() == Looper.getMainLooper()) cancel() else main.post { cancel() }
    }
    fun cancelRequest(id: String, remoteHost: String? = null) = main.post {
        if (remoteHost == null) guide.dismiss(id)
        if (activeRequestId == id && activeRemoteHost == remoteHost) activeRequest?.let { request ->
            reply(request, JSObject().apply { put("code", "phone_control_cancelled"); put("retryable", false); put("actionOutcomeUnknown", true); put("message", "Phone operation cancelled. Observe before continuing; never repeat an uncertain send.") })
            overlay.stopControl(); invalidate(); capture.cancelPending()
        }
    }
    fun execute(invoke: Invoke, arguments: JSObject = invoke.getArgs(), requestId: String? = arguments.getString("requestId", null), remoteHost: String? = null) {
        val started = android.os.SystemClock.elapsedRealtime()
        val epoch = cancellationEpoch
        fun ready() {
            if (activeRequest !== invoke) return
            val now = android.os.SystemClock.elapsedRealtime()
            val read = arguments.getString("action") in listOf("observe", "screenshot")
            // SystemUI can expose the underlying root before its dismissal
            // animation stops intercepting gestures. Settle explicit approvals
            // before dispatching input, without replaying the input itself.
            // A local guide cannot inject input. Do not wait for every
            // animated status update, but keep the post-input and approval
            // fences. The actual node is still refreshed before drawing.
            val guideRead = remoteHost == null && arguments.getString("action") == "observe" &&
                arguments.optBoolean("nexaGuideOnly", false)
            val uiQuietMs = if (guideRead) 70L else 200L
            val settleLimitMs = if (guideRead && now - lastActionAt >= 350) 240L else 1200L
            val approvalSettling = now - approvalResolvedAt < 1000 || (approvalWait?.resolved == true && !foregroundMatchesObservation())
            val changing = now-lastActionAt < 350 || now-lastUiEventAt < uiQuietMs ||
                now-lastWindowEventAt < PHONE_WINDOW_SETTLE_MS
            if (now-started < 2000 && (approvalSettling || (read && now-started < settleLimitMs && changing))) {
                main.postDelayed({ ready() }, 60)
            } else {
                if (read && now - started < 1800) {
                    val root = activeRoot()
                    val pending = root == null || (root.childCount == 0 && root.text.isNullOrBlank() && root.contentDescription.isNullOrBlank() && !root.isClickable && !root.isEditable)
                    @Suppress("DEPRECATION") root?.recycle()
                    if (pending) { main.postDelayed({ ready() }, 120); return }
                }
                executeNow(invoke, arguments)
            }
        }
        main.post {
            if (epoch != cancellationEpoch || instance !== this) invoke.resolve(JSObject().apply {
                put("code", "phone_control_cancelled"); put("retryable", false); put("actionPerformed", false)
                put("message", "Phone control stopped before this operation started.")
            })
            else if (activeRequest != null || overlayCapturing) invoke.resolve(JSObject().apply { put("code", "control_busy"); put("retryable", true); put("actionPerformed", false); put("message", "Another phone operation is still finishing. Wait for its result before acting.") })
            else {
                activeRequest = invoke
                guide.dismiss()
                activeRequestId = requestId
                activeRemoteHost = remoteHost
                fastFeedback = arguments.optBoolean("nexaFastFeedback", false)
                overlay.beginControl(arguments.getString("action") !in listOf("observe", "screenshot", "list_apps", "highlight"))
                ready()
            }
        }
    }
    // Reading labels for the full launcher inventory can involve hundreds
    // of binder calls. Only publish or launch on the still-active request.
    private fun <T> packageOperation(invoke: Invoke, resolve: () -> T, deliver: (T) -> Unit) {
        nativeWorker.execute {
            val result = runCatching(resolve)
            main.post {
                if (activeRequest !== invoke) return@post
                try {
                    if (instance !== this || !controlAllowed()) reply(invoke, cancelled())
                    else PhoneAccess.screenRecovery(this)?.let { reply(invoke, it) }
                        ?: deliver(result.getOrThrow())
                } catch (error: Exception) { finishError(invoke, error) }
            }
        }
    }

    private fun executeNow(invoke: Invoke, args: JSObject) {
        try {
            check(instance === this) { "The accessibility service disconnected. Check phone control access." }
            // The app may have lost its Stop channel during the settle wait.
            check(controlAllowed()) { "Phone control stopped." }
            PhoneAccess.screenRecovery(this)?.let { reply(invoke, it); return }
            TaskService.keepControlScreenOn()
            args.optJSONObject("nexaSequence")?.let { marker ->
                stepWitness = bindStep(args, marker)
            }
            when (args.getString("action")) {
                "screenshot" -> captureObservation(args.optString("knownFrameId")) { result -> result.fold({ reply(invoke, it.state) }, { finishError(invoke, it) }) }
                "highlight" -> showGuide(invoke, args)
                "tap" -> pixelGesture(invoke, args, scroll = false)
                "click" -> nodeAction(invoke, args, scroll = false)
                "scroll_forward", "scroll_backward" -> {
                    val coordinates = args.has("x") || args.has("y")
                    require(!coordinates || !args.has("nodeId")) { "Use one scroll node or a screenshot point, not both." }
                    if (coordinates) pixelGesture(invoke,args,scroll = true) else nodeAction(invoke,args,scroll = true)
                }
                "set_text" -> setText(invoke, args)
                "list_apps" -> {
                    val query = args.optString("query").trim()
                    val offset = args.optInt("offset", 0)
                    val local = activeRemoteHost == null && args.optBoolean("nexaLocalInventory")
                    val requested = args.optString("nexaLauncherName").takeIf { local && it.isNotBlank() }
                    packageOperation(invoke, { phoneApps(query, offset, local, requested) }) { reply(invoke, it) }
                }
                "observe" -> reply(invoke, observe())
                "open_app" -> {
                    val name = args.getString("packageName")
                    require(name.matches(Regex("[A-Za-z0-9_]+(\\.[A-Za-z0-9_]+)+")))
                    val localLaunch = fastFeedback
                    val activity = args.optString("nexaLauncherActivity")
                    val requested = args.optString("nexaLauncherName")
                    require(!localLaunch || (activeRemoteHost == null && activity.isNotBlank() && requested.isNotBlank())) {
                        "Select a named app from list_apps or inspect the launcher."
                    }
                    packageOperation(invoke, {
                        if (localLaunch) checkedLauncherIntent(name, activity, requested)
                        else CheckedLaunch(packageManager.getLaunchIntentForPackage(name) ?: error("This app cannot be opened."), false)
                    }) { target ->
                        if (localLaunch) {
                            if (android.os.Build.VERSION.SDK_INT >= 33) clearCache()
                            val root = activeRoot()
                            val alreadyOpen = root?.packageName?.toString() == name
                            val previousWindow = root?.windowId?.takeIf { alreadyOpen }
                            @Suppress("DEPRECATION") root?.recycle()
                            if (!target.singleEntry) {
                                launchWitness = LauncherWitness(name, activity, previousWindow, android.os.SystemClock.uptimeMillis())
                            } else if (alreadyOpen) {
                                val current = observe()
                                if (current.optString("packageName") != name) {
                                    invalidate()
                                    throw PhoneStale("The active app changed. Observe again before continuing.")
                                }
                                current.put("inputMethod", "already_foreground")
                                current.put("verified", true)
                                current.put("actionAccepted", false)
                                current.put("actionPerformed", false)
                                current.put("actionOutcomeUnknown", false)
                                current.put("screenChanged", false)
                                reply(invoke, current)
                                return@packageOperation
                            }
                        }
                        if (!attemptInput(invoke,"package_intent") {
                            startActivity(target.intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                            true
                        }) return@packageOperation
                        completeAction(invoke, true, launchedPackage = name, extra = JSObject().apply {
                            put("inputMethod", "package_intent")
                        })
                    }
                }
                else -> {
                    val action = globalAction(args)
                    if (attemptInput(invoke, "global_action") { performGlobalAction(action) }) {
                        completeAction(invoke, true, extra = JSObject().apply { put("inputMethod", "global_action") })
                    }
                }
            }
        } catch (error: Exception) { finishError(invoke, error) }
    }
    // Android also returns false when an accessibility callback times out.
    // Only validation before dispatch may certify that no input was sent.
    private fun attemptInput(invoke: Invoke, method: String, send: () -> Boolean): Boolean {
        check(controlAllowed()) { "Phone control stopped." }
        if (try { send() } catch (_: Exception) { false }) return true
        invalidate()
        reply(invoke, JSObject().apply {
            put("code", "action_outcome_unknown"); put("inputMethod", method)
            put("actionAccepted", false); put("actionPerformed", true)
            put("actionOutcomeUnknown", true); put("retryable", false)
            put("message", "Android did not confirm the action. Inspect the screen and never repeat uncertain input.")
        })
        return false
    }

    @Suppress("DEPRECATION")
    private fun performNodeAction(invoke: Invoke, target: Target, action: Int, method: String, pixels: Boolean,
                                  requested: Int? = null) {
        if (requested != null && fastFeedback && activeRemoteHost == null && stepWitness == null) {
            // Some Android preference rows destroy their receiver before
            // TYPE_VIEW_CLICKED can be resolved. Keep only the exact visible
            // row title, in memory, until this one readback.
            val title = nodes[requested]?.takeIf { item ->
                action == AccessibilityNodeInfo.ACTION_CLICK && !sensitive && !incompleteTree &&
                    item.visible != null && !item.node.isEditable && !item.node.isPassword &&
                    item.node.viewIdResourceName == "android:id/title" &&
                    item.clickOwner?.let { nodes[it]?.node } == target.node
            }?.node?.text?.toString()?.trim()?.takeIf { it.length in 2..80 }
            actionWitness = ActionWitness(AccessibilityNodeInfo.obtain(target.node),requested,
                action != AccessibilityNodeInfo.ACTION_CLICK,target.node.isFocused,target.node.isSelected,target.node.isChecked,title)
        }
        if (attemptInput(invoke, method) { target.node.performAction(action) }) {
            completeAction(invoke, true, pixels = pixels, extra = JSObject().apply { put("inputMethod", method) })
        }
    }

    private fun finishError(invoke: Invoke, error: Throwable) {
        if (activeRequest !== invoke) return
        if (error is SystemPromptInFront) {
            invalidate()
            reply(invoke, JSObject().apply {
                put("code", "phone_system_prompt")
                put("retryable", false)
                put("requiresUserAction", true)
                put("actionPerformed", false)
                put("message", error.message)
                put("recovery", "Wait for the user to handle the system prompt, then request a fresh screenshot. Do not navigate away or press a button on their behalf.")
            })
            return
        }
        val stale = error is PhoneStale || error is PhoneCaptureChanged
        val state = if (stale) try { observe() } catch (_: Exception) { JSObject() } else JSObject()
        state.put("code", if (stale) "stale_observation" else if (error is PhoneUiUnavailable) "ui_unavailable" else "phone_action_unavailable")
        state.put("retryable", stale || error is PhoneUiUnavailable); state.put("requiresUserAction", false); state.put("actionPerformed", false)
        state.put("message", error.message ?: "Phone action is unavailable.")
        state.put("recovery", if (state.has("observationId")) "Inspect this new observation and use its observationId and nodes. For coordinates, capture a new screenshot. No input was sent." else "Use home or recents to inspect visible app icons. Observe before acting and never repeat an uncertain operation.")
        reply(invoke, state)
    }
    private fun showGuide(invoke: Invoke, args: JSObject) {
        require(activeRemoteHost == null && args.optBoolean("nexaGuideOnly", false)) {
            "A guide is available only for a local guidance request."
        }
        validateTarget(args)
        val id = activeRequestId ?: error("Missing guide request.")
        val key = observation
        val candidate = target(args)
        val bounds = Rect().also { candidate.node.getBoundsInScreen(it) }
        val shape = args.optString("highlightStyle", "arrow")
        fun valid(): Boolean {
            if (instance !== this || key != observation || !controlAllowed() || !TaskService.canShowStatus(this) ||
                !eligibleForPhoneGuide(observedPackage, sensitive,
                    android.os.SystemClock.elapsedRealtime() - observedAt) ||
                PhoneAccess.screenRecovery(this) != null || !foregroundMatchesObservation() ||
                !captureWindowsSafe() || displayMasks().any { it.intersect(bounds.touchBox()) != null }) return false
            validateNode(candidate)
            return candidate.node.windowId == observedWindow &&
                candidate.node.packageName?.toString() == observedPackage &&
                observedRotation == rotation() && observedBounds.contains(bounds.centerX(),bounds.centerY())
        }
        if (!valid()) throw PhoneStale("The guide target is no longer available.")
        guide.point(id, bounds, Rect(observedBounds), shape, ::valid) { drawn ->
            if (activeRequest !== invoke) return@point
            if (!drawn) {
                finishError(invoke, PhoneStale("The guide could not be shown on this surface."))
            } else {
                reply(invoke, JSObject().apply {
                    put("observationId", key)
                    put("packageName", observedPackage)
                    put("guideShown", true)
                    put("highlightStyle", shape)
                    put("actionPerformed", false)
                    put("message", "Temporary guide shown. No input was sent.")
                })
            }
        }
    }

    private fun validateTarget(args: JSObject) {
        checkUnlocked()
        check(!TaskService.stopRequested.get()) { "The task was stopped." }
        if (args.getString("observationId") != observation || observation.isEmpty()) throw PhoneStale("Inspect the current observation before acting.")
        val currentRoot = activeRoot() ?: throw PhoneUiUnavailable()
        val currentPackage = currentRoot.packageName?.toString(); val currentWindow = currentRoot.windowId
        @Suppress("DEPRECATION") currentRoot.recycle()
        if (currentPackage != observedPackage || currentWindow != observedWindow || rotation() != observedRotation) throw PhoneStale("The foreground app or display changed.")
        if (approvalWait?.resolved == true) approvalWait = null
        require(args.getString("packageName") == observedPackage) { "The target package must match the observation." }
    }
    private fun currentCapturePlan(): PhoneCapturePlan {
        if (android.os.Build.VERSION.SDK_INT < 30) return PhoneCapturePlan(
            masks = windows.filter { it.type == AccessibilityWindowInfo.TYPE_INPUT_METHOD }
                .map { window -> Rect().also { window.getBoundsInScreen(it) }.touchBox() }.filter { it.valid })
        val viewport = phoneViewport(observedBounds)
            ?: return PhoneCapturePlan(blocked = "The app has no visible display area.")
        val display = getSystemService(WindowManager::class.java).maximumWindowMetrics.bounds.touchBox()
        val layers = windows.filter { it.displayId == android.view.Display.DEFAULT_DISPLAY }.map { window ->
            val kind = when (window.type) {
                AccessibilityWindowInfo.TYPE_APPLICATION -> PhoneLayerKind.APP
                AccessibilityWindowInfo.TYPE_SYSTEM -> PhoneLayerKind.SYSTEM
                AccessibilityWindowInfo.TYPE_ACCESSIBILITY_OVERLAY -> PhoneLayerKind.ACCESSIBILITY
                AccessibilityWindowInfo.TYPE_INPUT_METHOD -> PhoneLayerKind.IME
                else -> PhoneLayerKind.OTHER
            }
            val own = kind == PhoneLayerKind.ACCESSIBILITY && (guide.owns(window.id) || overlay.ownsWindow(window.id))
            PhoneLayer(window.id, window.layer, Rect().also { window.getBoundsInScreen(it) }.touchBox(),
                kind, window.isFocused || window.isActive, own, window.isInPictureInPictureMode)
        }
        return phoneCapturePlan(display, viewport, observedWindow, layers, android.os.Build.VERSION.SDK_INT >= 34)
    }
    private fun captureWindowsSafe() = currentCapturePlan().blocked == null
    private fun displayMasks() = currentCapturePlan().masks
    @Suppress("DEPRECATION") private fun editorBounds(): Pair<Int, Rect>? {
        val focus = findFocus(AccessibilityNodeInfo.FOCUS_INPUT) ?: return null
        return try {
            if (!focus.refresh() || !focus.isEditable || !focus.isFocused || isProtected(focus)) null
            else focus.windowId to Rect().also { focus.getBoundsInScreen(it) }
        } finally { focus.recycle() }
    }
    private data class Hit(val id: Int, val signature: String, val focused: Boolean, val clickable: Boolean)

    // Match by Android identity, never the list index. Unrelated view inserts,
    // progress animations and ticking clocks can renumber the complete tree.
    private fun hitStack(point: Pair<Float, Float>): List<Hit> {
        val (x, y) = point
        return nodes.mapNotNull { (id, target) ->
            val area = target.visible ?: return@mapNotNull null
            if (!area.contains(x,y) && !area.contains(kotlin.math.floor(x+.5f),kotlin.math.floor(y+.5f))) return@mapNotNull null
            Hit(id, target.signature, target.focused, target.clickOwner == id)
        }
    }
    private fun captureObservation(knownFrameId: String? = null, contact: Pair<Float, Float>? = null,
                                   complete: (Result<PhoneCapture>) -> Unit) {
        val request = activeRequest
        val epoch = cancellationEpoch
        overlay.suspend()
        main.postDelayed({
            if (activeRequest !== request) return@postDelayed
            if (epoch != cancellationEpoch) {
                complete(Result.failure(IllegalStateException("Phone capture was interrupted.")))
                return@postDelayed
            }
            var previousNodes = emptyList<AccessibilityNodeInfo>()
            @Suppress("DEPRECATION") fun releasePreviousNodes() { previousNodes.forEach { it.recycle() }; previousNodes = emptyList() }
            try {
                check(instance === this && (overlayCapturing || controlAllowed())) { "Phone control stopped." }
                val previousId = observation
                val previousEvidence = screenshotEvidence
                val previousEditor = observedEditor
                val hits = contact?.let(::hitStack)
                // Native equality includes the source-node and window IDs,
                // unlike matching only labels and bounds on replacement views.
                @Suppress("DEPRECATION")
                previousNodes = nodes.values.map { AccessibilityNodeInfo.obtain(it.node) }
                val state = observe()
                check(!sensitive && !state.getBoolean("truncated")) { "This screen contains sensitive controls or an incomplete UI tree. Use accessible controls." }
                val plan = currentCapturePlan()
                if (plan.systemPrompt) throw SystemPromptInFront(getString(R.string.overlay_system_prompt))
                plan.blocked?.let { error(it) }
                if (plan.masks != observedMasks) throw PhoneCaptureChanged("The app's visible area changed before capture.")
                val id = observation; val version = revision; val screenRotation = observedRotation
                val redactions = plan.masks.map { Rect(it.left, it.top, it.right, it.bottom) }
                capture.capture(state, Rect(observedBounds), redactions, knownFrameId, plan.windowOnly,
                    { activeRequest === request && observation == id && revision == version && rotation() == screenRotation &&
                        (overlayCapturing || controlAllowed()) && instance === this && foregroundMatchesObservation() &&
                        currentCapturePlan() == plan }) { result ->
                    try {
                        if (activeRequest !== request) return@capture
                        result.onSuccess { frame ->
                            val evidence = PhoneScreenEvidence(observedPackage, observedWindow, observedRotation, version,
                                frame.visibleBounds,
                                plan.masks.map { it.edges() },
                                frame.width, frame.height, frame.displayWidth, frame.displayHeight, frame.fingerprint,
                                nodes.map { (id, target) -> "$id|${target.signature}|${target.focused}|${target.node.isFocused}|${target.node.isClickable}|${target.node.isEditable}|${target.node.isScrollable}" },
                                observedEditorSignature)
                            // Retain only a fully unchanged native target; changed
                            // pixels/tree/focus/revision keep the newly issued ID.
                            val sameNativeControls = previousNodes.size == nodes.size && previousNodes.zip(nodes.values).all { (previous, current) -> previous == current.node }
                            frame.sameNativeTarget = sameNativeControls && previousEditor === observedEditor &&
                                previousEvidence?.copy(fingerprint = frame.fingerprint) == evidence
                            if (contact != null && hits != null && previousEditor === observedEditor &&
                                previousEvidence?.copy(fingerprint = frame.fingerprint, revision = version,
                                    controls = evidence.controls) == evidence) {
                                val current = hitStack(contact)
                                frame.sameTouchTarget = current.size == hits.size && current.zip(hits).all { (now, then) ->
                                    previousNodes[then.id] == nodes[now.id]?.node && then.copy(id = now.id) == now
                                }
                            }
                            observation = retainPhoneObservationId(previousId, previousEvidence, previousEditor, id, evidence, observedEditor, sameNativeControls)
                            frame.state.put("observationId", observation)
                            screenshotEvidence = evidence
                            pixelGrid = frame.grid
                        }
                        overlay.restoreFeedback()
                        complete(result)
                    } finally { releasePreviousNodes() }
                }
            } catch (error: Exception) { releasePreviousNodes(); complete(Result.failure(error)) }
        }, 120)
    }

    @Suppress("DEPRECATION")
    private fun completeAction(
        invoke: Invoke, accepted: Boolean, pixels: Boolean = false, extra: JSObject = JSObject(),
        textTarget: Target? = null, expectedText: String? = null, before: Readback = readback(),
        launchedPackage: String? = null
    ) {
        if (activeRequest !== invoke) return
        lastActionAt = android.os.SystemClock.elapsedRealtime()
        // Keep an identity witness, not an actionable node. The initial
        // set-text acknowledgement can precede asynchronous form validation.
        val witness = textTarget?.takeIf { extra.optBoolean("textMatched", false) }
            ?.let { AccessibilityNodeInfo.obtain(it.node) }
        val originalPackage = observedPackage
        val originalWindow = observedWindow
        invalidate()
        val started = lastActionAt
        fun finish(state: JSObject) {
            if (witness != null) {
                val stillMatched = state.has("observationId") && observedPackage == originalPackage &&
                    observedWindow == originalWindow && nodes.values.any {
                        it.node == witness && !isProtected(it.node) && displayedText(it.node) == expectedText
                    }
                witness.recycle()
                if (!stillMatched) markTextUnverified(extra)
            }
            val fresh = state.has("observationId")
            val after = readback()
            val uncertain = extra.optBoolean("actionOutcomeUnknown",false) || (accepted && !fresh)
            state.put("actionAccepted", accepted)
            val effect=actionWitness?.takeIf {
                accepted && fresh && !uncertain && !sensitive && !incompleteTree && observedPackage == originalPackage
            }?.let { witness ->
                val live=nodes.values.singleOrNull { it.node == witness.receiver && it.visible != null }?.node
                when {
                    witness.scroll -> if (witness.matchedEvent && live != null && originalWindow == observedWindow)
                        "target_scrolled" else null
                    live?.isEditable == true && !witness.focused && live.isFocused -> "editor_focused"
                    live != null && (live.isSelected != witness.selected || live.isChecked != witness.checked) -> "selection_changed"
                    witness.matchedEvent -> "target_clicked"
                    witness.navigationTitle != null && originalWindow != observedWindow &&
                        foregroundMatchesObservation() && nodes.values.count { item ->
                            val node = item.node
                            item.visible != null && node.windowId == observedWindow && !node.isEditable &&
                                node.packageName?.toString() == originalPackage &&
                                (node.isHeading || node.viewIdResourceName?.substringAfterLast('/') in
                                    setOf("collapsing_toolbar","action_bar_title","toolbar")) &&
                                (node.text?.toString()?.trim() == witness.navigationTitle ||
                                    node.contentDescription?.toString()?.trim() == witness.navigationTitle)
                        } == 1 -> {
                            state.put("effectProof", "destination_title")
                            "target_clicked"
                        }
                    else -> null
                }
            }
            if (effect != null) {
                state.put("nativeEffect",effect)
                state.put("effectNodeId",actionWitness?.requested)
                if (effect == "target_scrolled") state.put("scrollForwardMoved", actionWitness?.forwardMoved == true)
            }
            state.put("verified", effect != null || extra.optBoolean("textMatched", false) ||
                (fresh && launchedPackage != null && state.optString("packageName") == launchedPackage))
            state.put("actionPerformed", accepted || uncertain)
            state.put("actionOutcomeUnknown", uncertain)
            if (fresh) {
                state.put("screenChanged", originalPackage != observedPackage || originalWindow != observedWindow ||
                    before.controls != after.controls || before.scroll != after.scroll ||
                    (before.pixels != null && after.pixels != null && before.pixels != after.pixels))
            }
            if (!accepted || !fresh) {
                state.put("code", if (uncertain) "action_outcome_unknown" else "phone_action_rejected")
                state.put("retryable", false)
                state.put("message", if (uncertain) "Input may have occurred. Inspect before continuing. Do not replay."
                    else "Android did not accept the gesture. Inspect the target or scroll boundary.")
            }
            if (fresh) state.put("next", "Inspect this post-action observation and use its new observationId for the next operation. Never repeat an uncertain send.")
            extra.keys().forEach { key -> state.put(key, extra.get(key)) }
            reply(invoke, state)
        }
        var previousEditor: Pair<Int, Rect>? = null
        fun settled() {
            if (activeRequest !== invoke) { witness?.recycle(); return }
            val now = android.os.SystemClock.elapsedRealtime()
            val evidence = accepted && (lastTargetUpdateAt > started || extra.optBoolean("textMatched", false))
            // A layout event can beat the debounced TYPE_VIEW_SCROLLED.
            // Wait briefly for the exact receiver without sending another
            // gesture. Missing acknowledgements still stop the chain.
            val waitingForScroll = accepted && actionWitness?.let { it.scroll && !it.matchedEvent } == true &&
                now - started < 720L
            val waitingForNavigation = accepted && actionWitness?.navigationTitle != null && now - started < 550L
            if (waitingForScroll || waitingForNavigation || waitForPhoneReadback(fastFeedback, evidence, now - started, now - lastUiEventAt, now - lastWindowEventAt)) {
                main.postDelayed({ settled() }, 60)
                return
            }
            // Bounds can move by a few final pixels with no content event.
            // Sample only the focused editor before exporting the next tree.
            if (accepted && !pixels && expectedText == null && now - started < 2400) {
                val bounds = runCatching { editorBounds() }.getOrNull()
                if (bounds != null && bounds != previousEditor) {
                    previousEditor = bounds
                    main.postDelayed({ settled() }, 180)
                    return
                }
            }
            if (launchedPackage != null) {
                // startActivity() returning is not proof Android brought the
                // requested app forward. Never return the previous app's tree.
                val root = activeRoot()
                val ready = root != null && root.packageName?.toString() == launchedPackage &&
                    launchWitness?.confirms(launchedPackage, root.windowId) != false
                root?.recycle()
                val observed = if (ready && controlAllowed()) runCatching { observe() }.getOrNull() else null
                // A splash can expose the right package before its UI.
                // Poll observations only. Never replay the launcher intent.
                val target = observed?.takeIf { it.optString("packageName") == launchedPackage &&
                    launchWitness?.confirms(observedPackage, observedWindow) != false }
                if (now - started < 4000 && (target == null ||
                        (now - started < 1300 && target.optJSONArray("nodes")?.length() == 0)) &&
                    controlAllowed() && PhoneAccess.screenRecovery(this) == null) {
                    main.postDelayed({ settled() }, 110)
                    return
                }
                if (target != null) finish(target)
                else {
                    invalidate()
                    finish(JSObject().apply { put("observationPending", true) })
                }
            } else if (pixels && android.os.Build.VERSION.SDK_INT >= 30) captureObservation { result ->
                result.fold({ finish(it.state) }, { finish(try { observe() } catch (_: Exception) { JSObject().apply { put("observationPending", true) } }) })
            } else finish(try { observe() } catch (_: Exception) { JSObject().apply { put("observationPending", true) } })
        }
        settled()
    }

    private fun pixelGesture(invoke: Invoke, args: JSObject, scroll: Boolean) {
        validateTarget(args)
        require(!args.has("nodeId") && args.opt("x") is Number && args.opt("y") is Number) {
            "Use x and y in the current screenshot's pixel coordinates."
        }
        val count = if (args.has("tapCount")) {
            val requested = args.opt("tapCount")
            require(!scroll && requested is Number && requested.toDouble() in listOf(1.0,2.0)) {
                "tapCount must be 1 or 2 and is supported only for tap."
            }
            requested.toInt()
        } else 1
        val expected = screenshotEvidence ?: throw PhoneStale("Capture a screenshot before choosing coordinates.")
        val expectedId = observation
        val (pointX, pointY) = requireNotNull(expected.tapPoint(args.getDouble("x"), args.getDouble("y"))) {
            "Tap inside the visible app, outside masked system and keyboard areas."
        }
        val oldGrid = pixelGrid
        val anchor = pointX to pointY
        val density = resources.displayMetrics.density
        val strokes = if (scroll) {
            val viewport = observedViewport ?: throw PhoneStale("Viewport unavailable.")
            val pane = nodes.values.filter { it.node.canScroll() && it.node.isEnabled }
                .mapNotNull { it.visible }.filter { it.contains(pointX,pointY) }
                .minByOrNull { it.width.toLong() * it.height }
                ?: viewport.visible(observedMasks,anchor) ?: throw PhoneStale("The scroll region is covered.")
            phoneSwipe(pane, args.getString("action") == "scroll_forward", density, anchor)?.let { listOf(it) }
        } else phoneTaps(pointX,pointY,count)
        // Recheck the full swipe path. For taps, compare the actual contact
        // neighborhood instead of vetoing unrelated motion across the screen.
        val region = strokes?.firstOrNull()?.let { expected.contactRegion(it, density) }
        captureObservation(contact = if (scroll) null else anchor) { result -> result.fold({ frame ->
            if (activeRequest !== invoke) return@fold
            val samePath = region != null && (if (scroll) frame.sameNativeTarget else frame.sameTouchTarget) &&
                oldGrid?.matches(frame.grid,region) == true
            if (observation != expectedId && !samePath) {
                // Pressed colors and focus animations can repaint even the
                // contact itself. Only a stable, named native button can
                // resolve that ambiguity. Never fall back after dispatch.
                if (!scroll && count == 1 && frame.sameTouchTarget) {
                    try {
                        if (semanticPoint(invoke, args, frame, pointX, pointY, false, repaint = true)) return@fold
                    } catch (error: Exception) { finishError(invoke,error); return@fold }
                }
                frame.state.put("code", "stale_observation"); frame.state.put("retryable", true); frame.state.put("actionPerformed", false)
                frame.state.put("change", when {
                    observedPackage != expected.packageName || observedWindow != expected.windowId || observedRotation != expected.rotation -> "foreground"
                    expected.controls != screenshotEvidence?.controls -> "controls"
                    expected.fingerprint != frame.fingerprint -> "pixels"
                    else -> "controls"
                })
                frame.state.put("message", "The screen changed. Inspect this new screenshot and choose the target again; no input was sent.")
                reply(invoke, frame.state); return@fold
            }
            try {
                // A requested double tap and a position inside a canvas/editor
                // have no single-node equivalent. For a projected button
                // center or one scroll pane prefer its native action.
                if ((fastFeedback || strokes == null) && count == 1 &&
                    semanticPoint(invoke, args, frame, pointX, pointY, scroll)) return@fold
                requireNotNull(strokes) { "The visible pane is too small for a swipe and has no native scroll action." }
                val method = if (scroll) "swipe" else if (count == 2) "double_tap" else "tap"
                gesture(invoke,strokes,method,pixels = true)
            } catch (error: Exception) { finishError(invoke, error) }
        }, { finishError(invoke, it) }) }
    }

    private fun checkGestureTarget() {
        checkUnlocked()
        check(controlAllowed() && foregroundMatchesObservation() && observedRotation == rotation() &&
            phoneViewport(observedBounds) == observedViewport && captureWindowsSafe() &&
            displayMasks() == observedMasks && !sensitive && !incompleteTree) {
            "Gesture target changed, is protected, or is no longer visible."
        }
    }

    private fun semanticPoint(invoke: Invoke, args: JSObject, frame: PhoneCapture, x: Float, y: Float,
                              scroll: Boolean, repaint: Boolean = false): Boolean {
        val candidate = nodes.entries.singleOrNull { (id, target) ->
            target.visible?.contains(x, y) == true && id == (if (scroll) target.scrollOwner else target.clickOwner)
        } ?: return false
        val target = candidate.value
        if (!scroll) {
            if (target.node.isEditable || !target.node.className.toString().endsWith("Button") &&
                !target.node.isCheckable) return false
            if (repaint) {
                if (target.node.text.isNullOrBlank() && target.node.contentDescription.isNullOrBlank() &&
                    target.node.viewIdResourceName.isNullOrBlank()) return false
                if (target.visible?.contains(kotlin.math.floor(x+.5f),kotlin.math.floor(y+.5f)) != true) return false
            } else {
                val point = frame.state.getJSONArray("nodes").getJSONObject(candidate.key).optJSONArray("tapPoint") ?: return false
                if (args.getDouble("x") != point.getDouble(0) || args.getDouble("y") != point.getDouble(1)) return false
            }
        }
        validateNode(target)
        val action = target.node.semanticAction(scroll, args.getString("action") == "scroll_forward") ?: return false
        checkGestureTarget()
        // Once submitted, even a lost/negative acknowledgement must not
        // cause a second physical tap. Only absence of an action falls back.
        performNodeAction(invoke, target, action, if (scroll) "accessibility_scroll" else "accessibility_click", pixels = true)
        return true
    }

    private fun gesture(invoke: Invoke, strokes: List<PhoneStroke>, method: String, pixels: Boolean) {
        if (activeRequest !== invoke) return
        checkGestureTarget()
        val builder = GestureDescription.Builder()
        for (stroke in strokes) {
            val path = Path().apply {
                moveTo(stroke.x,stroke.y)
                if (stroke.y != stroke.endY) lineTo(stroke.x,stroke.endY)
            }
            builder.addStroke(GestureDescription.StrokeDescription(path,stroke.start,stroke.duration))
        }
        val gesture = builder.build()
        val before = readback()
        var answered = false
        lateinit var timeout: Runnable
        fun done(accepted: Boolean, uncertain: Boolean) {
            if (answered) return
            answered = true
            main.removeCallbacks(timeout)
            if (activeRequest !== invoke) return
            completeAction(invoke, accepted, pixels = pixels, before = before, extra = JSObject().apply {
                put("inputMethod",method)
                if (uncertain) put("actionOutcomeUnknown",true)
            })
        }
        timeout = Runnable { done(false,true) }
        invalidate()
        main.postDelayed(timeout,5000)
        try {
            if (!dispatchGesture(gesture, object : GestureResultCallback() {
                override fun onCompleted(gestureDescription: GestureDescription?) { done(true,false) }
                override fun onCancelled(gestureDescription: GestureDescription?) { done(false,true) }
            }, main)) done(false,false)
        } catch (_: Exception) { done(false,true) }
    }

    private fun swipe(invoke: Invoke, args: JSObject, area: TouchBox) {
        val stroke = requireNotNull(phoneSwipe(area, args.getString("action") == "scroll_forward",
            resources.displayMetrics.density)) { "The visible pane is too small for a swipe." }
        gesture(invoke,listOf(stroke),"swipe",pixels = false)
    }

    @Suppress("DEPRECATION")
    private fun nodeAction(invoke: Invoke, args: JSObject, scroll: Boolean) {
        validateTarget(args)
        require(!args.has("tapCount")) { "For double taps use tap and a current screenshot." }
        val target = target(args)
        val ownerId = if (scroll) target.scrollOwner else target.clickOwner
        val owner = ownerId?.let { nodes[it] }
            ?: throw PhoneStale("No visible enabled action on this control. Inspect the screen before choosing another target.")
        validateNode(owner)
        if (target !== owner) {
            // A label inside a list row can be visible without having its
            // own click action. Never guess a sibling or a row by position.
            var ancestor = target.node.parent
            var depth = 0
            while (ancestor != null && ancestor != owner.node && depth++ < 40) {
                val current = ancestor
                ancestor = if (current.isEnabled && !isProtected(current)) current.parent else null
                current.recycle()
            }
            val same = ancestor == owner.node
            ancestor?.recycle()
            if (!same || target.visible?.intersect(requireNotNull(owner.visible)) == null) {
                throw PhoneStale("The action container changed.")
            }
        }
        val area = owner.visible ?: throw PhoneStale("Target is covered.")
        if (observedViewport != phoneViewport(observedBounds) ||
            !captureWindowsSafe() || observedMasks != displayMasks()) throw PhoneStale("The visible area changed.")
        val forward = args.getString("action") == "scroll_forward"
        val action = owner.node.semanticAction(scroll, forward)
        if (action == null) {
            // A container center may land on a distinct child (including
            // Send). Only an explicit point may pass the tap policy.
            require(stepWitness == null) { "This sequence needs a native scroll action." }
            require(scroll) {
                "No accessible click action. Inspect a screenshot and request a separate tap on the intended target."
            }
            require(android.os.Build.VERSION.SDK_INT >= 30) {
                "This control has no accessible action. A visible gesture requires Android 11 or later."
            }
            overlay.suspend()
            main.postDelayed({
                if (activeRequest !== invoke) return@postDelayed
                try {
                    validateTarget(args); validateNode(owner); validateNode(target)
                    swipe(invoke,args,area)
                } catch (error: Exception) { finishError(invoke,error) }
            },80)
            return
        }
        check(controlAllowed() && foregroundMatchesObservation())
        val method = if (scroll) "accessibility_scroll" else "accessibility_click"
        performNodeAction(invoke, owner, action, if (target === owner) method else method+"_ancestor",
            pixels = stepWitness != null, requested = args.getInt("nodeId"))
    }

    private fun target(args: JSObject): Target {
        val target = nodes[args.getInteger("nodeId")] ?: throw PhoneStale("Select a node from the current observation.")
        validateNode(target)
        return target
    }
    private fun validateNode(target: Target) {
        if (!target.node.refresh() || isProtected(target.node) || !target.node.isVisibleToUser ||
            target.node.windowId != observedWindow || target.node.packageName?.toString() != observedPackage ||
            !target.node.isEnabled || signature(target.node) != target.signature) throw PhoneStale("The target control changed.")
    }
    private fun editorSignature(editor: android.view.inputmethod.EditorInfo) = "${editor.packageName}|${editor.fieldId}|${editor.fieldName}|${editor.inputType}|${editor.imeOptions}"
    private fun observedEditorMatches(): Boolean {
        if (android.os.Build.VERSION.SDK_INT < 33 || !safeNativeEditor()) return false
        val current = inputMethod?.currentInputEditorInfo ?: return false
        // Android returns a new InputConnection wrapper on every getter call,
        // but retains this EditorInfo object until the editor starts/restarts.
        return current === observedEditor && editorSignature(current) == observedEditorSignature
    }
    private fun safeNativeEditor(): Boolean {
        if (android.os.Build.VERSION.SDK_INT < 33 || sensitive) return false
        val editor = inputMethod?.currentInputEditorInfo ?: return false
        if (editor.packageName != observedPackage || inputMethod?.currentInputConnection == null) return false
        val type = editor.inputType
        val variation = type and android.text.InputType.TYPE_MASK_VARIATION
        return when (type and android.text.InputType.TYPE_MASK_CLASS) {
            android.text.InputType.TYPE_CLASS_TEXT -> variation !in listOf(android.text.InputType.TYPE_TEXT_VARIATION_PASSWORD, android.text.InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD, android.text.InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD)
            android.text.InputType.TYPE_CLASS_NUMBER -> variation != android.text.InputType.TYPE_NUMBER_VARIATION_PASSWORD
            else -> true
        }
    }
    private fun formLabel(node: AccessibilityNodeInfo): String? {
        if (!node.isEditable || !node.isEnabled || node.className?.toString() != "android.widget.EditText" ||
            !node.supports(AccessibilityNodeInfo.ACTION_SET_TEXT) || isProtected(node) ||
            (node.inputType and android.text.InputType.TYPE_MASK_CLASS) != android.text.InputType.TYPE_CLASS_TEXT ||
            (node.inputType and android.text.InputType.TYPE_MASK_VARIATION) != android.text.InputType.TYPE_TEXT_VARIATION_NORMAL) return null
        return (node.hintText?.toString()?.takeIf { it.isNotBlank() } ?: node.contentDescription?.toString())
            ?.trim()?.takeIf { it.isNotEmpty() && it.length <= 80 && it.none(Char::isISOControl) }
    }

    @Suppress("DEPRECATION")
    private fun bindStep(args: JSObject, marker: JSONObject): StepWitness {
        check(activeRemoteHost == null && android.os.Build.VERSION.SDK_INT >= 30 && !sensitive && !incompleteTree)
        validateTarget(args)
        checkGestureTarget()
        val index = marker.getInt("index")
        val ids = marker.getJSONArray("nodeIds")
        val labels = marker.getJSONArray("labels")
        val action = args.getString("action")
        val form = action == "set_text"
        require(index in 0..5)
        if (form) {
            require(ids.length() in 2..6 && index < ids.length() && labels.length() == ids.length())
            require(args.getInt("nodeId") == ids.getInt(index))
            require(args.getString("text").let { it.isNotEmpty() && it.length <= 512 && it.none(Char::isISOControl) })
        } else {
            require(index in 0..2 && ids.length() == 1 && labels.length() == 0)
            require(action == "screenshot" || (action in listOf("scroll_forward","scroll_backward") &&
                args.getInt("nodeId") == ids.getInt(0)))
        }
        val selected = (0 until ids.length()).map { i ->
            val id = ids.getInt(i)
            val target = nodes[id] ?: throw PhoneStale("The observed native control is missing.")
            validateNode(target)
            require(target.visible != null && target.focused == target.node.isFocused)
            if (form) {
                val label = labels.getString(i)
                require(label == formLabel(target.node) && nodes.values.count { formLabel(it.node) == label } == 1)
                if (i >= index) require(target.node.isShowingHintText || target.node.text.isNullOrEmpty()) {
                    "Only empty fields can be filled in a sequence."
                }
            } else {
                require(target.scrollOwner == id && !target.node.isEditable)
                if (action != "screenshot") require(target.node.semanticAction(true, action == "scroll_forward") != null)
            }
            target
        }
        require(selected.map { it.node }.distinct().size == selected.size)
        // An unrelated focused editor is a hard stop. No IME, focus transfer,
        // click, keyboard shortcut or submit can be synthesized by this path.
        require(nodes.values.none { it.node.isEditable && it.node.isFocused && it !in selected })
        val targets = selected.map { target ->
            StepTarget(AccessibilityNodeInfo.obtain(target.node), formLabel(target.node),
                Rect().also { target.node.getBoundsInScreen(it) }, target.signature, target.focused)
        }
        return StepWitness(targets,index,action,observedWindow,observedPackage,observedRotation)
    }

    private fun verifyStep(step: StepWitness, state: JSObject) {
        check(state.has("image") && state.has("frameId") && !sensitive && !incompleteTree &&
            step.app == observedPackage && step.windowId == observedWindow && step.rotation == observedRotation)
        checkGestureTarget()
        val form = step.operation == "set_text"
        if (step.operation.startsWith("scroll_")) check(step.scrolled)
        val current = step.targets.mapIndexed { i, before ->
            val entry = nodes.entries.single { (_, target) -> target.node == before.node }
            val live = entry.value
            validateNode(live)
            check(live.visible != null && Rect().also { live.node.getBoundsInScreen(it) } == before.bounds)
            if (form) {
                check(before.label != null && before.label == formLabel(live.node))
                if (i != step.index) check(before.signature == live.signature)
                else check(state.optBoolean("textMatched"))
            } else {
                check(entry.key == live.scrollOwner && live.node.isFocused == before.focused)
            }
            entry.key
        }
        check(nodes.none { (id,node) -> node.node.isEditable && node.node.isFocused && id !in current })
        state.put("nativeSequence", JSONObject().put("index",step.index).put("nodeIds",JSONArray(current)))
    }

    private fun setText(invoke: Invoke, args: JSObject) {
        validateTarget(args)
        require(args.has("text") && !args.isNull("text")) { "Provide the text to enter." }
        val text = args.getString("text"); require(text.length <= 64_000) { "Enter at most 64000 characters at a time." }
        val target = if (args.has("nodeId") && !args.isNull("nodeId")) target(args)
            else nodes.values.firstOrNull { it.focused && it.node.isEditable }?.also {
                validateNode(it)
                if (!it.node.isFocused) throw PhoneStale("The focused editor changed. Observe again before entering text.")
            }
        if (target != null) {
            require(target.node.isEditable && !isProtected(target.node)) { "Choose a non-sensitive editable control." }
            if (target.node.supports(AccessibilityNodeInfo.ACTION_SET_TEXT)) {
                val payload = Bundle().apply { putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text) }
                if (attemptInput(invoke, "accessibility_set_text") { target.node.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, payload) }) {
                    verifyText(invoke, target, text, false)
                }
                return
            }
            if (!target.focused || !target.node.isFocused) throw PhoneStale("Click the editor and inspect the new observation before using native text input.")
        }
        require(stepWitness == null) { "A field sequence cannot switch to keyboard input." }
        if (android.os.Build.VERSION.SDK_INT < 33) throw IllegalStateException("The app rejected accessibility text input. Native editor fallback requires Android 13+.")
        if (!foregroundMatchesObservation() || TaskService.stopRequested.get()) throw PhoneStale("The input target changed.")
        if (!observedEditorMatches()) throw PhoneStale("The native editor changed. Observe again before entering text.")
        if (target != null) {
            validateNode(target)
            if (!target.node.isFocused) throw PhoneStale("The focused editor changed.")
        }
        val connection = inputMethod?.currentInputConnection ?: throw PhoneStale("The native editor disconnected.")
        if (attemptInput(invoke, "native_input_connection") {
            connection.performContextMenuAction(android.R.id.selectAll)
            connection.commitText(text, 1, null)
            true
        }) verifyText(invoke, target, text, true)
    }
    private fun markTextUnverified(result: JSObject) {
        result.put("textMatched", false)
        result.put("code", "text_not_verified")
        result.put("retryable", false)
        result.put("actionPerformed", true)
        result.put("message", "Text input was attempted but the final readback did not match. Inspect the screen before proceeding.")
    }
    private fun verifyText(invoke: Invoke, target: Target?, expected: String, native: Boolean) {
        val started = android.os.SystemClock.elapsedRealtime()
        fun finish(matched: Boolean) = completeAction(invoke, true, pixels = stepWitness != null, extra = JSObject().apply {
            put("textMatched", matched); put("inputMethod", if (native) "native_input_connection" else "accessibility_set_text")
            if (!matched) markTextUnverified(this)
        }, textTarget = target, expectedText = expected)
        fun check() {
            if (activeRequest !== invoke) return
            if (!foregroundMatchesObservation() || TaskService.stopRequested.get()) { finish(false); return }
            if (target != null && target.node.refresh() && !isProtected(target.node) && displayedText(target.node) == expected) { finish(true); return }
            if (target != null && android.os.SystemClock.elapsedRealtime() - started < 1500) { main.postDelayed({ check() }, 80); return }
            if (native && android.os.Build.VERSION.SDK_INT >= 33 && safeNativeEditor()) {
                val connection = inputMethod?.currentInputConnection
                // Reading an editor is an IPC round trip. Keep it off the UI thread.
                nativeWorker.execute {
                    val readback = try { connection?.getSurroundingText(64_000, 64_000, 0) } catch (_: Exception) { null }
                    main.post { if (activeRequest === invoke) finish(foregroundMatchesObservation() && safeNativeEditor() && readback?.offset == 0 && readback.text.toString() == expected) }
                }
            } else finish(false)
        }
        // Only a retryable node read can start early. Native editor IPC has
        // one final read, so keep its original delay and foreground checks.
        main.postDelayed({ check() }, if (fastFeedback && target != null) 60L else 180L)
    }

    private fun globalAction(args: JSObject): Int {
        check(!TaskService.stopRequested.get()) { "The task was stopped." }
        val operation = args.getString("action")
        // Home and Recents remain available when the app exposes no UI.
        if (operation !in listOf("home", "recents")) validateTarget(args)
        else checkUnlocked()
        return when (operation) {
            "back" -> GLOBAL_ACTION_BACK
            "home" -> GLOBAL_ACTION_HOME
            "recents" -> GLOBAL_ACTION_RECENTS
            else -> error("Unsupported phone action.")
        }
    }
}
