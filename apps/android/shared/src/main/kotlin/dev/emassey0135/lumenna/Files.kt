package dev.emassey0135.lumenna

import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import dev.emassey0135.lumenna.app.LumennaError
import dev.emassey0135.lumenna.app.SaveFile
import dev.emassey0135.lumenna.app.SettingsEvent
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.couldNotRead
import dev.emassey0135.lumenna.app.couldNotSave
import dev.emassey0135.lumenna.app.readFile
import dev.emassey0135.lumenna.app.saveFile
import java.io.File
import java.io.FileNotFoundException
import java.io.InputStream
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * The files a person chooses: one the app made, written where they said, and one read in to import
 * or restore. Off the main thread, since a backup can be large and the provider chosen (Drive)
 * slow, and past the screen that asked, so leaving it does not end the writing. One that cannot be
 * written or read is said, in the core's sentence: an export thought saved is the one relied on.
 */
object Files {
    internal val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /** Runs [write], which writes [name], saying why if it fails. */
    fun save(core: Core, name: String, write: () -> Unit) {
        scope.launch {
            try {
                write()
            } catch (error: LumennaError) {
                // The core wrote it, and says so whole.
                core.say(error.sentence)
            } catch (error: Exception) {
                core.say(couldNotSave(name, reason(error)))
            }
        }
    }

    /**
     * Keeps [file] in the app's own storage while the person chooses where it goes, and answers the
     * name it is kept by, for a screen to save with its state: Android may close the screens, or the
     * whole app, behind its picker. Null, and said why, where it cannot be kept. One whose picker
     * never answered goes a day later.
     */
    suspend fun stage(context: Context, core: Core, file: SaveFile): String? = withContext(Dispatchers.IO) {
        try {
            val all = staging(context)
            val yesterday = System.currentTimeMillis() - 24 * 60 * 60 * 1000
            all.listFiles().orEmpty().filter { it.lastModified() < yesterday }.forEach { it.deleteRecursively() }
            val kept = UUID.randomUUID().toString()
            saveFile(File(all, kept).apply { mkdirs() }.resolve(file.name).path, file.bytes)
            kept
        } catch (error: LumennaError) {
            core.say(error.sentence)
            null
        }
    }

    /** The name of the file kept as [kept], as the app gave it; null once it is gone. */
    fun stagedName(context: Context, kept: String): String? = staged(context, kept)?.name

    /** Writes the file kept as [kept] by [write], saying why if it fails, and keeps it no longer. */
    fun saveStaged(context: Context, core: Core, kept: String, write: (ByteArray) -> Unit) {
        val file = staged(context, kept) ?: return
        save(core, file.name) {
            try {
                write(file.readBytes())
            } finally {
                unstage(context, kept)
            }
        }
    }

    /** Writes the file kept as [kept] to [uri], which Android's own picker gave. */
    fun saveStaged(context: Context, core: Core, kept: String, uri: Uri) {
        val resolver = context.applicationContext.contentResolver
        // Emptied first: written over a longer file, the end of that one would be left.
        saveStaged(context, core, kept) { bytes -> (resolver.openOutputStream(uri, "wt") ?: throw FileNotFoundException(uri.toString())).use { it.write(bytes) } }
    }

    /** Keeps the file no longer: the person chose nowhere for it. */
    fun unstage(context: Context, kept: String) {
        File(staging(context), kept).deleteRecursively()
    }

    private fun staging(context: Context) = File(context.noBackupFilesDir, "to-save")

    /** The file kept as [kept], to give to another app. */
    fun stagedFile(context: Context, kept: String): File? = staged(context, kept)

    private fun staged(context: Context, kept: String): File? = File(staging(context), kept).listFiles()?.firstOrNull()

    /**
     * Hands the app the file [name] that [open] reads, to import or restore, saying why if it fails. By
     * way of a copy of the app's own, which the core reads: it knows what is too big to be of any use.
     */
    fun import(context: Context, core: Core, name: String, open: () -> InputStream) {
        scope.launch {
            val folder = File(context.cacheDir, "read/${UUID.randomUUID()}")
            val bytes = try {
                val copy = File(folder.apply { mkdirs() }, plain(name))
                open().use { from -> copy.outputStream().use { from.copyTo(it) } }
                readFile(copy.path)
            } catch (error: LumennaError) {
                return@launch core.say(error.sentence)
            } catch (error: Exception) {
                return@launch core.say(couldNotRead(name, reason(error)))
            } finally {
                folder.deleteRecursively()
            }
            core.app.send(ShellEvent.Settings(SettingsEvent.Import(name, bytes)))
        }
    }

    /** [name] as a file of the app's own may be called. */
    fun plain(name: String): String = name.replace('/', '_').trimStart('.').ifEmpty { "file" }

    /** What the app that has [uri] calls it, if it says. */
    fun nameOf(resolver: ContentResolver, uri: Uri): String? = runCatching {
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null }
    }.getOrNull()

    /** Reads in [uri], which Android's own picker gave. */
    fun import(context: Context, core: Core, uri: Uri) {
        val resolver = context.applicationContext.contentResolver
        scope.launch {
            val name = nameOf(resolver, uri) ?: "import"
            import(context.applicationContext, core, name) { resolver.openInputStream(uri) ?: throw FileNotFoundException(name) }
        }
    }

    private fun reason(error: Exception): String = error.localizedMessage ?: error.javaClass.simpleName
}
