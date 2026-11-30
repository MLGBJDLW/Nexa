package com.nexa.mobile

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import java.io.File

/** Copy user-granted streams into the private directory owned by this import request. */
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

    fun stage(context: Context, directory: File, sources: List<Uri>): org.json.JSONArray {
        val resolver = context.contentResolver
        // Publication needs a second copy while the staged batch is still on disk.
        val available = directory.usableSpace / 2
        var staged = 0L
        val buffer = ByteArray(65536)
        return org.json.JSONArray().apply {
            for (uri in sources) {
                require(uri.scheme == "content" && uri.authority?.substringAfterLast('@') != context.packageName + ".fileprovider") {
                    "Choose a shared document."
                }
                require(context.checkUriPermission(uri, android.os.Process.myPid(), android.os.Process.myUid(),
                    Intent.FLAG_GRANT_READ_URI_PERMISSION) == android.content.pm.PackageManager.PERMISSION_GRANTED) {
                    "Choose a shared document."
                }
                val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
                    if (it.moveToFirst()) it.getString(0) else null
                }?.takeIf { it.isNotBlank() } ?: "Document"
                val file = File.createTempFile("document-", ".part", directory)
                resolver.openInputStream(uri)?.use { input ->
                    file.outputStream().use { output ->
                        while (true) {
                            val count = input.read(buffer)
                            if (count < 0) break
                            staged += count
                            require(staged <= available) { "Not enough phone storage to import these files." }
                            output.write(buffer, 0, count)
                        }
                    }
                } ?: error("The document provider could not open this file.")
                put(org.json.JSONObject().put("name", name).put("file", file.name))
            }
        }
    }
}
