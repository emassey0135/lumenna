package dev.emassey0135.lumenna

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import dev.emassey0135.lumenna.app.captureLink

/**
 * What another app hands Lumenna: a link into it (`lumenna_records::links`), or something shared,
 * which is made one. It shows nothing itself: the app this is in opens on it, in its own task rather
 * than the other app's, as it opens on any launch.
 */
class FromOutsideActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null) link(intent)?.let(::open)
        finish()
    }

    private fun open(link: String) {
        val app = packageManager.getLaunchIntentForPackage(packageName)?.component ?: return
        startActivity(Launching.intent(app, link))
    }

    companion object {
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
