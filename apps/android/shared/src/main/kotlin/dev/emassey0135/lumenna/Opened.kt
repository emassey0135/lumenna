package dev.emassey0135.lumenna

import android.content.Context
import android.net.Uri
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.couldNotRead
import java.io.File

/**
 * A file another app opened Lumenna with. Only what it was given to may read it, and only for as long
 * as that is open, so it is copied where the app itself finds it, and is gone once the app has it.
 */
object Opened {
    private const val LAUNCH = "file:"

    private fun folder(context: Context) = File(context.cacheDir, "opened")

    /** Copies what [uri] names, and says the launch that opens it. */
    fun keep(context: Context, uri: Uri): String {
        val name = (Files.nameOf(context.contentResolver, uri) ?: uri.lastPathSegment.orEmpty()).replace('/', '_').trimStart('.').ifEmpty { "event.ics" }
        // One that cannot be read is not there as the app looks for it, which says so.
        runCatching {
            folder(context).mkdirs()
            context.contentResolver.openInputStream(uri)!!.use { from -> File(folder(context), name).outputStream().use { from.copyTo(it) } }
        }.onFailure { File(folder(context), name).delete() }
        return LAUNCH + name
    }

    /** Sends the app [launch] ([send]): the file it names, read, or a launch of the core's as it is. */
    fun launch(context: Context, core: Core, launch: String, send: (ShellEvent) -> Unit = core.app::send) {
        val name = launch.removePrefix(LAUNCH).takeIf { it != launch && '/' !in it } ?: return send(ShellEvent.Launch(launch))
        val file = File(folder(context), name)
        val bytes = runCatching { file.readBytes() }.getOrElse { return core.say(couldNotRead(name, "")) }
        file.delete()
        send(ShellEvent.OpenFile(name, bytes))
    }
}
