package dev.emassey0135.lumenna

import android.Manifest
import android.app.Activity
import android.content.ContentUris
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.database.ContentObserver
import android.database.Cursor
import android.net.Uri
import android.os.Bundle
import android.provider.CalendarContract
import android.provider.CalendarContract.Calendars
import android.provider.CalendarContract.Events
import android.provider.CalendarContract.Instances
import android.provider.ContactsContract
import android.provider.ContactsContract.CommonDataKinds.Event
import dev.emassey0135.lumenna.app.DeviceApps
import dev.emassey0135.lumenna.app.DeviceCalendar
import dev.emassey0135.lumenna.app.DeviceEvent
import dev.emassey0135.lumenna.app.DevicePerson
import dev.emassey0135.lumenna.app.DeviceReminder
import dev.emassey0135.lumenna.app.YearlyDay
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * What this device's own apps hold, handed to the core as Android has it: the calendars of every
 * account on it and the birthdays in its contacts. What each becomes is the core's
 * (`records::device`, `accounts/device.rs`); nothing here is ever changed.
 *
 * The core calls these on threads of its own and waits, so asking the person first blocks nothing.
 */
class DeviceData(private val context: Context) : DeviceApps {
    /** Whether this device keeps calendars for its apps, which a braille one may not. */
    val hasCalendars: Boolean get() = provides(CalendarContract.AUTHORITY)

    /** Whether it keeps contacts. */
    val hasContacts: Boolean get() = provides(ContactsContract.AUTHORITY)

    /** Told that what these hold changed, off the main thread, once they have been read. */
    var changed: () -> Unit = {}

    private val followed = ConcurrentHashMap.newKeySet<Uri>()

    private fun provides(authority: String) = context.packageManager.resolveContentProvider(authority, 0) != null

    override fun calendars(from: Long, to: Long, mayAsk: Boolean): List<DeviceCalendar>? =
        reading(Manifest.permission.READ_CALENDAR, CalendarContract.CONTENT_URI, mayAsk) {
            val events = events(from, to)
            // One whose events are not kept here has none to read.
            val kept = "${Calendars.SYNC_EVENTS} != 0 OR ${Calendars.ACCOUNT_TYPE} = ?"
            rows(Calendars.CONTENT_URI, CALENDAR, kept, arrayOf(CalendarContract.ACCOUNT_TYPE_LOCAL)) { row ->
                val id = row.getLong(0)
                val colour = row.whole(3)?.let { "#%06X".format(java.util.Locale.ROOT, it.toInt() and 0xFFFFFF) }
                DeviceCalendar(id = id.toString(), name = row.text(1), account = row.text(2), colour = colour, events = events[id].orEmpty(), icalendar = null)
            }
        }

    /** One event as it is on one day, which Android has as an instance of it. */
    private class Instance(
        val calendar: Long,
        val event: Long,
        val original: Long?,
        val originalTime: Long?,
        val begin: Long,
        val end: Long,
        val starts: Long,
        val rule: String?,
        val uid: String,
        val told: DeviceEvent,
    )

    private fun events(from: Long, to: Long): Map<Long, List<DeviceEvent>> {
        val between = Instances.CONTENT_URI.buildUpon().also { ContentUris.appendId(it, from) }.also { ContentUris.appendId(it, to) }.build()
        val instances = rows(between, INSTANCE, null, null) { instance(it) }
        // A day that is otherwise is an event of its own here, known elsewhere by the one it is a day of.
        val known = instances.associate { it.event to it.uid }.toMutableMap()
        val away = instances.mapNotNull { it.original }.filter { it !in known }.toSet()
        for (id in away) {
            rows(ContentUris.withAppendedId(Events.CONTENT_URI, id), KNOWN, null, null) { uid(it, 0) }.firstOrNull()?.let { known[id] = it }
        }
        return instances.groupBy { it.event }.values.flatMap { days ->
            val one = days.minBy { it.begin }
            val long = one.end - one.begin
            when {
                one.original != null ->
                    listOf(one.told.copy(uid = known[one.original] ?: one.uid, starts = one.begin, ends = one.end, insteadOf = one.originalTime))
                // Its first day, which its rule counts from, may be long before those asked for.
                one.rule != null -> listOf(one.told.copy(starts = one.starts, ends = one.starts + long, rule = one.rule, seen = days.map { it.begin }.sorted().toLongArray()))
                days.size == 1 -> listOf(one.told.copy(starts = one.begin, ends = one.end))
                // On days given one by one, by no rule.
                else -> days.map { it.told.copy(uid = "${it.uid}/${it.begin}", starts = it.begin, ends = it.end) }
            }.map { one.calendar to it }
        }.groupBy({ it.first }, { it.second })
    }

    private fun instance(row: Cursor): Instance {
        val uid = uid(row, 16)
        val declined = row.whole(13) == CalendarContract.Attendees.ATTENDEE_STATUS_DECLINED.toLong()
        val told = DeviceEvent(
            uid = uid,
            title = row.text(6),
            notes = row.text(7),
            location = row.text(8).ifEmpty { null },
            link = null,
            starts = 0,
            ends = 0,
            allDay = row.whole(9) == 1L,
            zone = row.text(10).ifEmpty { null }.takeIf { row.whole(9) != 1L },
            rule = null,
            seen = longArrayOf(),
            insteadOf = null,
            off = declined || row.whole(12) == Events.STATUS_CANCELED.toLong(),
        )
        return Instance(
            calendar = row.getLong(0), event = row.getLong(1), original = row.whole(2), originalTime = row.whole(3),
            begin = row.getLong(4), end = row.getLong(5), starts = row.getLong(14), rule = row.text(11).ifEmpty { null },
            uid = uid, told = told,
        )
    }

    /**
     * What every calendar knows an event by, from the columns at [at] ([KNOWN]'s): its `UID` where
     * Android was told it, else Google's identifier as Google's own calendar files have it.
     */
    private fun uid(row: Cursor, at: Int): String {
        val synced = row.text(at + 1)
        return when {
            row.text(at).isNotEmpty() -> row.text(at)
            synced.isNotEmpty() && row.text(at + 2) == "com.google" -> "$synced@google.com"
            else -> "${row.text(at + 2)}/${synced.ifEmpty { row.text(at + 3) }}"
        }
    }

    override fun people(mayAsk: Boolean): List<DevicePerson>? =
        reading(Manifest.permission.READ_CONTACTS, ContactsContract.AUTHORITY_URI, mayAsk) {
            val days = rows(ContactsContract.Data.CONTENT_URI, DAY, "${ContactsContract.Data.MIMETYPE} = ?", arrayOf(Event.CONTENT_ITEM_TYPE)) { row ->
                Triple(row.getLong(0) to row.text(1), row.whole(2), yearly(row.text(3)))
            }
            days.groupBy({ it.first }, { it.second to it.third }).map { (person, theirs) ->
                val on = { kind: Int -> theirs.firstOrNull { it.first == kind.toLong() && it.second != null }?.second }
                DevicePerson(name = person.second, birthday = on(Event.TYPE_BIRTHDAY), anniversary = on(Event.TYPE_ANNIVERSARY))
            }.filter { it.birthday != null || it.anniversary != null }
        }

    /** Apple's alone. */
    override fun reminders(mayAsk: Boolean): List<DeviceReminder>? = null

    /**
     * What [read] gives, once the person lets this app read what [permission] is for, asked now only
     * where they [mayAsk]; none where they do not. What is at [all] is followed from then on.
     */
    private fun <T> reading(permission: String, all: Uri, mayAsk: Boolean, read: () -> T): T? {
        if (!allowed(permission) && !(mayAsk && Asking.wait(context, permission))) return null
        return try {
            if (followed.add(all)) {
                context.contentResolver.registerContentObserver(all, true, object : ContentObserver(null) {
                    override fun onChange(selfChange: Boolean) = changed()
                })
            }
            read()
        } catch (_: SecurityException) {
            // Taken back as it was being read.
            null
        }
    }

    private fun allowed(permission: String) = context.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED

    private fun <T> rows(at: Uri, columns: Array<String>, where: String?, given: Array<String>?, of: (Cursor) -> T): List<T> {
        // A provider that gives nothing at all has failed: no calendars is not what it said.
        val cursor = context.contentResolver.query(at, columns, where, given, null) ?: throw SecurityException("$at gives nothing")
        return cursor.use { generateSequence { if (it.moveToNext()) of(it) else null }.toList() }
    }

    private fun Cursor.text(column: Int): String = getString(column).orEmpty()

    private fun Cursor.whole(column: Int): Long? = if (isNull(column)) null else getLong(column)

    companion object {
        private val CALENDAR = arrayOf(Calendars._ID, Calendars.CALENDAR_DISPLAY_NAME, Calendars.ACCOUNT_NAME, Calendars.CALENDAR_COLOR)
        /** `SyncColumns._SYNC_ID`, which only Java can name: what the account knows an event by. */
        private const val SYNCED = "_sync_id"
        private val KNOWN = arrayOf(Events.UID_2445, SYNCED, Calendars.ACCOUNT_TYPE, Events._ID)
        private val INSTANCE = arrayOf(
            Instances.CALENDAR_ID, Instances.EVENT_ID, Instances.ORIGINAL_ID, Instances.ORIGINAL_INSTANCE_TIME, Instances.BEGIN, Instances.END,
            Instances.TITLE, Instances.DESCRIPTION, Instances.EVENT_LOCATION, Instances.ALL_DAY, Instances.EVENT_TIMEZONE, Instances.RRULE,
            Instances.STATUS, Instances.SELF_ATTENDEE_STATUS, Instances.DTSTART, Instances.DTEND,
            Instances.UID_2445, SYNCED, Calendars.ACCOUNT_TYPE, Instances.EVENT_ID,
        )
        private val DAY = arrayOf(ContactsContract.Data.CONTACT_ID, ContactsContract.Data.DISPLAY_NAME, Event.TYPE, Event.START_DATE)

        private val WRITTEN = Regex("""(?:(\d{4})-?|--)(\d{2})-?(\d{2})(?:T.*)?""")

        /** A day as contacts are given it: "1990-05-12", "19900512", or "--05-12" with no year. */
        internal fun yearly(text: String): YearlyDay? {
            val (year, month, day) = WRITTEN.matchEntire(text.trim())?.destructured ?: return null
            return YearlyDay(year = year.toShortOrNull(), month = month.toByte(), day = day.toByte())
        }
    }
}

/** Asks the person for a permission from wherever it is needed, over whatever this app shows. */
class Asking : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val permission = intent.getStringExtra(PERMISSION) ?: return finish()
        if (savedInstanceState == null) requestPermissions(arrayOf(permission), 0)
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) = finish()

    override fun onDestroy() {
        super.onDestroy()
        if (isFinishing) waiting.remove(intent.getStringExtra(PERMISSION))?.countDown()
    }

    companion object {
        private const val PERMISSION = "permission"
        private val waiting = ConcurrentHashMap<String, CountDownLatch>()

        /** Asks for [permission] and says whether it was given. Never from the main thread. */
        fun wait(context: Context, permission: String): Boolean {
            val answered = CountDownLatch(1)
            waiting.put(permission, answered)?.countDown()
            context.startActivity(Intent(context, Asking::class.java).putExtra(PERMISSION, permission).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION))
            // Left unanswered, it is no longer waited for: the person may ask again.
            answered.await(5, TimeUnit.MINUTES)
            return context.checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED
        }
    }
}
