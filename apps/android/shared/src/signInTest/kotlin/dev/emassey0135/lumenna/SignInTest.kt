package dev.emassey0135.lumenna

import android.app.ActivityManager
import android.accessibilityservice.AccessibilityService
import android.content.Intent
import android.graphics.Rect
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.system.Os
import android.view.InputDevice
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.test.platform.app.InstrumentationRegistry
import dev.emassey0135.lumenna.app.ActingOn
import dev.emassey0135.lumenna.app.ActionKind
import dev.emassey0135.lumenna.app.Answer
import dev.emassey0135.lumenna.app.SettingsEvent
import dev.emassey0135.lumenna.app.ShellEvent
import java.net.InetAddress
import java.net.ServerSocket
import java.util.Collections
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test

/**
 * Signing in to a calendar service on its page, over the app in the device's own browser: Chrome is the
 * real one, and the service is this test's, on a port of the device's. In the app itself, since the page
 * comes back to it: run in each app that signs in (the phone's, the Orbit's, the BrailleSense's), whose
 * manifest and first screen are its own.
 */
class SignInTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val service = Service()
    private lateinit var core: Core

    @Before
    fun open() {
        assumeTrue("no browser here", context.packageManager.queryIntentActivities(Intent(Intent.ACTION_VIEW, Uri.parse("https://example.com")).addCategory(Intent.CATEGORY_BROWSABLE), 0).isNotEmpty())
        // The system's own question, which would be over the app.
        if (Build.VERSION.SDK_INT >= 33) instrumentation.uiAutomation.grantRuntimePermission(context.packageName, android.Manifest.permission.POST_NOTIFICATIONS)
        Os.setenv("LUMENNA_TEST_SIGN_IN", "http://127.0.0.1:${service.port}", true)
        core = (context.applicationContext as CoreHolder).core.getOrThrow()
        toTheFront()
        until("the app is in front") { instrumentation.uiAutomation.rootInActiveWindow?.packageName == context.packageName }
    }

    @After
    fun close() {
        // This store is the app's own on this device: it is left as it was.
        if (::core.isInitialized) {
            send(ShellEvent.Undo)
        }
        Os.unsetenv("LUMENNA_TEST_SIGN_IN")
        service.close()
    }

    @Test
    fun googleIsSignedInToInTheBrowsersTabWhichHandsBackWhereItCame() {
        openPage()
        allow()
        until("its calendar is followed") { core.app.view.value!!.sidebar.any { it.title == service.calendar } }
        assertEquals(1, service.asked("/token"))
    }

    /** What a browser with no sign-in of its own does, over the tab it is in: the tab closing is not a no. */
    @Test
    fun aPageThatComesBackAsALinkSignsInTooAndIsClosed() {
        openPage()
        pageIsUp()
        context.startActivity(
            Intent(Intent.ACTION_VIEW, Uri.parse(service.answer())).addCategory(Intent.CATEGORY_BROWSABLE).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
        until("its calendar is followed") { core.app.view.value!!.sidebar.any { it.title == service.calendar } }
        assertEquals(1, service.asked("/token"))
        until("the page has gone") { instrumentation.uiAutomation.rootInActiveWindow?.packageName == context.packageName }
    }

    @Test
    fun anothersLinkAndTheAppBroughtToTheFrontLeaveTheSignInWaiting() {
        // One without has a window of its own, which nothing of the app's is over or under.
        assumeTrue("no browser with tabs for other apps", context.packageManager.queryIntentServices(Intent("android.support.customtabs.action.CustomTabsService"), 0).isNotEmpty())
        openPage()
        pageIsUp()
        context.startActivity(
            Intent(Intent.ACTION_VIEW, Uri.parse("dev.emassey0135.lumenna:/signed-in?state=another&code=theirs")).addCategory(Intent.CATEGORY_BROWSABLE).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
        until("the app is over it") { instrumentation.uiAutomation.rootInActiveWindow?.packageName == context.packageName }
        toTheFront()
        Thread.sleep(1_000)
        // Its page is still there, in Recents: the task it was left as.
        val pages = context.getSystemService(ActivityManager::class.java).appTasks.filter { it.taskInfo?.baseIntent?.component?.className == SignInActivity::class.java.name }
        assertEquals(1, pages.size)
        pages.single().moveToFront()
        allow()
        until("its calendar is followed") { core.app.view.value!!.sidebar.any { it.title == service.calendar } }
    }

    @Test
    fun aPageClosedSignsInToNothingAndSaysNothing() {
        openPage()
        pageIsUp()
        // A browser with no tabs has more to go back through than one.
        until("the app is back") {
            instrumentation.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK)
            Thread.sleep(2_000)
            instrumentation.uiAutomation.rootInActiveWindow?.packageName == context.packageName
        }
        assertEquals(0, service.asked("/token"))
        assertNull(core.app.view.value!!.asking)
        // And another may begin.
        openPage()
        allow()
        until("its calendar is followed") { core.app.view.value!!.sidebar.any { it.title == service.calendar } }
    }

    private fun toTheFront() = context.startActivity(context.packageManager.getLaunchIntentForPackage(context.packageName)!!)

    private fun send(event: ShellEvent) = instrumentation.runOnMainSync { core.app.send(event) }

    /** Asks to sign in to Google, as far as its page. */
    private fun openPage() {
        // Afresh: a button of the page as it was before is refused.
        send(ShellEvent.Settings(SettingsEvent.Close))
        until("they are closed") { core.app.view.value?.let { it.settings == null } == true }
        send(ShellEvent.Settings(SettingsEvent.Open))
        fun offered() = core.app.view.value?.settings?.pages?.firstOrNull { it.id == "accounts" }?.offered?.firstOrNull { it.kind == ActionKind.SIGN_IN }
        until("it is offered") { offered() != null }
        send(ShellEvent.ActOn(ActingOn.Settings, offered()!!))
        until("it asks which") { core.app.view.value!!.asking != null }
        val which = core.app.view.value!!.asking!!.number
        send(ShellEvent.Answer(Answer.Picked("google", null)))
        until("it says what comes") { core.app.view.value!!.asking?.number.let { it != null && it != which } }
        send(ShellEvent.Answer(Answer.Yes))
    }

    /** Waits on [holds], and not for the app to be still: a sign-in under way is work it has yet to finish. */
    private fun until(what: String, holds: () -> Boolean) {
        val end = System.currentTimeMillis() + 60_000
        while (System.currentTimeMillis() < end) {
            var done = false
            if (what.startsWith("the ")) done = holds() else instrumentation.runOnMainSync { done = holds() }
            if (done) return
            Thread.sleep(100)
        }
        assertTrue("$what; shown: ${shown()}", false)
    }

    private fun said(node: AccessibilityNodeInfo) = (node.text ?: node.contentDescription)?.toString()

    /** Everything in [node]: a page's is not found by its text. */
    private fun within(node: AccessibilityNodeInfo): List<AccessibilityNodeInfo> =
        listOf(node) + (0 until node.childCount).flatMap { at -> node.getChild(at)?.let(::within).orEmpty() }

    private fun shown() = instrumentation.uiAutomation.rootInActiveWindow?.let(::within).orEmpty().mapNotNull(::said)

    /**
     * Waits for the service's page, past what Chrome says the first time it runs. By the address the browser
     * shows over it: what is in a page Chrome does not always say to a test, however long it waits.
     */
    private fun pageIsUp() = until("the page is up") {
        val root = instrumentation.uiAutomation.rootInActiveWindow
        val there = root?.takeIf { it.packageName != context.packageName }?.let(::within).orEmpty()
        there.firstOrNull { said(it) in FIRST_RUN }?.let { touch(Rect().also(it::getBoundsInScreen)) }
        there.any { "127.0.0.1:${service.port}" in said(it).orEmpty() }
    }

    /** Presses the page's button, which is all of the page: Chrome takes a press only once it has drawn it. */
    private fun allow() {
        pageIsUp()
        val before = service.asked("/allowed")
        until("the page is pressed") {
            val root = instrumentation.uiAutomation.rootInActiveWindow
            if (root != null && root.packageName != context.packageName) touch(Rect().also(root::getBoundsInScreen))
            Thread.sleep(1_000)
            service.asked("/allowed") > before
        }
    }

    /** Touched: Chrome takes no press of a page's from what is not a screen reader the person turned on. */
    private fun touch(at: Rect) {
        val down = SystemClock.uptimeMillis()
        for (action in listOf(MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP)) {
            val event = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, at.exactCenterX(), at.exactCenterY(), 0)
            event.source = InputDevice.SOURCE_TOUCHSCREEN
            instrumentation.uiAutomation.injectInputEvent(event, true)
        }
    }

    private companion object {
        /** The buttons that go on without an account from Chrome's first run, of one version or another. */
        val FIRST_RUN = listOf("Stay signed out", "Use without an account", "No thanks", "Got it", "More")
    }

    /** A service that signs anybody in who presses Allow, and has one calendar with nothing in it. */
    private class Service {
        val calendar = "Test ${System.nanoTime()}"
        private val socket = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
        private val requests = Collections.synchronizedList(mutableListOf<Uri>())
        val port = socket.localPort

        init {
            Thread {
                while (true) {
                    val connection = runCatching { socket.accept() }.getOrNull() ?: break
                    Thread {
                        runCatching {
                            connection.use {
                                val target = it.getInputStream().bufferedReader().readLine()?.split(' ')?.getOrNull(1) ?: return@use
                                val asked = Uri.parse("http://127.0.0.1$target")
                                requests += asked
                                val (kind, body) = page(asked)
                                val status = if (asked.path == "/allowed") "302 Found\r\nLocation: ${answer()}" else "200 OK"
                                it.getOutputStream().write("HTTP/1.1 $status\r\nContent-Type: $kind\r\nContent-Length: ${body.toByteArray().size}\r\nConnection: close\r\n\r\n$body".toByteArray())
                                it.getOutputStream().flush()
                                // Closed with what was sent unread, it would be cut off.
                                it.shutdownOutput()
                                while (it.getInputStream().read() >= 0) Unit
                            }
                        }
                    }.start()
                }
            }.start()
        }

        fun close() = socket.close()

        fun asked(path: String) = synchronized(requests) { requests.count { it.path == path } }

        /** Where the page asked for last comes back to, allowed. */
        fun answer(): String {
            val asked = synchronized(requests) { requests.last { it.path == "/authorize" } }
            return "${asked.getQueryParameter("redirect_uri")}?state=${asked.getQueryParameter("state")}&code=c"
        }

        private fun page(asked: Uri): Pair<String, String> = when (asked.path) {
            "/authorize" -> "text/html; charset=utf-8" to
                "<!DOCTYPE html><title>Sign in</title><h1>May Lumenna see your calendars?</h1><form method=\"post\" action=\"/allowed\"><button style=\"position:fixed;left:0;top:8em;width:100%;height:80%\">Allow</button></form>"
            "/token" -> "application/json" to "{\"access_token\": \"a\", \"refresh_token\": \"r\", \"expires_in\": 3600}"
            "/users/me/calendarList" -> "application/json" to
                "{\"items\": [{\"id\": \"$calendar\", \"summary\": \"$calendar\", \"primary\": true, \"selected\": true, \"accessRole\": \"owner\", \"timeZone\": \"UTC\"}]}"
            else -> "application/json" to "{\"items\": []}"
        }
    }
}
