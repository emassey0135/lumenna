#if os(iOS) || os(macOS)
import Contacts
import CoreGraphics
import EventKit
import Foundation
import LumennaApp

/// What this device's own apps hold, handed to the core as they have it: Calendar's events,
/// Contacts' birthdays and Reminders' lists. What each becomes is the core's (`records::device`,
/// `accounts/device.rs`); nothing here is ever changed.
///
/// The core calls these on threads of its own and waits, so asking the person first blocks nothing.
final class DeviceData: LumennaApp.DeviceApps {
    /// The one this process has, however many ask: EventKit gives each only so many, and one more finds
    /// no calendars.
    private static let opened = EKEventStore()
    private var events: EKEventStore { Self.opened }
    private let contacts = CNContactStore()
    private var changes: [NSObjectProtocol] = []

    /// Calls `changed` whenever Calendar's or Contacts' data does, off the main thread.
    func follow(_ changed: @escaping () -> Void) {
        // It tells of changes only once it is open.
        _ = events
        changes = [Notification.Name.EKEventStoreChanged, .CNContactStoreDidChange].map { name in
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) { _ in
                DispatchQueue.global(qos: .utility).async(execute: changed)
            }
        }
    }

    deinit {
        changes.forEach(NotificationCenter.default.removeObserver)
    }

    // MARK: Calendars

    func calendars(from: Int64, to: Int64, mayAsk: Bool) -> [LumennaApp.DeviceCalendar]? {
        guard mayRead(.event, asking: mayAsk) else { return nil }
        // What came in since this store was opened, or last looked.
        events.refreshSourcesIfNecessary()
        let (start, end) = (Date(milliseconds: from), Date(milliseconds: to))
        // The birthdays are Contacts', which the core reads itself.
        return events.calendars(for: .event).filter { $0.type != .birthday }.map { calendar in
            let found = events.events(matching: events.predicateForEvents(withStart: start, end: end, calendars: [calendar]))
            return LumennaApp.DeviceCalendar(
                id: calendar.calendarIdentifier,
                name: calendar.title,
                account: calendar.source?.title ?? "",
                colour: calendar.cgColor.flatMap(Self.hex),
                events: told(found),
                icalendar: nil
            )
        }
    }

    /// `found`, every day of a repeating event being one, as the core has them: the event once with
    /// the days it is on, and each day that is otherwise by itself.
    private func told(_ found: [EKEvent]) -> [LumennaApp.DeviceEvent] {
        var told: [LumennaApp.DeviceEvent] = []
        var repeating: [String: (first: EKEvent, seen: [Int64])] = [:]
        for event in found {
            if event.isDetached {
                told.append(Self.told(event, insteadOf: event.occurrenceDate))
            } else if event.hasRecurrenceRules {
                repeating[Self.uid(event), default: (event, [])].seen.append(Self.moment(event.startDate, allDay: event.isAllDay))
            } else {
                told.append(Self.told(event))
            }
        }
        for (first, seen) in repeating.values {
            // Its first day, which its rule counts from, may be long before those asked for.
            told.append(Self.told(first.eventIdentifier.flatMap(events.event(withIdentifier:)) ?? first, seen: seen))
        }
        return told
    }

    private static func told(_ event: EKEvent, seen: [Int64] = [], insteadOf: Date? = nil) -> LumennaApp.DeviceEvent {
        let allDay = event.isAllDay
        let starts = moment(event.startDate, allDay: allDay)
        // An event of whole days ends in the last second of its last, or as the next begins.
        let ends = allDay ? moment(event.endDate.addingTimeInterval(-1), allDay: true) + day : event.endDate.milliseconds
        let declined = event.attendees?.contains { $0.isCurrentUser && $0.participantStatus == .declined } ?? false
        return LumennaApp.DeviceEvent(
            uid: uid(event),
            title: event.title ?? "",
            notes: event.notes ?? "",
            location: event.location.flatMap { $0.isEmpty ? nil : $0 },
            link: event.url?.absoluteString,
            starts: starts,
            ends: max(ends, starts),
            allDay: allDay,
            zone: allDay ? nil : event.timeZone?.identifier,
            rule: insteadOf == nil ? event.recurrenceRules?.first.map { rule($0, allDay: allDay) } : nil,
            seen: seen,
            insteadOf: insteadOf.map { moment($0, allDay: allDay) },
            off: event.status == .canceled || declined
        )
    }

    /// What every calendar knows it by. A day that is otherwise has its own added to it.
    private static func uid(_ event: EKEvent) -> String {
        let id = event.calendarItemExternalIdentifier ?? event.calendarItemIdentifier
        guard event.isDetached, let own = id.range(of: "/RID=") else { return id }
        return String(id[..<own.lowerBound])
    }

    private static let day: Int64 = 24 * 60 * 60 * 1000

    /// `date` in milliseconds; for an event of whole days, which has them by this device's clock, the
    /// midnight its day begins with by UTC.
    private static func moment(_ date: Date, allDay: Bool) -> Int64 {
        guard allDay else { return date.milliseconds }
        var gregorian = Calendar(identifier: .gregorian)
        gregorian.timeZone = .current
        let parts = gregorian.dateComponents([.year, .month, .day], from: date)
        gregorian.timeZone = .gmt
        return (gregorian.date(from: parts) ?? date).milliseconds
    }

    /// `rule` as iCalendar writes it.
    static func rule(_ rule: EKRecurrenceRule, allDay: Bool) -> String {
        let days = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"]
        let often = switch rule.frequency {
        case .daily: "DAILY"
        case .weekly: "WEEKLY"
        case .monthly: "MONTHLY"
        case .yearly: "YEARLY"
        @unknown default: "UNKNOWN"
        }
        var parts = ["FREQ=\(often)"]
        let list = { (name: String, values: [NSNumber]?) in
            guard let values, !values.isEmpty else { return }
            parts.append("\(name)=" + values.map(\.stringValue).joined(separator: ","))
        }
        if rule.interval > 1 {
            parts.append("INTERVAL=\(rule.interval)")
        }
        if let on = rule.daysOfTheWeek, !on.isEmpty {
            parts.append("BYDAY=" + on.map { ($0.weekNumber == 0 ? "" : String($0.weekNumber)) + days[$0.dayOfTheWeek.rawValue - 1] }.joined(separator: ","))
        }
        list("BYMONTHDAY", rule.daysOfTheMonth)
        list("BYYEARDAY", rule.daysOfTheYear)
        list("BYWEEKNO", rule.weeksOfTheYear)
        list("BYMONTH", rule.monthsOfTheYear)
        list("BYSETPOS", rule.setPositions)
        if (1...7).contains(rule.firstDayOfTheWeek) {
            parts.append("WKST=\(days[rule.firstDayOfTheWeek - 1])")
        }
        if let end = rule.recurrenceEnd {
            if let until = end.endDate {
                parts.append("UNTIL=" + written(until, as: allDay ? "yyyyMMdd" : "yyyyMMdd'T'HHmmss'Z'", in: allDay ? .current : .gmt))
            } else if end.occurrenceCount > 0 {
                parts.append("COUNT=\(end.occurrenceCount)")
            }
        }
        return parts.joined(separator: ";")
    }

    private static func written(_ date: Date, as format: String, in zone: TimeZone) -> String {
        let writer = DateFormatter()
        writer.locale = Foundation.Locale(identifier: "en_US_POSIX")
        writer.timeZone = zone
        writer.dateFormat = format
        return writer.string(from: date)
    }

    private static func hex(_ colour: CGColor) -> String? {
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
              let parts = colour.converted(to: space, intent: .defaultIntent, options: nil)?.components, parts.count >= 3
        else { return nil }
        return "#" + parts[..<3].map { String(format: "%02X", Int((min(max($0, 0), 1) * 255).rounded())) }.joined()
    }

    // MARK: Contacts

    func people(mayAsk: Bool) -> [LumennaApp.DevicePerson]? {
        let status = CNContactStore.authorizationStatus(for: .contacts)
        guard Self.allowed(status) || (status == .notDetermined && mayAsk && waited { contacts.requestAccess(for: .contacts, completionHandler: $0) }) else { return nil }
        let keys: [CNKeyDescriptor] = [
            CNContactFormatter.descriptorForRequiredKeys(for: .fullName),
            CNContactBirthdayKey as CNKeyDescriptor,
            CNContactDatesKey as CNKeyDescriptor,
        ]
        var people: [LumennaApp.DevicePerson] = []
        let request = CNContactFetchRequest(keysToFetch: keys)
        let read: Void? = try? contacts.enumerateContacts(with: request) { contact, _ in
            let anniversary = contact.dates.first { $0.label == CNLabelDateAnniversary }.map { $0.value as DateComponents }
            guard contact.birthday != nil || anniversary != nil, let name = CNContactFormatter.string(from: contact, style: .fullName) else { return }
            people.append(LumennaApp.DevicePerson(name: name, birthday: contact.birthday.flatMap(Self.yearly), anniversary: anniversary.flatMap(Self.yearly)))
        }
        return read.map { people }
    }

    private static func allowed(_ status: CNAuthorizationStatus) -> Bool {
        #if os(iOS)
        if #available(iOS 18, *), status == .limited { return true }
        #endif
        return status == .authorized
    }

    private static func yearly(_ day: DateComponents) -> LumennaApp.YearlyDay? {
        guard let month = day.month.flatMap(Int8.init(exactly:)), let date = day.day.flatMap(Int8.init(exactly:)) else { return nil }
        return LumennaApp.YearlyDay(year: day.year.flatMap(Int16.init(exactly:)), month: month, day: date)
    }

    // MARK: Reminders

    func reminders(mayAsk: Bool) -> [LumennaApp.DeviceReminder]? {
        guard mayRead(.reminder, asking: mayAsk) else { return nil }
        var found: [EKReminder]?
        let done = DispatchSemaphore(value: 0)
        _ = events.fetchReminders(matching: events.predicateForReminders(in: nil)) {
            found = $0
            done.signal()
        }
        done.wait()
        return found?.map(Self.told)
    }

    private static func told(_ reminder: EKReminder) -> LumennaApp.DeviceReminder {
        let due = reminder.dueDateComponents
        // One at a time of day in another place is said by this device's clock.
        let away = due.flatMap { $0.hour != nil && $0.timeZone != nil && $0.timeZone != .current ? Calendar(identifier: .gregorian).date(from: $0) : nil }
        let day = away.map { written($0, as: "yyyy-MM-dd", in: .current) } ?? due.flatMap { parts in
            guard let year = parts.year, let month = parts.month, let day = parts.day else { return nil }
            return String(format: "%04d-%02d-%02d", year, month, day)
        }
        let time = away.map { written($0, as: "HH:mm", in: .current) } ?? due?.hour.map { String(format: "%02d:%02d", $0, due?.minute ?? 0) }
        return LumennaApp.DeviceReminder(
            id: reminder.calendarItemExternalIdentifier ?? reminder.calendarItemIdentifier,
            listId: reminder.calendar?.calendarIdentifier ?? "",
            list: reminder.calendar?.title ?? "",
            title: reminder.title ?? "",
            notes: reminder.notes ?? "",
            link: reminder.url?.absoluteString,
            priority: Int32(reminder.priority),
            due: day,
            dueTime: time,
            rule: reminder.recurrenceRules?.first.map { rule($0, allDay: true) },
            done: reminder.isCompleted,
            doneAt: reminder.completionDate?.milliseconds,
            madeAt: reminder.creationDate?.milliseconds
        )
    }

    // MARK: Asking

    /// Whether the person lets Lumenna read these, asked now where they have not been and may be.
    private func mayRead(_ kind: EKEntityType, asking: Bool) -> Bool {
        let status = EKEventStore.authorizationStatus(for: kind)
        if status == .fullAccess { return true }
        // Write-only access is not a no to reading, and may be asked beyond.
        guard asking, status == .notDetermined || status == .writeOnly else { return false }
        let given = waited { answered in
            switch kind {
            case .reminder: events.requestFullAccessToReminders(completion: answered)
            default: events.requestFullAccessToEvents(completion: answered)
            }
        }
        // A store opened before it was allowed holds nothing until it is.
        if given { events.reset() }
        return given
    }

    private func waited(_ ask: (@escaping @Sendable (Bool, (any Error)?) -> Void) -> Void) -> Bool {
        let answered = DispatchSemaphore(value: 0)
        nonisolated(unsafe) var given = false
        ask { yes, _ in
            given = yes
            answered.signal()
        }
        answered.wait()
        return given
    }
}

private extension Date {
    init(milliseconds: Int64) {
        self.init(timeIntervalSince1970: Double(milliseconds) / 1000)
    }

    var milliseconds: Int64 {
        Int64((timeIntervalSince1970 * 1000).rounded())
    }
}
#endif
