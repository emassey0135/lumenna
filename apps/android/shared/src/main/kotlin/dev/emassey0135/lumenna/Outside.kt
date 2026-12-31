package dev.emassey0135.lumenna

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import androidx.core.net.toUri
import dev.emassey0135.lumenna.app.ShellEvent

/**
 * Opening a block's meeting or its place (`Turn::opening`): in whatever the person has for it, a
 * meeting's own app, the browser, the maps they chose, the phone's dialler. A page that comes back to
 * the app, which a service is signed in to on, is [SignInActivity]'s.
 */
object Outside {
    /** Opens [opening], or says why not where nothing here opens any of its addresses. */
    fun open(context: Context, core: Core, opening: dev.emassey0135.lumenna.app.Opening) {
        val opened = opening.back?.let { SignInActivity.show(context, core, opening, it) } ?: opening.addresses.any { view(context, it) }
        if (opened) return
        core.say(opening.unopened)
        // Nothing is left to wait for.
        if (opening.back != null) core.app.send(ShellEvent.CameBack(null))
    }

    /** Opens [address] with an app of this device's: whether one took it. */
    fun view(context: Context, address: String): Boolean = try {
        context.startActivity(Intent(Intent.ACTION_VIEW, address.toUri()).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        true
    } catch (_: ActivityNotFoundException) {
        false
    } catch (_: SecurityException) {
        // An app that says it opens these and lets no other app ask it to.
        false
    }
}
