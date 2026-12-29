package com.nexa.mobile

import android.media.AudioAttributes
import android.media.MediaDataSource
import android.media.MediaPlayer
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Base64
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import java.util.concurrent.Executors

/** Native playback, with no audio, credentials or temporary files in the WebView. */
class PhoneAudioPlayer {
    private val main = Handler(Looper.getMainLooper())
    private val decoder = Executors.newSingleThreadExecutor()
    private var player: MediaPlayer? = null
    private var pending: Invoke? = null
    private var position = 0
    private var requestedAt = 0L
    private var playbackStartMs: Long? = null
    private val sampleStart = Runnable {
        // Read the media clock once, after the output buffer has started.
        // Engines without a progressing clock leave this sample absent.
        val played = runCatching { player?.currentPosition }.getOrNull() ?: return@Runnable
        val elapsed = SystemClock.elapsedRealtime() - requestedAt
        if (played > 0 && played <= elapsed) playbackStartMs = elapsed - played
    }
    private val watchdog = object : Runnable {
        override fun run() {
            if (pending == null) return
            val next = runCatching { player?.currentPosition }.getOrNull()
            if (next == null || next <= position) { stop("speech_timeout"); return }
            position = next
            main.postDelayed(this, 15_000)
        }
    }

    fun play(invoke: Invoke) {
        stop()
        pending = invoke
        requestedAt = SystemClock.elapsedRealtime()
        main.postDelayed(watchdog, 15_000)
        val encoded = invoke.getArgs().getString("audioBase64", "").orEmpty()
        if (encoded.length > 12 * 1024 * 1024) { stop("speech_failed"); return }
        decoder.execute {
            val bytes = runCatching { Base64.decode(encoded, Base64.DEFAULT) }.getOrNull()
            main.post {
                if (pending !== invoke) bytes?.fill(0)
                else if (bytes == null || bytes.isEmpty() || bytes.size > 8 * 1024 * 1024) stop("speech_failed")
                else prepare(bytes)
            }
        }
    }

    private fun prepare(bytes: ByteArray) {
        try {
            val session = MediaPlayer(); player = session
            session.setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
            session.setDataSource(object : MediaDataSource() {
                override fun getSize() = bytes.size.toLong()
                override fun readAt(position: Long, buffer: ByteArray, offset: Int, size: Int): Int {
                    if (position < 0 || position >= bytes.size) return -1
                    val count = minOf(size, bytes.size - position.toInt())
                    bytes.copyInto(buffer, offset, position.toInt(), position.toInt() + count); return count
                }
                override fun close() { bytes.fill(0) }
            })
            session.setOnPreparedListener {
                if (player !== session) return@setOnPreparedListener
                main.removeCallbacks(watchdog)
                main.postDelayed(watchdog, 15_000)
                try { session.start() } catch (_: IllegalStateException) { stop("speech_failed") }
                if (player === session) main.postDelayed(sampleStart, 180)
            }
            session.setOnCompletionListener { if (player === session) stop() }
            session.setOnErrorListener { _, _, _ -> if (player === session) stop("speech_failed"); true }
            session.prepareAsync()
        } catch (_: Exception) {
            stop("speech_failed")
        }
    }

    fun stop(error: String? = null) {
        main.removeCallbacks(watchdog)
        main.removeCallbacks(sampleStart)
        position = 0
        val invoke = pending; pending = null
        val previous = player; player = null
        runCatching { previous?.release() }
        val output = JSObject()
        playbackStartMs?.let { output.put("playbackStartMs", it) }
        playbackStartMs = null
        if (error == null) invoke?.resolve(output) else invoke?.reject(error)
    }

    fun close() { stop(); decoder.shutdownNow() }
}
