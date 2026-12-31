package dev.emassey0135.lumenna

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.ActivityResultLauncher
import androidx.browser.auth.AuthTabIntent
import androidx.browser.customtabs.CustomTabsClient
import androidx.compose.runtime.Composable
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.platform.LocalContext
import androidx.core.net.toUri
import dev.emassey0135.lumenna.app.Opening
import dev.emassey0135.lumenna.app.ShellEvent

/**
 * The page a service is signed in to on (`Opening::back`), over the app in the person's own browser,
 * whose sign-ins it has and Lumenna sees nothing of. A browser that knows a sign-in for what it is
 * (Chrome 137) hands the address it came to back with the tab's result. Any other opens it as a link
 * ([FromOutsideActivity]), which goes to the app as every link does, and its tab closing then says nothing.
 */
class SignInPage(private val context: Context, private val core: Core, private val launcher: ActivityResultLauncher<Intent>, private val shown: MutableState<String?>) {
    /** Shows the page of [opening], which comes back to an address of the scheme [back]. */
    fun show(opening: Opening, back: String) {
        val address = opening.addresses.firstOrNull() ?: return closed(opening)
        shown.value = SignedIn.of(address.toUri())
        SignedIn.waiting = shown.value
        // A browser with no tabs for other apps has a window of its own, which closing says nothing of:
        // asked for a result, it would say at once that there was none.
        if (CustomTabsClient.getPackageName(context, null) == null) {
            if (!Outside.view(context, address)) closed(opening)
            return
        }
        try {
            AuthTabIntent.Builder().build().launch(launcher, address.toUri(), back)
        } catch (_: ActivityNotFoundException) {
            closed(opening)
        }
    }

    private fun closed(opening: Opening) {
        core.say(opening.unopened)
        core.app.send(ShellEvent.CameBack(null))
    }

    companion object {
        /**
         * The tab of the sign-in [shown] closed, with the address it came to where it hands that over. One that
         * came back as a link, or that another was begun after, closes with nothing to say.
         */
        fun ended(core: Core, shown: String?, address: String?) {
            if (address != null || (shown != null && shown == SignedIn.waiting)) core.app.send(ShellEvent.CameBack(address))
        }
    }
}

@Composable
fun rememberSignInPage(core: Core): SignInPage {
    val context = LocalContext.current
    val shown = rememberSaveable { mutableStateOf<String?>(null) }
    val launcher = rememberLauncherForActivityResult(AuthTabIntent.AuthenticateUserResultContract()) {
        SignInPage.ended(core, shown.value, it.resultUri?.toString())
    }
    return remember(context, core, launcher) { SignInPage(context, core, launcher, shown) }
}
