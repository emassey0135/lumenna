package dev.emassey0135.lumenna

import android.app.Activity
import android.app.ActivityManager
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.browser.auth.AuthTabIntent
import androidx.browser.customtabs.CustomTabsClient
import androidx.core.net.toUri
import dev.emassey0135.lumenna.app.Opening
import dev.emassey0135.lumenna.app.ShellEvent

/**
 * The page a service is signed in to on (`Opening::back`), in the person's own browser, whose sign-ins it
 * has and Lumenna sees nothing of. It shows nothing itself, and is a task of its own with the browser's tab
 * over it: whatever brings the app to the front meanwhile (a reminder, the launcher, another app's link)
 * leaves the page as it was, a task away.
 *
 * A browser that knows a sign-in for what it is (Chrome 137) hands the address it came to back with the
 * tab's result. Any other opens it as a link, which comes here by [FromOutsideActivity] and closes the tab.
 */
class SignInActivity : ComponentActivity() {
    private val page = registerForActivityResult(AuthTabIntent.AuthenticateUserResultContract()) { ended(it.resultUri?.toString()) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Made again after Android closed it behind the page, which is still to come back.
        if (savedInstanceState != null) return
        val back = intent.getStringExtra(BACK) ?: return ended(intent.dataString)
        val address = intent.data ?: return finishAndRemoveTask()
        waiting = of(address)
        try {
            AuthTabIntent.Builder().build().launch(page, address, back)
        } catch (_: ActivityNotFoundException) {
            core()?.say(intent.getStringExtra(UNOPENED).orEmpty())
            ended(null)
        }
    }

    /** The window that asked, or the app's first where that has closed since, or Android closed the app. */
    private fun core() = asker?.takeUnless { it.app.closed } ?: (application as CoreHolder).core.getOrNull()

    /** The page came back at [address], or was closed with none: back to the app. */
    private fun ended(address: String?) {
        waiting = null
        core()?.app?.send(ShellEvent.CameBack(address))
        val asking = getSystemService(ActivityManager::class.java).appTasks.firstOrNull { it.number == askedIn }
        asker = null
        askedIn = null
        if (asking != null) asking.moveToFront() else Launching.app(this)?.let(::startActivity)
        finishAndRemoveTask()
    }

    companion object {
        private const val BACK = "back"
        private const val UNOPENED = "unopened"

        /** What tells the sign-in whose page is up from any other. */
        @Volatile
        private var waiting: String? = null

        /** Whose sign-in it is: the window that asked, and its task. */
        private var asker: Core? = null
        private var askedIn: Int? = null

        @Suppress("DEPRECATION")
        private val ActivityManager.AppTask.number: Int?
            get() = runCatching { taskInfo?.let { if (Build.VERSION.SDK_INT >= 29) it.taskId else it.id } }.getOrNull()

        private fun of(address: Uri): String? = if (address.isHierarchical) address.getQueryParameter("state") else null

        /** Shows the page of [opening], which comes back to an address of the scheme [back], in place of any other's: whether anything here opens it. */
        fun show(context: Context, core: Core, opening: Opening, back: String): Boolean {
            asker = core
            askedIn = (context as? Activity)?.taskId
            val address = opening.addresses.firstOrNull() ?: return false
            // A browser with no tabs for other apps has a window of its own, whose closing says nothing:
            // asked for a result, it would say at once that there was none.
            if (CustomTabsClient.getPackageName(context, null) == null) {
                waiting = of(address.toUri())
                return Outside.view(context, address)
            }
            start(context, Intent(context, SignInActivity::class.java).setData(address.toUri()).putExtra(BACK, back).putExtra(UNOPENED, opening.unopened))
            return true
        }

        /** Takes [link] where the page that is up came back to it. Anything can open such a link, and only its own closes a page. */
        fun returned(context: Context, link: String): Boolean {
            val its = (waiting ?: return false) == of(link.toUri())
            if (its) start(context, Intent(context, SignInActivity::class.java).setData(link.toUri()))
            return its
        }

        /** Alone in its task: a page left there goes, and has nothing to say. */
        private fun start(context: Context, intent: Intent) =
            context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION))
    }
}
