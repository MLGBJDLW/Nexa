package com.nexa.mobile

import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Channel
import app.tauri.annotation.InvokeArg
import java.util.Locale
import java.util.UUID

@InvokeArg
class DictationArgs {
    var progress: Channel? = null
    var requestId: String? = null
}

/** Only the active request receives acoustic levels and cumulative interim words. */
private class DictationProgress(private val args: DictationArgs) {
    private var lastLevelAt = 0L
    fun level(value: Float) {
        val now = SystemClock.elapsedRealtime()
        if (!value.isFinite() || now - lastLevelAt < 75) return
        lastLevelAt = now
        send("level", value.coerceIn(0f, 1f))
    }
    fun send(key: String, value: Any) {
        args.progress?.send(JSObject().apply { put("requestId", args.requestId); put(key, value) })
    }
}

/** One activity-owned speech session. No WebView microphone or embedded model. */
class PhoneSpeech(private val activity: Activity) {
    private val main = Handler(Looper.getMainLooper())
    private var recognizer: SpeechRecognizer? = null
    private var listening: Invoke? = null
    private var tts: TextToSpeech? = null
    private var ready = false
    private var speaking: Invoke? = null
    private var speechRequestedAt = 0L
    private var playbackStartMs: Long? = null
    private var speechId = ""
    private var engineGeneration = 0L
    private var initTimeout: Runnable? = null
    private val playbackTimeout = Runnable {
        if (speaking != null) {
            finishSpeech("speech_timeout")
            resetEngine()
        }
    }
    private fun expectProgress(delayMs: Long) {
        main.removeCallbacks(playbackTimeout)
        main.postDelayed(playbackTimeout, delayMs)
    }
    private val preferences = activity.getSharedPreferences("phone-speech", Activity.MODE_PRIVATE)
    private val recorder = PhoneAudioRecorder()
    private val audioPlayer = PhoneAudioPlayer()
    val inputBusy: Boolean get() = listening != null || recorder.active
    private fun onDeviceAvailable() = Build.VERSION.SDK_INT >= 31 && SpeechRecognizer.isOnDeviceRecognitionAvailable(activity)
    fun status() = JSObject().apply {
        put("mode", preferences.getString("mode", "system"))
        put("outputMode", preferences.getString("outputMode", "system"))
        put("language", preferences.getString("language", ""))
        put("systemAvailable", SpeechRecognizer.isRecognitionAvailable(activity))
        put("onDeviceAvailable", onDeviceAvailable())
        put("microphoneGranted", androidx.core.content.ContextCompat.checkSelfPermission(activity, android.Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED)
    }
    fun configure(args: JSObject): JSObject {
        val mode = args.getString("mode", "system").orEmpty()
        val language = args.getString("language", "").orEmpty()
        val outputMode = args.getString("outputMode", preferences.getString("outputMode", "system")).orEmpty()
        require(outputMode in listOf("system", "cloud")) { "Unsupported speech output mode." }
        require(mode in listOf("system", "on_device", "cloud")) { "Unsupported speech mode." }
        require(language.isEmpty() || language.matches(Regex("[A-Za-z]{2,8}(-[A-Za-z0-9]{1,8})*"))) { "Choose a valid speech language." }
        preferences.edit().putString("mode", mode).putString("outputMode", outputMode).putString("language", language).apply()
        return status()
    }
    private fun language(args: JSObject): String = preferences.getString("language", "").orEmpty().ifBlank {
        args.getString("language", "").orEmpty().ifBlank { Locale.getDefault().toLanguageTag() }
    }
    private var waitingForSpeech = false
    private val recognitionTimeout = Runnable {
        // An idle recognizer can finish one call utterance without failing
        // the call. Keep engine startup and response timeouts distinct.
        finishRecognition(error = if (waitingForSpeech) "speech_no_match" else "speech_timeout")
    }
    private fun resetEngine() {
        engineGeneration++
        initTimeout?.let { main.removeCallbacks(it) }; initTimeout = null
        runCatching { tts?.shutdown() }; tts = null; ready = false
    }

    fun listen(invoke: Invoke) = activity.runOnUiThread {
        if (listening != null || recorder.active) { invoke.reject("speech_busy"); return@runOnUiThread }
        val progress = if (invoke.getArgs().has("progress")) DictationProgress(invoke.parseArgs(DictationArgs::class.java)) else null
        if (preferences.getString("mode", "system") == "cloud") {
            stopSpeech()
            recorder.start(invoke, progress?.let { it::level }) { progress?.send("captured", true) }
            return@runOnUiThread
        }
        val requestedOnDevice = preferences.getString("mode", "system") == "on_device"
        if (requestedOnDevice && !onDeviceAvailable()) { invoke.reject("speech_on_device_unavailable"); return@runOnUiThread }
        val onDevice = requestedOnDevice || (!SpeechRecognizer.isRecognitionAvailable(activity) && onDeviceAvailable())
        if (!onDevice && !SpeechRecognizer.isRecognitionAvailable(activity)) { invoke.reject("speech_unavailable"); return@runOnUiThread }
        stopSpeech()
        listening = invoke
        startRecognition(invoke, onDevice, progress)
    }
    private fun startRecognition(invoke: Invoke, onDevice: Boolean, progress: DictationProgress?) {
        waitingForSpeech = false
        try {
            val session = if (onDevice && Build.VERSION.SDK_INT >= 31) SpeechRecognizer.createOnDeviceSpeechRecognizer(activity) else SpeechRecognizer.createSpeechRecognizer(activity)
            recognizer = session
            var partialText = ""
            fun current() = listening === invoke && recognizer === session
            session.setRecognitionListener(object : RecognitionListener {
                override fun onReadyForSpeech(params: Bundle?) { if (current()) {
                    waitingForSpeech = invoke.getArgs().has("voiceCallId")
                    armRecognitionTimeout()
                } }
                override fun onBeginningOfSpeech() { if (current()) { waitingForSpeech = false; armRecognitionTimeout() } }
                override fun onRmsChanged(rmsdB: Float) { if (current()) progress?.level(rmsdB / 12f) }
                override fun onBufferReceived(buffer: ByteArray?) {
                    if (current() && buffer != null) progress?.level(PhoneAudioRecorder.pcmLevel(buffer, buffer.size, bigEndian = true))
                }
                override fun onEndOfSpeech() { if (current()) { waitingForSpeech = false; armRecognitionTimeout() } }
                override fun onError(error: Int) {
                    if (!current()) return
                    // A broken/default network service must not make an
                    // available Android on-device engine unreachable. Retry
                    // once locally, never loop or silently enable a cloud API.
                    if (!onDevice && partialText.isBlank() && onDeviceAvailable() && error in listOf(SpeechRecognizer.ERROR_CLIENT, SpeechRecognizer.ERROR_SERVER, SpeechRecognizer.ERROR_NETWORK, SpeechRecognizer.ERROR_NETWORK_TIMEOUT)) {
                        recognizer = null; session.cancel(); session.destroy()
                        startRecognition(invoke, true, progress); return
                    }
                    val message = when (error) {
                        SpeechRecognizer.ERROR_NO_MATCH, SpeechRecognizer.ERROR_SPEECH_TIMEOUT -> "speech_no_match"
                        SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> "speech_permission"
                        SpeechRecognizer.ERROR_NETWORK, SpeechRecognizer.ERROR_NETWORK_TIMEOUT -> "speech_network"
                        SpeechRecognizer.ERROR_RECOGNIZER_BUSY -> "speech_busy"
                        SpeechRecognizer.ERROR_LANGUAGE_NOT_SUPPORTED, SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE -> "speech_language"
                        else -> "speech_failed"
                    }
                    finishRecognition(error = message)
                }
                override fun onResults(results: Bundle?) {
                    if (!current()) return
                    val control = invoke.getArgs().optBoolean("control", false)
                    val candidates = results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
                    val index = candidates?.indexOfFirst { it.isNotBlank() } ?: -1
                    // A draft can keep the last partial. A device command must
                    // have an actual final hypothesis from this recognition.
                    val text = candidates?.getOrNull(index) ?: if (control) "" else partialText
                    val confidence = if (control) results?.getFloatArray(SpeechRecognizer.CONFIDENCE_SCORES)
                        ?.getOrNull(index)?.takeIf { it in 0f..1f } else null
                    finishRecognition(text, confidence = confidence)
                }
                override fun onPartialResults(partialResults: Bundle?) { if (current()) {
                    partialResults?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull { it.isNotBlank() }?.takeIf { it != partialText }?.let {
                        waitingForSpeech = false
                        partialText = it
                        progress?.send("text", it)
                    }
                    armRecognitionTimeout()
                } }
                override fun onEvent(eventType: Int, params: Bundle?) {}
            })
            session.startListening(Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
                .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
                .putExtra(RecognizerIntent.EXTRA_LANGUAGE, language(invoke.getArgs()))
                .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true))
            armRecognitionTimeout()
        } catch (error: Exception) { finishRecognition(error = "speech_failed") }
    }
    private fun armRecognitionTimeout() { main.removeCallbacks(recognitionTimeout); main.postDelayed(recognitionTimeout, 15_000) }
    private fun finishRecognition(text: String = "", error: String? = null, confidence: Float? = null) {
        val pending = listening; listening = null
        main.removeCallbacks(recognitionTimeout)
        recognizer?.cancel(); recognizer?.destroy(); recognizer = null
        val failure = error ?: if (text.isBlank()) "speech_no_match" else null
        if (failure == null) pending?.resolve(JSObject().apply {
            put("text", text)
            confidence?.let { put("confidence", it.toDouble()) }
        }) else pending?.reject(failure)
    }
    fun finishListening() = activity.runOnUiThread { if (recorder.active) recorder.finish() else recognizer?.stopListening() }
    fun cancelListening() = activity.runOnUiThread { recorder.cancel(); finishRecognition(error = "speech_cancelled") }

    fun speak(invoke: Invoke) = activity.runOnUiThread {
        recorder.cancel()
        finishRecognition(error = "speech_cancelled")
        stopSpeech()
        speaking = invoke
        speechRequestedAt = SystemClock.elapsedRealtime()
        playbackStartMs = null
        val requestId = UUID.randomUUID().toString(); speechId = requestId
        if (ready) play(invoke, requestId)
        else if (tts == null) {
            val generation = ++engineGeneration
            val timeout = Runnable {
                if (generation == engineGeneration) { finishSpeech("speech_timeout"); resetEngine() }
            }
            initTimeout = timeout; main.postDelayed(timeout, 15_000)
            try {
                tts = TextToSpeech(activity) { result ->
                    main.post {
                        if (generation != engineGeneration) return@post
                        main.removeCallbacks(timeout); initTimeout = null
                        ready = result == TextToSpeech.SUCCESS
                        if (!ready) { finishSpeech("speech_unavailable"); resetEngine() }
                        else speaking?.let { play(it, speechId) }
                    }
                }
            } catch (_: Exception) { finishSpeech("speech_unavailable"); resetEngine() }
        }
    }

    private fun play(invoke: Invoke, requestId: String) {
        try { startReading(invoke, requestId) }
        catch (_: Exception) { finishSpeech("speech_failed"); resetEngine() }
    }

    private fun startReading(invoke: Invoke, requestId: String) {
        val engine = tts ?: run { ready = false; finishSpeech("speech_unavailable"); return }
        val text = invoke.getArgs().getString("text", "").orEmpty()
        val locale = Locale.forLanguageTag(language(invoke.getArgs()))
        if (engine.setLanguage(locale) < TextToSpeech.LANG_AVAILABLE) { finishSpeech("speech_language"); return }
        // Submit one phrase at a time. Large batches block the UI thread on
        // Binder and leave no way to detect a stalled or disconnected engine.
        val size = minOf(240, TextToSpeech.getMaxSpeechInputLength() - 1)
        var offset = 0
        var currentId = ""
        var durationBudget = 0L
        fun next() {
            if (offset == text.length) { finishSpeech(); return }
            var end = minOf(text.length, offset + size)
            if (end < text.length) {
                val split = text.lastIndexOfAny(charArrayOf('。','！','？','.','!','?','\n',' '), end - 1)
                if (split >= offset + size / 2) end = split + 1
                if (text[end - 1].isHighSurrogate()) end--
            }
            val phrase = text.substring(offset, end)
            currentId = "$requestId:$offset"
            offset = end
            durationBudget = 15_000L + phrase.length * 650L
            expectProgress(15_000)
            val accepted = runCatching { engine.speak(phrase, TextToSpeech.QUEUE_ADD, null, currentId) }
            if (accepted.getOrNull() != TextToSpeech.SUCCESS) {
                finishSpeech("speech_failed")
                resetEngine()
            }
        }
        engine.setOnUtteranceProgressListener(object : UtteranceProgressListener() {
            private fun current(id: String?, action: () -> Unit) {
                main.post { if (speechId == requestId && id == currentId) action() }
            }
            override fun onStart(utteranceId: String?) = current(utteranceId) {
                if (playbackStartMs == null && utteranceId == "$requestId:0") {
                    playbackStartMs = SystemClock.elapsedRealtime() - speechRequestedAt
                }
                expectProgress(durationBudget)
            }
            override fun onRangeStart(utteranceId: String?, start: Int, end: Int, frame: Int) =
                current(utteranceId) { expectProgress(20_000) }
            override fun onDone(utteranceId: String?) = current(utteranceId) { next() }
            override fun onStop(utteranceId: String?, interrupted: Boolean) =
                current(utteranceId) { finishSpeech("speech_interrupted") }
            @Deprecated("Android legacy callback")
            override fun onError(utteranceId: String?) = current(utteranceId) {
                finishSpeech("speech_failed")
                resetEngine()
            }
        })
        next()
    }
    private fun finishSpeech(error: String? = null) {
        main.removeCallbacks(playbackTimeout)
        val pending = speaking; speaking = null; speechId = ""
        runCatching { tts?.setOnUtteranceProgressListener(null) }
        val output = JSObject()
        playbackStartMs?.let { output.put("playbackStartMs", it) }
        playbackStartMs = null
        if (error == null) pending?.resolve(output) else pending?.reject(error)
    }
    fun play(invoke: Invoke) = activity.runOnUiThread { cancelListening(); stopSpeech(); audioPlayer.play(invoke) }
    fun stopSpeech() {
        audioPlayer.stop()
        if (speaking == null) return
        finishSpeech()
        if (ready) runCatching { tts?.stop() } else resetEngine()
    }
    fun stop() = activity.runOnUiThread { recorder.cancel("speech_interrupted"); audioPlayer.stop("speech_interrupted"); finishRecognition(error = "speech_interrupted"); stopSpeech() }
    fun destroy() = activity.runOnUiThread { stop(); recorder.close(); audioPlayer.close(); resetEngine(); main.removeCallbacksAndMessages(null) }
}
