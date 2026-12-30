package dev.emassey0135.lumenna

import android.content.Context
import android.net.Uri
import dev.emassey0135.lumenna.app.LumennaError
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.couldNotRead
import dev.emassey0135.lumenna.app.readFile
import java.io.File
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * A file another app opened Lumenna with. Only what it was given to may read it, and only for as long
 * as that is open, so it is opened then, copied where the app itself finds it off the main thread,
 * since who has it may be slow (Drive), and gone once the app has it.
 */
object Opened {
    private const val LAUNCH = "file:"

    /** Each still being copied, by its name. */
    private val copying = ConcurrentHashMap<String, Job>()

    private fun folder(context: Context) = File(context.cacheDir, "opened")

    /** Copies what [uri] names, and says the launch that opens it. */
    fun keep(context: Context, uri: Uri): String {
        val name = Files.plain(Files.nameOf(context.contentResolver, uri) ?: uri.lastPathSegment.orEmpty())
        val file = File(folder(context), name)
        val opened = runCatching { context.contentResolver.openInputStream(uri) }.getOrNull()
        copying[name] = Files.scope.launch {
            // One that cannot be read is not there as the app looks for it, which says so.
            runCatching {
                file.delete()
                file.parentFile?.mkdirs()
                opened!!.use { from -> file.outputStream().use { from.copyTo(it) } }
            }.onFailure { file.delete() }
        }
        return LAUNCH + name
    }

    /** Sends the app [launch] ([send]): the file it names, read, or a launch of the core's as it is. */
    fun launch(context: Context, core: Core, launch: String, send: (ShellEvent) -> Unit = core.app::send) {
        val name = launch.removePrefix(LAUNCH).takeIf { it != launch && '/' !in it } ?: return send(ShellEvent.Launch(launch))
        val file = File(folder(context), name)
        Files.scope.launch {
            copying.remove(name)?.join()
            if (!file.exists()) return@launch core.say(couldNotRead(name, ""))
            val bytes = try {
                readFile(file.path)
            } catch (error: LumennaError) {
                return@launch core.say(error.sentence)
            } finally {
                file.delete()
            }
            withContext(Dispatchers.Main) { send(ShellEvent.OpenFile(name, bytes)) }
        }
    }
}
