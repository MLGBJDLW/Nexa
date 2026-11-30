package com.nexa.mobile

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import java.io.File
import java.util.UUID

/** Stage provider streams privately and atomically publish complete files under the owned Inbox. */
internal object PhoneImports {
    fun uris(intent: Intent): List<Uri> = buildSet {
        intent.data?.let { add(it) }
        intent.clipData?.let { clips -> for (i in 0 until clips.itemCount) clips.getItemAt(i).uri?.let { add(it) } }
        @Suppress("DEPRECATION")
        when (intent.action) {
            Intent.ACTION_SEND -> intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)?.let { add(it) }
            Intent.ACTION_SEND_MULTIPLE -> intent.getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM)?.let { addAll(it) }
        }
    }.toList()

    private fun <T> directory(path: String, use: (String) -> T): T {
        val fd = Os.open(path, OsConstants.O_RDONLY or OsConstants.O_NONBLOCK or OsConstants.O_NOFOLLOW, 0)
        try {
            require(OsConstants.S_ISDIR(Os.fstat(fd).st_mode)) { "Choose a workspace directory." }
            return ParcelFileDescriptor.dup(fd).use { use("/proc/self/fd/${it.fd}") }
        } finally { Os.close(fd) }
    }

    fun copy(context: Context, root: String, sources: List<Uri>): List<String> = directory(root) { workspace ->
        val inbox = "$workspace/Inbox"
        try { Os.mkdir(inbox, 448) } catch (e: ErrnoException) { if (e.errno != OsConstants.EEXIST) throw e }
        directory(inbox) { owned ->
            val resolver = context.contentResolver
            val published = mutableListOf<String>()
            try {
                for (uri in sources) {
                    require(uri.scheme == "content" && uri.authority?.substringAfterLast('@') != context.packageName + ".fileprovider") { "Choose a shared document." }
                    require(context.checkUriPermission(uri, android.os.Process.myPid(), android.os.Process.myUid(), Intent.FLAG_GRANT_READ_URI_PERMISSION) == android.content.pm.PackageManager.PERMISSION_GRANTED) { "Choose a shared document." }
                    val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
                        if (it.moveToFirst()) it.getString(0) else null
                    }.orEmpty().substringAfterLast('/').substringAfterLast('\\').filter { it >= ' ' }.trim().take(90)
                        .takeUnless { it.isBlank() || it == "." || it == ".." } ?: "Document"
                    val temp = File.createTempFile("document-", ".part", context.cacheDir)
                    try {
                        resolver.openInputStream(uri)?.use { input -> temp.outputStream().use { output ->
                            val buffer = ByteArray(65536)
                            var total = 0L
                            while (true) {
                                val count = input.read(buffer)
                                if (count < 0) break
                                total += count
                                require(total <= 128L * 1024 * 1024) { "This document exceeds the 128 MiB import limit." }
                                output.write(buffer, 0, count)
                            }
                        } } ?: error("The document provider could not open this file.")
                        val actual = try { Os.link(temp.path, "$owned/$name"); name } catch (e: ErrnoException) {
                            if (e.errno != OsConstants.EEXIST) throw e
                            val unique = "${UUID.randomUUID()}-$name"
                            Os.link(temp.path, "$owned/$unique"); unique
                        }
                        published.add(actual)
                    } finally { temp.delete() }
                }
                published.map { "Inbox/$it" }
            } catch (error: Exception) {
                for (actual in published) runCatching { Os.remove("$owned/$actual") }
                throw error
            }
        }
    }
}
