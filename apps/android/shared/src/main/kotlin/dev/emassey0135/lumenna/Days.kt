package dev.emassey0135.lumenna

import java.time.LocalDate
import java.time.LocalTime
import java.util.Locale

// A day or a time as a form's line holds it, ISO and HH:MM, for the platform's picker beside the
// line: the one it opens on, and the one it puts there for the core to read.

private val isoDay = Regex("""\d{4}-\d{2}-\d{2}""")
private val clockTime = Regex("""(\d{1,2}):(\d{2})""")

/** The day [line] names, if it is a date, else [from], else today. */
fun dayOf(line: String, from: String? = null): LocalDate =
    (line.trim().takeIf { isoDay.matches(it) } ?: from)?.let { runCatching { LocalDate.parse(it) }.getOrNull() } ?: LocalDate.now()

/** The time [line] holds, if it is one in HH:MM, else nine in the morning. */
fun timeOf(line: String): LocalTime =
    clockTime.matchEntire(line.trim())?.let { runCatching { LocalTime.of(it.groupValues[1].toInt(), it.groupValues[2].toInt()) }.getOrNull() }
        ?: LocalTime.of(9, 0)

/** A time chosen, as the core reads one: in its digits, whatever digits the device's language writes. */
fun timeText(hour: Int, minute: Int): String = "%02d:%02d".format(Locale.ROOT, hour, minute)
