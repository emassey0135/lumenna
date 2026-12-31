package dev.emassey0135.lumenna

import android.app.Activity
import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import android.os.Bundle
import androidx.core.content.IntentCompat
import dev.emassey0135.lumenna.app.captureLink

/**
 * What another app hands Lumenna: a link into it (`lumenna_records::links`), something shared,
 * which is made one, or a file, copied while this may read it ([Opened]). It shows nothing itself: the app this is in opens on it, in its own task rather
 * than the other app's, as it opens on any launch.
 */
class FromOutsideActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null) (file(intent)?.let { Opened.keep(this, it) } ?: link(intent))?.let(::open)
        finish()
    }

    private fun open(link: String) {
        val app = packageManager.getLaunchIntentForPackage(packageName)?.component ?: return
        val opens = Launching.intent(app, link)
        // The browser's tab a sign-in was made in is over the app, and has done its work.
        if (SignedIn.returned(link)) opens.addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP)
        startActivity(opens)
    }

    companion object {
        /** The file [intent] opens or shares, if it does. */
        fun file(intent: Intent): Uri? = when (intent.action) {
            Intent.ACTION_VIEW -> intent.data?.takeIf { it.scheme == ContentResolver.SCHEME_CONTENT || it.scheme == ContentResolver.SCHEME_FILE }
            Intent.ACTION_SEND -> IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)
            else -> null
        }

        /** The link [intent] opens or, from the share menu or the menu on selected text, stands for. */
        fun link(intent: Intent): String? = when (intent.action) {
            Intent.ACTION_VIEW -> intent.dataString
            Intent.ACTION_SEND -> captureLink(
                title = (intent.text(Intent.EXTRA_SUBJECT) ?: intent.text(Intent.EXTRA_TITLE)).orEmpty(),
                text = intent.text(Intent.EXTRA_TEXT).orEmpty(),
                address = "",
            )
            Intent.ACTION_PROCESS_TEXT -> captureLink(title = "", text = intent.text(Intent.EXTRA_PROCESS_TEXT).orEmpty(), address = "")
            else -> null
        }

        private fun Intent.text(name: String): String? = getCharSequenceExtra(name)?.toString()
    }
}
