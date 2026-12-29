package dev.emassey0135.lumenna.wear

import android.content.Context
import android.content.Intent
import androidx.core.net.toUri
import androidx.wear.remote.interactions.RemoteActivityHelper
import dev.emassey0135.lumenna.Core
import dev.emassey0135.lumenna.Outside
import dev.emassey0135.lumenna.app.Opening
import dev.emassey0135.lumenna.appWords

/**
 * Opens a block's meeting or its place from a watch: a map or a number to call in the watch's own
 * app where it has one, and a web address on the phone it is paired with, as Wear OS asks of an app,
 * a watch having no browser. Says where it went, or why it went nowhere.
 */
fun openFromWatch(context: Context, core: Core, opening: Opening) {
    val (web, own) = opening.addresses.partition { it.startsWith("http://") || it.startsWith("https://") }
    if (own.any { Outside.view(context, it) }) return
    val address = web.firstOrNull() ?: return core.say(opening.unopened)
    val sent = RemoteActivityHelper(context).startRemoteActivity(
        Intent(Intent.ACTION_VIEW, address.toUri()).addCategory(Intent.CATEGORY_BROWSABLE),
    )
    // Answered once the phone has it; with none in reach, it fails.
    sent.addListener({
        core.say(if (runCatching { sent.get() }.isSuccess) appWords.onThePhone else opening.unopened)
    }, context.mainExecutor)
}
