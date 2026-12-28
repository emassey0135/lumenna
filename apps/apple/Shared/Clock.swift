import Foundation
import LumennaApp

/// Times as a person says them, in their own locale, and lengths in the core's words.
///
/// The core sends `HH:MM`, a component; how a time is spoken — "9:00 AM" or "09:00" — is this
/// device's convention, so it is decided here.
enum Clock {
    private static let parser: DateFormatter = {
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.dateFormat = "HH:mm"
        return formatter
    }()

    // Made again when the locale changes: a formatter keeps the clock it was made with, so a
    // person turning on the 24-hour clock went on hearing "2:30 PM".
    private static var speaker = makeSpeaker()

    private static func makeSpeaker() -> DateFormatter {
        let formatter = DateFormatter()
        formatter.dateStyle = .none
        formatter.timeStyle = .short
        return formatter
    }

    /// The person changed the region, the language or the 12- or 24-hour clock: times are said
    /// in it from now on. On the main thread, as every wording here is.
    static func localeChanged() {
        speaker = makeSpeaker()
    }

    /// `14:30` as this device says it: "2:30 PM", or "14:30".
    static func time(_ clock: String) -> String {
        parser.date(from: clock).map(speaker.string(from:)) ?? clock
    }

    /// `14:30` as a moment today, for a time picker.
    static func today(_ clock: String) -> Date? {
        let parts = clock.split(separator: ":").compactMap { Int($0) }
        guard parts.count >= 2 else { return nil }
        return Calendar.current.date(bySettingHour: parts[0], minute: parts[1], second: 0, of: .now)
    }

    /// The time of `date` as the core takes one: `14:30`.
    static func clock(_ date: Date) -> String {
        let parts = Calendar.current.dateComponents([.hour, .minute], from: date)
        return String(format: "%02d:%02d", parts.hour ?? 0, parts.minute ?? 0)
    }

    /// The clock this device says times in, for what the core words with times in it (a
    /// proposal's sentences): the locale's, or the person's own 24-hour setting.
    static var style: LumennaApp.TimeStyle {
        let format = DateFormatter.dateFormat(fromTemplate: "j", options: 0, locale: .current) ?? ""
        return format.contains("a") ? .twelveHour : .twentyFourHour
    }

    /// How long, in the core's words: "1 hour 30 minutes".
    static func length(_ minutes: Int) -> String {
        LumennaApp.durationWords(minutes: self.minutes(minutes))
    }

    /// Minutes typed, as the core counts them: any number can be typed, and one it cannot hold is
    /// shown as the nearest it can until the core refuses it.
    static func minutes(_ typed: Int) -> UInt32 {
        UInt32(clamping: typed)
    }

    /// A day as the core reads it back: an ISO date in the phone's own time zone.
    static func isoDay(_ date: Date) -> String {
        date.formatted(isoDays)
    }

    /// The day an ISO date names, at its start in this device's time zone: a calendar opened on
    /// the day the core gives.
    static func day(_ iso: String) -> Date? {
        try? isoDays.parse(iso)
    }

    /// The moment `parts` name in this device's time zone. The core's years, months and days are
    /// the Gregorian calendar's, whatever calendar the person has set: read in a Buddhist one,
    /// 2026 is 1483. How a date is written stays theirs.
    static func moment(_ parts: DateComponents) -> Date? {
        var gregorian = Calendar(identifier: .gregorian)
        gregorian.timeZone = .current
        return gregorian.date(from: parts)
    }

    private static var isoDays: Date.ISO8601FormatStyle {
        Date.ISO8601FormatStyle(timeZone: .current).year().month().day()
    }
}

/// This device's way of writing a time and a date, for the lines the core words. "Today",
/// "Tomorrow" and when to give the year are the core's. The app's, and a widget's that words a
/// glance itself.
final class Writing: LumennaApp.Locale, @unchecked Sendable {
    func time(hour: Int8, minute: Int8) -> String {
        Clock.time(String(format: "%02d:%02d", hour, minute))
    }

    func date(year: Int16, month: Int8, day: Int8, withYear: Bool) -> String {
        let parts = DateComponents(year: Int(year), month: Int(month), day: Int(day))
        guard let date = Clock.moment(parts) else { return "\(year)-\(month)-\(day)" }
        let style = Date.FormatStyle.dateTime.weekday(.wide).day().month(.wide)
        return withYear ? date.formatted(style.year()) : date.formatted(style)
    }
}
