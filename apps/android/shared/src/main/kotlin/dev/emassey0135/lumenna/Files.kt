package dev.emassey0135.lumenna

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import dev.emassey0135.lumenna.app.LumennaError
import dev.emassey0135.lumenna.app.SaveFile
import dev.emassey0135.lumenna.app.SettingsEvent
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.couldNotRead
import dev.emassey0135.lumenna.app.couldNotSave
import java.io.FileNotFoundException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/**
 * The files a person chooses: one the app made, written where they said, and one read in to import
 * or restore. Off the main thread, since a backup can be large and the provider chosen (Drive)
 * slow, and past the screen that asked, so leaving it does not end the writing. One that cannot be
 * written or read is said, in the core's sentence: an export thought saved is the one relied on.
 */
object Files {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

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

    /** Hands the app what [read] gives of the file [name], to import or restore, saying why if it fails. */
    fun import(core: Core, name: String, read: () -> ByteArray) {
        scope.launch {
            val bytes = try {
                read()
            } catch (error: Exception) {
                return@launch core.say(couldNotRead(name, reason(error)))
            }
            core.app.send(ShellEvent.Settings(SettingsEvent.Import(name, bytes)))
        }
    }

    /** Writes [file] to [uri], which Android's own picker gave. */
    fun save(context: Context, core: Core, file: SaveFile, uri: Uri) {
        val resolver = context.applicationContext.contentResolver
        // Emptied first: written over a longer file, the end of that one would be left.
        save(core, file.name) { (resolver.openOutputStream(uri, "wt") ?: throw FileNotFoundException(file.name)).use { it.write(file.bytes) } }
    }

    /** Reads in [uri], which Android's own picker gave. */
    fun import(context: Context, core: Core, uri: Uri) {
        val resolver = context.applicationContext.contentResolver
        scope.launch {
            val name = runCatching {
                resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                    ?.use { if (it.moveToFirst()) it.getString(0) else null }
            }.getOrNull() ?: "import"
            import(core, name) { (resolver.openInputStream(uri) ?: throw FileNotFoundException(name)).use { it.readBytes() } }
        }
    }

    private fun reason(error: Exception): String = error.localizedMessage ?: error.javaClass.simpleName
}
