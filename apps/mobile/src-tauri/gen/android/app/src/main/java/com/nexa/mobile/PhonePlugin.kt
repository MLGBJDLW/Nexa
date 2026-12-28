package com.nexa.mobile

import android.Manifest
import android.app.*
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.provider.Settings
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import app.tauri.annotation.Command
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import androidx.activity.result.ActivityResult
import com.journeyapps.barcodescanner.ScanOptions
import com.journeyapps.barcodescanner.ScanIntentResult
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Plugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject

@TauriPlugin(permissions = [
    Permission(strings = [Manifest.permission.RECORD_AUDIO], alias = "microphone"),
    Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = "notifications"),
])
class PhonePlugin(private val activity: Activity): Plugin(activity) {
    companion object { var instance: PhonePlugin? = null }
    override fun load(webView: android.webkit.WebView) { instance = this }
    fun taskStopped(session: String? = null) { trigger("taskStop",JSObject().apply {
        if (session != null) put("controlSession", session)
    }) }
    fun overlayRequest(value: JSObject) { trigger("overlayRequest", value) }
    @Command fun overlayTheme(invoke: Invoke) = activity.runOnUiThread {
        OverlayPalette(activity).apply { update(invoke.getArgs()); applySystemBars(activity) }
        PhoneAccessibilityService.instance?.refreshOverlayTheme()
        invoke.resolve(JSObject())
    }
    @Command fun overlayResult(invoke: Invoke) = activity.runOnUiThread {
        PhoneAccessibilityService.instance?.overlayResult(invoke.getArgs()); invoke.resolve(JSObject())
    }
    @Command fun overlayActive(invoke: Invoke) = activity.runOnUiThread {
        invoke.resolve(JSObject().apply { put("active", PhoneAccessibilityService.instance?.isScreenRequestActive(invoke.getArgs().getString("requestId")) == true) })
    }
    private val secrets = SecretStore(activity)
    private val speech = PhoneSpeech(activity)
    @Volatile private var foreground = true
    @Volatile private var foregroundOnly = false
    private var pendingListen: Invoke? = null
    private var preparedListenId: String? = null
    private var captureOwnerId: String? = null
    private var permissionListen: Invoke? = null
    private var microphonePrompt: Invoke? = null
    private var meetingStart: Invoke? = null
    private var voiceCallId: String? = null
    private var retiredVoiceCallId: String? = null
    private var meetingGranted = false
    private val meetingBusy get() = meetingStart != null || MeetingCaptureService.busy
    override fun onResume(activity: androidx.appcompat.app.AppCompatActivity) {
        foreground = true
        TaskService.refreshControlAccess(activity)
        MeetingCaptureService.visibility(true)
        if (meetingGranted) meetingStart?.let { openMeeting(it) }
        // Discard the single, unscoped reply posted by older app versions.
        activity.getSystemService(NotificationManager::class.java).cancel(TaskService.REPLY_NOTIFICATION)
        pendingListen?.let { pendingListen = null; speech.listen(it) }
    }
    override fun onPause(activity: androidx.appcompat.app.AppCompatActivity) {
        foreground = false
        if (!MeetingCaptureService.ownsVoice(voiceCallId, input = false)) speech.stop()
        if (foregroundOnly) { TaskService.stopRequested.set(true); taskStopped() }
    }
    override fun onStop(activity: androidx.appcompat.app.AppCompatActivity) {
        microphonePrompt?.reject("speech_interrupted")
        microphonePrompt = null
        MeetingCaptureService.visibility(false)
        cancelMeetingStart()
    }

    // A permission result grants no recording lease. The currently visible
    // panel must still own the original gesture and start a separate capture.
    @Command fun microphoneAccess(invoke: Invoke) = activity.runOnUiThread {
        when {
            !foreground -> invoke.reject("speech_interrupted")
            meetingBusy || speech.inputBusy || pendingListen != null || permissionListen != null || microphonePrompt != null ->
                invoke.reject("speech_busy")
            hasAudioPermission() -> invoke.resolve(JSObject().apply { put("granted", true) })
            else -> {
                microphonePrompt = invoke
                try {
                    requestPermissionForAlias("microphone", invoke, "microphoneAccessResult")
                } catch (_: Exception) {
                    microphonePrompt = null
                    invoke.reject("speech_permission")
                }
            }
        }
    }
    private fun hasAudioPermission() =
        ContextCompat.checkSelfPermission(activity, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
    @PermissionCallback private fun microphoneAccessResult(invoke: Invoke) {
        if (microphonePrompt !== invoke) return
        microphonePrompt = null
        invoke.resolve(JSObject().apply { put("granted", hasAudioPermission()) })
    }
    @Command fun liveScreen(invoke: Invoke) = activity.runOnUiThread {
        LiveScreenSession.command(activity, instance === this && foreground, invoke)
    }

    override fun onDestroy(activity: androidx.appcompat.app.AppCompatActivity) {
        LiveScreenSession.destroyOwner(activity)
        if (instance === this) { MeetingCaptureService.cancelVoice(); instance = null }
        cancelMeetingStart(); cancelPendingSpeech("speech_interrupted"); speech.destroy(); imports.shutdown()
    }
    fun muteVoiceCall(id: String) {
        if (voiceCallId != id) return
        preparedListenId = null
        captureOwnerId = null
        cancelPendingSpeech("speech_interrupted")
        speech.cancelListening()
    }
    fun finishVoiceCall(id: String) {
        if (voiceCallId != id) return
        muteVoiceCall(id)
        voiceCallId = null
        speech.stop()
    }
    @Command fun voiceCall(invoke: Invoke) = activity.runOnUiThread {
        val args = invoke.getArgs()
        if (args.getString("action") != "start") {
            if (args.getString("action") == "stop") retiredVoiceCallId = args.getString("id")
            MeetingCaptureService.command(activity, invoke, voice = true)
            return@runOnUiThread
        }
        when {
            retiredVoiceCallId == args.getString("id") || !foreground ||
                activity.isFinishing || activity.isDestroyed -> invoke.reject("speech_interrupted")
            !hasAudioPermission() -> invoke.reject("speech_permission")
            !TaskService.canShowStatus(activity) -> invoke.reject("Enable task notifications before starting a background voice call.")
            meetingBusy || speech.inputBusy || pendingListen != null || permissionListen != null ||
                microphonePrompt != null -> invoke.reject("speech_busy")
            else -> try {
                preparedListenId = null
                speech.stopSpeech()
                MeetingCaptureService.start(activity, invoke, voice = true)
                voiceCallId = args.getString("id")
            } catch (_: Exception) { invoke.reject("speech_interrupted") }
        }
    }
    private fun cancelPendingSpeech(reason: String) {
        pendingListen?.reject(reason); pendingListen = null
        permissionListen?.reject(reason); permissionListen = null
    }
    @Command fun speech(invoke: Invoke) = activity.runOnUiThread {
        val args = invoke.getArgs()
        val requestId = args.optString("requestId").takeUnless { it.isEmpty() || it == "null" }
        val action = args.getString("action")
        val call = args.optString("voiceCallId").takeUnless { it.isEmpty() || it == "null" }
        val recording = action == "prepare" || action == "listen"
        val ownsCall = call != null && call == voiceCallId && MeetingCaptureService.ownsVoice(call, recording)
        if ((call != null && !ownsCall) || (ownsCall && action == "listen" && !args.optBoolean("control"))) {
            invoke.reject("speech_interrupted")
            return@runOnUiThread
        }
        if (MeetingCaptureService.inCall && !ownsCall && (recording || action in listOf("play", "speak", "configure"))) {
            invoke.reject("speech_busy")
            return@runOnUiThread
        }
        when (action) {
            "prepare" -> when {
                requestId == null -> invoke.reject("speech_failed")
                (meetingBusy && !ownsCall) || speech.inputBusy || pendingListen != null || permissionListen != null -> invoke.reject("speech_busy")
                else -> { preparedListenId = requestId; invoke.resolve(JSObject()) }
            }
            // A release/cancel can arrive while Rust is resolving a cloud key.
            // Revoking the prepared ID prevents that delayed listen from opening the mic.
            "listen" -> when {
                requestId != null && preparedListenId != requestId -> invoke.reject("speech_cancelled")
                (meetingBusy && !ownsCall) || speech.inputBusy || pendingListen != null || permissionListen != null -> invoke.reject("speech_busy")
                else -> {
                    preparedListenId = null; captureOwnerId = requestId
                    if (hasAudioPermission()) {
                        if (foreground || ownsCall) speech.listen(invoke) else invoke.reject("speech_interrupted")
                    } else if (ownsCall || !foreground) invoke.reject("speech_permission")
                    else { permissionListen = invoke; requestPermissionForAlias("microphone", invoke, "microphoneGranted") }
                }
            }
            "cancel", "finish" -> {
                if (requestId == null || preparedListenId == requestId) preparedListenId = null
                if (requestId == null || captureOwnerId == requestId) {
                    if (invoke.getArgs().getString("action") == "cancel") {
                        captureOwnerId = null; cancelPendingSpeech("speech_cancelled"); speech.cancelListening()
                    } else if (pendingListen != null || permissionListen != null) cancelPendingSpeech("speech_cancelled") else speech.finishListening()
                }
                invoke.resolve(JSObject())
            }
            "speak" -> if (foreground || ownsCall) speech.speak(invoke) else invoke.reject("speech_interrupted")
            "play" -> if (foreground || ownsCall) speech.play(invoke) else invoke.reject("speech_interrupted")
            "stop" -> { speech.stopSpeech(); invoke.resolve(JSObject()) }
            "status" -> guarded(invoke) { speech.status() }
            "configure" -> guarded(invoke) { speech.configure(invoke.getArgs()) }
            "settings" -> guarded(invoke) { PhoneAccess.open(activity, if (invoke.getArgs().getString("mode", "system") == "tts") "tts" else "speech"); JSObject() }
            else -> invoke.reject("Unsupported speech operation.")
        }
    }
    @PermissionCallback private fun microphoneGranted(invoke: Invoke) {
        if (permissionListen !== invoke) return
        permissionListen = null
        if (ContextCompat.checkSelfPermission(activity, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
            // OEM permission activities can deliver the result before onResume.
            // Starting then immediately cancels recognition in onPause.
            if (foreground) speech.listen(invoke)
            else { pendingListen?.reject("speech_cancelled"); pendingListen = invoke }
        }
        else invoke.reject("speech_permission")
    }

    private fun cancelMeetingStart() {
        meetingStart?.reject(activity.getString(R.string.meeting_ended))
        meetingStart = null
        meetingGranted = false
    }

    @Command fun meetingCapture(invoke: Invoke) = activity.runOnUiThread {
        val args = invoke.getArgs()
        val action = args.getString("action")
        if (action != "start" && action != "prepare") {
            if (action == "stop" && meetingStart?.getArgs()?.getString("id") == args.getString("id")) {
                cancelMeetingStart()
                invoke.resolve(JSObject().apply { put("id", args.getString("id")); put("stopped", true) })
            } else MeetingCaptureService.command(activity, invoke)
            return@runOnUiThread
        }
        if (meetingBusy || speech.inputBusy || pendingListen != null || permissionListen != null) {
            invoke.reject(activity.getString(R.string.meeting_busy))
            return@runOnUiThread
        }
        if (!foreground || activity.isFinishing || activity.isDestroyed) {
            invoke.reject(activity.getString(R.string.meeting_interrupted))
            return@runOnUiThread
        }
        meetingStart = invoke
        val permissions = mutableListOf<String>()
        if (ContextCompat.checkSelfPermission(activity, Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED)
            permissions.add("microphone")
        val settings = activity.getPreferences(Activity.MODE_PRIVATE)
        if (Build.VERSION.SDK_INT >= 33 && !settings.getBoolean("notificationsRequested", false) &&
            ContextCompat.checkSelfPermission(activity, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            settings.edit().putBoolean("notificationsRequested", true).apply()
            permissions.add("notifications")
        }
        if (permissions.isEmpty()) openMeeting(invoke)
        else try { requestPermissionForAliases(permissions.toTypedArray(), invoke, "meetingPermissions") }
        catch (_: Exception) { cancelMeetingStart() }
    }

    @PermissionCallback private fun meetingPermissions(invoke: Invoke) {
        if (meetingStart !== invoke) return
        if (ContextCompat.checkSelfPermission(activity, Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            meetingStart = null
            invoke.reject(activity.getString(R.string.meeting_permission))
        } else if (foreground) openMeeting(invoke)
        else meetingGranted = true // The permission callback can precede onResume.
    }

    private fun openMeeting(invoke: Invoke) {
        meetingStart = null
        meetingGranted = false
        if (invoke.getArgs().getString("action") == "prepare") {
            invoke.resolve(JSObject().apply { put("id", invoke.getArgs().getString("id")) })
            return
        }
        try { MeetingCaptureService.start(activity, invoke) }
        catch (_: Exception) { invoke.reject(activity.getString(R.string.meeting_interrupted)) }
    }
    private fun guarded(invoke: Invoke, action: () -> JSObject) { try { invoke.resolve(action()) } catch (error: Exception) { invoke.reject(error.message ?: "Native service unavailable.") } }
    @Command fun secureRead(invoke: Invoke) = guarded(invoke) { JSObject().apply { put("value",secrets.read(invoke.getArgs().getString("key"))) } }
    private val imports = java.util.concurrent.Executors.newSingleThreadExecutor()
    @Command fun importFiles(invoke: Invoke) = activity.runOnUiThread {
        if (invoke.getArgs().optBoolean("shared")) {
            val incoming = activity.intent
            if (incoming == null || incoming.action !in listOf(Intent.ACTION_SEND, Intent.ACTION_SEND_MULTIPLE)) {
                invoke.resolve(JSObject().apply { put("documents", org.json.JSONArray()) })
                return@runOnUiThread
            }
            val sources = PhoneImports.uris(incoming)
            incoming.action = null
            copyDocuments(invoke, sources)
        } else {
            val picker = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
                .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
            try { startActivityForResult(invoke, picker, "documentsSelected") } catch (e: Exception) { invoke.reject(e.message ?: "File picker unavailable.") }
        }
    }
    @ActivityCallback private fun documentsSelected(invoke: Invoke, result: ActivityResult) {
        copyDocuments(invoke, result.data?.takeIf { result.resultCode == Activity.RESULT_OK }?.let(PhoneImports::uris).orEmpty())
    }
    private fun copyDocuments(invoke: Invoke, sources: List<android.net.Uri>) {
        val staging = invoke.getArgs().getString("staging") ?: return invoke.reject("Workspace unavailable.")
        imports.execute { guarded(invoke) {
            JSObject().apply { put("documents", PhoneImports.stage(activity, java.io.File(staging), sources)) }
        } }
    }
    @Command fun scanPairing(invoke: Invoke) {
        try {
            val options = ScanOptions().setDesiredBarcodeFormats(ScanOptions.QR_CODE)
                .setCaptureActivity(PairingScannerActivity::class.java)
                .setBeepEnabled(false).setOrientationLocked(false)
            startActivityForResult(invoke, options.createScanIntent(activity), "pairingScanned")
        } catch (error: Exception) { invoke.reject(error.message ?: "The camera could not be opened. Paste the pairing link instead.") }
    }
    @ActivityCallback private fun pairingScanned(invoke: Invoke, result: ActivityResult) = guarded(invoke) {
        val scanned = ScanIntentResult.parseActivityResult(result.resultCode, result.data)
        JSObject().apply { put("url", scanned.contents) }
    }
    @Command fun secureWrite(invoke: Invoke) = guarded(invoke) {
        val args = invoke.getArgs(); secrets.write(args.getString("key"),args.getString("value",null)); JSObject()
    }
    @Command fun capabilities(invoke: Invoke) = activity.runOnUiThread {
        guarded(invoke) {
            TaskService.refreshControlAccess(activity)
            PhoneAccess.status(activity)
        }
    }
    @Command fun requestPermission(invoke: Invoke) = guarded(invoke) {
        when(invoke.getArgs().getString("permission")) {
            "accessibility", "app_info", "battery" -> PhoneAccess.open(activity, invoke.getArgs().getString("permission"))
            "notifications" -> {
                val preferences = activity.getPreferences(Activity.MODE_PRIVATE)
                if (Build.VERSION.SDK_INT >= 33 && !preferences.getBoolean("notificationsRequested", false) &&
                    ContextCompat.checkSelfPermission(activity, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                    preferences.edit().putBoolean("notificationsRequested", true).apply()
                    activity.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS),702)
                } else PhoneAccess.open(activity, "notifications")
            }
            else -> error("Unsupported permission.")
        }; JSObject()
    }
    @Command fun holdPhoneGuide(invoke: Invoke) = activity.runOnUiThread {
        guarded(invoke) {
            val lease = invoke.getArgs().getString("lease", "").orEmpty()
            val held = lease.length == 36 && !foregroundOnly && !TaskService.stopRequested.get() &&
                TaskService.localTaskActive && TaskService.remoteHost == null && TaskService.canShowStatus(activity) &&
                PhoneAccessibilityService.instance?.holdingGuide() == true
            if (held) TaskService.guideLease = lease
            JSObject().apply { put("held",held) }
        }
    }
    @Command fun taskService(invoke: Invoke) = activity.runOnUiThread {
        val release = invoke.getArgs().getString("releaseGuide", null)
        if (release != null && !ownsPhoneGuideRelease(release, TaskService.guideLease, TaskService.remoteHost)) {
            invoke.resolve(JSObject())
            return@runOnUiThread
        }
        if (!invoke.getArgs().getBoolean("active")) {
            if (foregroundOnly) { foregroundOnly = false; invoke.resolve(JSObject()); return@runOnUiThread }
            TaskService.stopAndWait(activity, invoke); return@runOnUiThread
        }
        guarded(invoke) {
        val intent = Intent(activity,TaskService::class.java)
        if(invoke.getArgs().getBoolean("active")) {
            check(TaskService.remoteHost == null) { "Turn off computer phone control before starting a local phone task." }
            if (TaskService.guideLease != null) {
                PhoneAccessibilityService.instance?.dismissCompletedGuide()
                TaskService.guideLease = null
                if (!TaskService.canShowStatus(activity)) {
                    TaskService.localTaskActive = false
                    activity.stopService(Intent(activity, TaskService::class.java))
                    error("Task notifications changed. Reopen Nexa Mode before continuing.")
                }
            }
            if (!TaskService.canShowStatus(activity)) {
                check(foreground) { "Open Nexa to run a task without notifications." }
                TaskService.stopRequested.set(false)
                foregroundOnly = true
                if (!foreground) { foregroundOnly = false; error("Open Nexa to run a task without notifications.") }
                return@guarded JSObject()
            }
            TaskService.stopRequested.set(false); TaskService.localTaskActive = true
            try { ContextCompat.startForegroundService(activity,intent) } catch (error: Exception) { TaskService.localTaskActive = false; throw error }
        }
        JSObject()
        }
    }
    @Command fun releasePhoneControl(invoke: Invoke) = activity.runOnUiThread {
        guarded(invoke) {
            TaskService.releaseLocalControl(invoke.getArgs().getString("session"))
            JSObject()
        }
    }
    @Command fun phoneControl(invoke: Invoke) = activity.runOnUiThread {
        try {
            if (invoke.getArgs().getString("action") == "status") invoke.resolve(PhoneAccess.status(activity))
            else {
                if (foregroundOnly || !TaskService.canShowStatus(activity)) {
                    invoke.resolve(JSObject().apply {
                        put("code", "task_notifications_disabled"); put("requiresUserAction", true)
                        put("actionPerformed", false); put("retryable", false)
                        put("message", "Enable Task notifications in Phone settings, then start a new task. No screen action was sent.")
                    })
                    return@runOnUiThread
                }
                if (TaskService.guideLease != null || !TaskService.claimLocalControl(invoke.getArgs().optString("nexaControlSession"))) {
                    invoke.resolve(JSObject().apply {
                        put("code", "phone_control_cancelled"); put("actionPerformed", false); put("retryable", false)
                        put("message", "This phone task is no longer active. No screen action was sent.")
                    })
                    return@runOnUiThread
                }
                val service = PhoneAccessibilityService.instance
                if (service == null) invoke.resolve(PhoneAccess.recovery(activity)) else service.execute(invoke)
            }
        } catch (error: Exception) { invoke.reject(error.message ?: "Phone control is unavailable.") }
    }
    @Command fun cancelPhoneControl(invoke: Invoke) {
        PhoneAccessibilityService.instance?.cancelRequest(invoke.getArgs().getString("requestId")); invoke.resolve(JSObject())
    }
    @Command fun remoteControl(invoke: Invoke) = activity.runOnUiThread {
        try {
            val args = invoke.getArgs(); val host = args.getString("hostId", "").orEmpty()
            when (args.getString("action")) {
                "status" -> invoke.resolve(JSObject().apply { put("enabled", TaskService.remoteEnabled(activity, host)) })
                "enable" -> {
                    require(host.isNotBlank() && host.length <= 128) { "Choose a paired computer." }
                    check(!TaskService.localTaskActive && !foregroundOnly) { "Stop the local phone task before enabling computer control." }
                    check(TaskService.remoteHost == null || TaskService.remoteHost == host) { "Turn off the current computer's phone control before enabling another computer." }
                    check(PhoneAccessibilityService.instance != null) { "Enable phone control access first." }
                    check(TaskService.canShowStatus(activity)) { "Enable task notifications so Stop remains reachable." }
                    TaskService.remoteHost = host; TaskService.stopRequested.set(false)
                    try { ContextCompat.startForegroundService(activity, Intent(activity, TaskService::class.java)) }
                    catch (error: Exception) { TaskService.requestStop(activity); throw error }
                    invoke.resolve(JSObject())
                }
                "disable" -> {
                    if (TaskService.remoteHost == host) { TaskService.requestStop(activity); TaskService.stopAndWait(activity, invoke) }
                    else invoke.resolve(JSObject())
                }
                "cancel" -> { PhoneAccessibilityService.instance?.cancelRequest(args.getString("requestId"), host); invoke.resolve(JSObject()) }
                "execute" -> {
                    check(TaskService.remoteEnabled(activity, host)) { "Phone control was stopped or is not enabled for this computer." }
                    val service = PhoneAccessibilityService.instance ?: error("Phone control access disconnected.")
                    val operation = JSObject(args.getJSONObject("arguments").toString())
                    if (operation.getString("action") == "status") invoke.resolve(PhoneAccess.status(activity))
                    else service.execute(invoke, operation, args.getString("requestId"), host)
                }
                else -> error("Unsupported remote control operation.")
            }
        } catch (error: Exception) { invoke.reject(error.message ?: "Remote phone control is unavailable.") }
    }
    @Command fun assistantOverlay(invoke: Invoke) = activity.runOnUiThread {
        guarded(invoke) {
            val enabled = invoke.getArgs().getBoolean("enabled")
            val service = PhoneAccessibilityService.instance
            check(!enabled || service != null) { "Enable phone control access before using the floating assistant." }
            service?.setOverlay(enabled)
            activity.getSharedPreferences("phone-assistant", Activity.MODE_PRIVATE).edit().putBoolean("overlay", enabled).apply()
            JSObject()
        }
    }
    @Command fun shareFile(invoke: Invoke) = guarded(invoke) {
        val file = java.io.File(invoke.getArgs().getString("path")).canonicalFile
        require(file.toPath().startsWith(java.io.File(activity.cacheDir,"shared").canonicalFile.toPath()))
        val uri = androidx.core.content.FileProvider.getUriForFile(activity,"${activity.packageName}.fileprovider",file)
        val intent = Intent(Intent.ACTION_SEND).setType("*/*").putExtra(Intent.EXTRA_STREAM,uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        activity.startActivity(Intent.createChooser(intent,activity.getString(R.string.share_file))); JSObject()
    }
    @Command fun taskResult(invoke: Invoke) = activity.runOnUiThread {
        guarded(invoke) {
            if (!foreground && invoke.getArgs().getString("status") == "completed") {
                PhoneReplies.post(activity, invoke.getArgs().getString("conversationId"), invoke.getArgs().getString("runId"))
            }
            JSObject()
        }
    }
    @Command fun replyRead(invoke: Invoke) = activity.runOnUiThread {
        guarded(invoke) {
            if (foreground) PhoneReplies.read(activity, invoke.getArgs().getString("conversationId"), invoke.getArgs().getString("runId"))
            JSObject()
        }
    }
    @Command fun scheduleWake(invoke: Invoke) = activity.runOnUiThread {
        guarded(invoke) {
            val args = invoke.getArgs()
            PhoneScheduleJobs.reconcile(activity, if (args.isNull("nextWakeAt")) null else args.getString("nextWakeAt"))
            PhoneReplies.reconcileApprovals(activity, args)
            JSObject()
        }
    }
    @Command fun notificationTarget(invoke: Invoke) = activity.runOnUiThread {
        guarded(invoke) {
            val incoming = activity.intent
            if (MeetingCaptureService.consumeOpen(incoming)) {
                return@guarded JSObject().apply { put("meeting", true) }
            }
            consumeShortcut(activity, incoming)?.let { shortcut ->
                return@guarded JSObject().apply { put("shortcut", shortcut) }
            }
            if (incoming?.action in listOf(Intent.ACTION_SEND, Intent.ACTION_SEND_MULTIPLE)) {
                val share = requireNotNull(incoming)
                val uris = PhoneImports.uris(share)
                if (uris.isNotEmpty()) return@guarded JSObject().apply { put("shared", true) }
                val draft = share.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
                share.action = null
                return@guarded JSObject().apply { put("draft", draft) }
            }
            val target = PhoneReplies.consume(activity.intent)
            JSObject().apply {
                if (target != null) { put("conversationId", target.first); put("schedules", target.second) }
            }
        }
    }
    @Command fun approval(invoke: Invoke) {
        try {
            val args = invoke.getArgs(); val id = args.getString("id")
            val notifications = activity.getSystemService(NotificationManager::class.java)
            if (args.getBoolean("cancel",false)) { TaskService.answer(id,false); notifications.cancel(id.hashCode()); invoke.resolve(JSObject()); return }
            TaskService.pending(id,invoke)
            if (!notifications.areNotificationsEnabled()) return
            fun action(allow: Boolean): PendingIntent = PendingIntent.getService(activity,31*id.hashCode()+if(allow)1 else 0,
                Intent(activity,TaskService::class.java).setAction(if(allow) "allow" else "deny").putExtra("approvalId",id),PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
            TaskService.ensureChannels(activity)
            val notice = NotificationCompat.Builder(activity,TaskService.CHANNEL)
                .setSmallIcon(R.drawable.ic_nexa_notification).setContentTitle(activity.getString(R.string.approval_title))
                .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
                .setOngoing(true).setOnlyAlertOnce(true).setCategory(NotificationCompat.CATEGORY_RECOMMENDATION)
                .setContentIntent(PendingIntent.getActivity(activity, 0, PhoneReplies.openIntent(activity, args.getString("conversationId")!!),
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE))
            if (!args.getBoolean("hasChoices", false)) {
                notice.addAction(NotificationCompat.Action.Builder(0, activity.getString(R.string.approval_allow), action(true))
                    .setAuthenticationRequired(true).build())
            }
            notice.addAction(0, activity.getString(R.string.approval_deny), action(false))
            notifications.notify(id.hashCode(), notice.build())
        } catch(error: Exception) { invoke.reject(error.message ?: "Approval notification failed.") }
    }
}
