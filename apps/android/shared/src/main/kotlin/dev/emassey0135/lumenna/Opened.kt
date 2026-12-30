package dev.emassey0135.lumenna

import android.content.Context
import android.net.Uri
import dev.emassey0135.lumenna.app.LumennaError
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.couldNotRead
import dev.emassey0135.lumenna.app.readFile
import java.io.File
import java.util.UUID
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

    /** Each still being copied, by the identifier it was given: two may have one name. */
    private val copying = ConcurrentHashMap<String, Job>()

    private fun folder(context: Context, id: String) = File(context.cacheDir, "opened/$id")

    /** Copies what [uri] names, and says the launch that opens it. */
    fun keep(context: Context, uri: Uri): String {
        val name = Files.plain(Files.nameOf(context.contentResolver, uri) ?: uri.lastPathSegment.orEmpty())
        val id = UUID.randomUUID().toString()
        val file = File(folder(context, id), name)
        val opened = runCatching { context.contentResolver.openInputStream(uri) }.getOrNull()
        copying[id] = Files.scope.launch {
            // One that cannot be read is not there as the app looks for it, which says so.
            runCatching {
                file.parentFile?.mkdirs()
                opened!!.use { from -> file.outputStream().use { from.copyTo(it) } }
            }.onFailure { file.parentFile?.deleteRecursively() }
        }
        return "$LAUNCH$id/$name"
    }

    /** Sends the app [launch] ([send]): the file it names, read, or a launch of the core's as it is. */
    fun launch(context: Context, core: Core, launch: String, send: (ShellEvent) -> Unit = core.app::send) {
        if (!launch.startsWith(LAUNCH)) return send(ShellEvent.Launch(launch))
        // Another app may hand over any launch: one that names no file kept here is nobody's.
        val (id, name) = launch.removePrefix(LAUNCH).split('/').takeIf { it.size == 2 && runCatching { UUID.fromString(it[0]) }.isSuccess } ?: return
        val folder = folder(context, id)
        val file = File(folder, Files.plain(name))
        Files.scope.launch {
            copying.remove(id)?.join()
            if (!file.exists()) return@launch core.say(couldNotRead(name, ""))
            val bytes = try {
                readFile(file.path)
            } catch (error: LumennaError) {
                return@launch core.say(error.sentence)
            } finally {
                folder.deleteRecursively()
            }
            withContext(Dispatchers.Main) { send(ShellEvent.OpenFile(name, bytes)) }
        }
    }
}
