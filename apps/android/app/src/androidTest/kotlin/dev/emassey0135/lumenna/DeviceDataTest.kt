package dev.emassey0135.lumenna

import android.Manifest
import android.content.ContentProviderOperation
import android.content.ContentUris
import android.content.ContentValues
import android.net.Uri
import android.provider.CalendarContract
import android.provider.CalendarContract.Calendars
import android.provider.CalendarContract.Events
import android.provider.ContactsContract
import android.provider.ContactsContract.CommonDataKinds.Event
import android.provider.ContactsContract.CommonDataKinds.StructuredName
import androidx.test.filters.SdkSuppress
import androidx.test.platform.app.InstrumentationRegistry
import dev.emassey0135.lumenna.app.ActingOn
import dev.emassey0135.lumenna.app.Answer
import dev.emassey0135.lumenna.app.SettingsEvent
import dev.emassey0135.lumenna.app.ShellEvent
import dev.emassey0135.lumenna.app.YearlyDay
import java.io.File
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** This device's own calendars and contacts, as Android really has them: made here, read, and followed. */
@SdkSuppress(minSdkVersion = 29)
class DeviceDataTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val zone = ZoneId.of("Europe/London")
    private val calendars = synced(Calendars.CONTENT_URI)

    /** [at] as an account's own sync writes to it: Android expands a repeating event with days apart only where it has a name there. */
    private fun synced(at: Uri): Uri = at.buildUpon()
        .appendQueryParameter(CalendarContract.CALLER_IS_SYNCADAPTER, "true")
        .appendQueryParameter(Calendars.ACCOUNT_NAME, "lumenna-test")
        .appendQueryParameter(Calendars.ACCOUNT_TYPE, CalendarContract.ACCOUNT_TYPE_LOCAL).build()

    private fun <T> asShell(what: () -> T): T {
        instrumentation.uiAutomation.adoptShellPermissionIdentity()
        return try { what() } finally { instrumentation.uiAutomation.dropShellPermissionIdentity() }
    }

    @Before
    fun allowed() {
        for (permission in listOf(Manifest.permission.READ_CALENDAR, Manifest.permission.READ_CONTACTS)) {
            instrumentation.uiAutomation.grantRuntimePermission(context.packageName, permission)
        }
    }

    @After
    fun cleared() = asShell<Unit> {
        context.contentResolver.delete(calendars, "${Calendars.ACCOUNT_NAME} = ?", arrayOf("lumenna-test"))
        context.contentResolver.delete(ContactsContract.RawContacts.CONTENT_URI, "${ContactsContract.RawContacts.ACCOUNT_NAME} = ?", arrayOf("lumenna-test"))
    }

    private fun insert(at: Uri, vararg given: Pair<String, Any?>): Long {
        val values = ContentValues()
        for ((name, value) in given) when (value) {
            is Int -> values.put(name, value)
            is Long -> values.put(name, value)
            else -> values.put(name, value as String?)
        }
        return ContentUris.parseId(context.contentResolver.insert(at, values)!!)
    }

    private fun nine(day: LocalDate) = day.atTime(9, 0).atZone(zone).toInstant().toEpochMilli()

    @Test
    fun calendarsHereAreFollowedEachEventOnTheDaysAndroidHasItOn() {
        val today = LocalDate.now()
        asShell {
            val work = insert(
                calendars, Calendars.ACCOUNT_NAME to "lumenna-test", Calendars.ACCOUNT_TYPE to CalendarContract.ACCOUNT_TYPE_LOCAL,
                Calendars.NAME to "work", Calendars.CALENDAR_DISPLAY_NAME to "Lumenna Work", Calendars.CALENDAR_COLOR to 0xFFFF0000.toInt(),
                Calendars.CALENDAR_ACCESS_LEVEL to Calendars.CAL_ACCESS_OWNER, Calendars.OWNER_ACCOUNT to "lumenna-test", Calendars.SYNC_EVENTS to 1,
            )
            val standup = insert(
                synced(Events.CONTENT_URI), "_sync_id" to "standup", Events.CALENDAR_ID to work, Events.TITLE to "Standup", Events.EVENT_TIMEZONE to zone.id,
                Events.DTSTART to nine(today.minusDays(14)), Events.DURATION to "PT30M", Events.RRULE to "FREQ=WEEKLY",
            )
            val day = synced(Events.CONTENT_EXCEPTION_URI).buildUpon().appendPath(standup.toString()).build()
            // Not next week, and a day later the week after.
            insert(day, Events.ORIGINAL_INSTANCE_TIME to nine(today.plusDays(7)), Events.STATUS to Events.STATUS_CANCELED)
            insert(day, Events.ORIGINAL_INSTANCE_TIME to nine(today.plusDays(14)), Events.DTSTART to nine(today.plusDays(15)), Events.DURATION to "PT30M")
            val midnight = { on: LocalDate -> on.atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli() }
            insert(
                Events.CONTENT_URI, Events.CALENDAR_ID to work, Events.TITLE to "Trip", Events.EVENT_TIMEZONE to "UTC", Events.ALL_DAY to 1,
                Events.DTSTART to midnight(today.plusDays(3)), Events.DTEND to midnight(today.plusDays(6)),
            )
        }
        val core = Core(File(context.cacheDir, "device-data-${System.nanoTime()}"), apps = DeviceData(context))
        fun until(what: String, holds: () -> Boolean) {
            val end = System.currentTimeMillis() + 20_000
            var done = false
            while (!done && System.currentTimeMillis() < end) {
                Thread.sleep(50)
                instrumentation.runOnMainSync { done = core.still && holds() }
            }
            assertTrue(what, done)
        }
        instrumentation.runOnMainSync { core.app.send(ShellEvent.Settings(SettingsEvent.Open)) }
        fun offered() = core.app.view.value?.settings?.pages?.firstOrNull { it.id == "accounts" }?.offered?.firstOrNull { it.sentence == "Add calendars on this device" }
        until("it is offered") { offered() != null }
        instrumentation.runOnMainSync { core.app.send(ShellEvent.ActOn(ActingOn.Settings, offered()!!)) }
        until("it asks first") { core.app.view.value!!.asking != null }
        instrumentation.runOnMainSync { core.app.send(ShellEvent.Answer(Answer.Yes)) }
        until("it is followed") { core.app.view.value!!.sidebar.any { it.title == "Lumenna Work" } }

        val on = { days: Long -> core.device.plan(today.plusDays(days).toString()).blocks.map { it.title }.filter { it == "Standup" || it == "Trip" } }
        assertEquals(listOf(listOf("Standup"), listOf("Standup"), listOf(), listOf(), listOf("Standup"), listOf("Standup")), listOf(-7L, 0, 7, 14, 15, 21).map(on))
        assertEquals(listOf(listOf(), listOf("Trip"), listOf("Trip"), listOf("Trip"), listOf()), listOf(2L, 3, 4, 5, 6).map(on))
    }

    @Test
    fun aContactsBirthdayAndAnniversaryAreHandedOver() {
        asShell {
            val row = { kind: String -> ContentProviderOperation.newInsert(ContactsContract.Data.CONTENT_URI).withValueBackReference(ContactsContract.Data.RAW_CONTACT_ID, 0).withValue(ContactsContract.Data.MIMETYPE, kind) }
            context.contentResolver.applyBatch(
                ContactsContract.AUTHORITY,
                arrayListOf(
                    ContentProviderOperation.newInsert(ContactsContract.RawContacts.CONTENT_URI)
                        .withValue(ContactsContract.RawContacts.ACCOUNT_TYPE, "dev.emassey0135.test").withValue(ContactsContract.RawContacts.ACCOUNT_NAME, "lumenna-test").build(),
                    row(StructuredName.CONTENT_ITEM_TYPE).withValue(StructuredName.DISPLAY_NAME, "Kim Lumenna").build(),
                    row(Event.CONTENT_ITEM_TYPE).withValue(Event.TYPE, Event.TYPE_BIRTHDAY).withValue(Event.START_DATE, "--05-12").build(),
                    row(Event.CONTENT_ITEM_TYPE).withValue(Event.TYPE, Event.TYPE_ANNIVERSARY).withValue(Event.START_DATE, "2015-06-01").build(),
                ),
            )
        }
        val kim = DeviceData(context).people(false)!!.first { it.name == "Kim Lumenna" }
        assertEquals(YearlyDay(year = null, month = 5, day = 12), kim.birthday)
        assertEquals(YearlyDay(year = 2015, month = 6, day = 1), kim.anniversary)
    }
}
