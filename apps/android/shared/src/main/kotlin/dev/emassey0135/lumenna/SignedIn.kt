package dev.emassey0135.lumenna

import android.net.Uri
import androidx.core.net.toUri

/** The sign-in whose page is over the app, where a browser opens the address it came back to as a link. */
object SignedIn {
    /** What tells it from any other, in its page's address and in where that comes back to; none once it has. */
    @Volatile
    var waiting: String? = null

    /** What tells the sign-in of [address] from any other. */
    fun of(address: Uri): String? = if (address.isHierarchical) address.getQueryParameter("state") else null

    /**
     * Whether [link] is where its page came back to, which that page closing after it says nothing more of:
     * asked before what is over the app is closed. Anything can open such a link, and only this one closes it.
     */
    fun returned(link: String): Boolean {
        val its = waiting ?: return false
        return (of(link.toUri()) == its).also { if (it) waiting = null }
    }
}
