import LumennaApp
import SwiftUI

/// What a line is typed for that the platform has a picker for: a day or a time. The line is first
/// and the way in, in the core's words ("next friday", "9am"); the picker beside it shows what the
/// line says and fills it, as the core reads it back (`YYYY-MM-DD`, `HH:MM`).
enum LinePart {
    case day, time

    /// The picker's name, the core's: "Choose a Day".
    var name: String { self == .day ? Wording.picker.day : Wording.picker.time }

    /// What `text` says, for the picker to show; nil where it says no day or time, or is still
    /// being typed.
    func read(_ text: String, on device: LumennaApp.Device) -> Date? {
        switch self {
        case .day: (try? device.dayTyped(text: text)).flatMap { $0 }.flatMap(Clock.day)
        case .time: LumennaApp.timeTyped(text: text).flatMap(Clock.today)
        }
    }

    /// What `text` says where it is already as the core writes it, which a form's line is as it opens.
    func plain(_ text: String) -> Date? { self == .day ? Clock.day(text) : Clock.today(text) }

    /// What the picker's `date` puts in the line.
    func written(_ date: Date) -> String {
        self == .day ? Clock.isoDay(date) : Clock.clock(date)
    }
}

/// The platform's picker for a line that takes a day or a time: a row of its own under the line,
/// so that neither is squeezed at a large text size.
struct LinePicker: View {
    let part: LinePart
    /// The line it fills, by name: the picker's hint, which tells two on one screen apart.
    let line: String
    @Binding var text: String
    let device: LumennaApp.Device
    /// The system's calendar whole, as a sheet that asks for nothing else has it.
    let calendar: Bool
    /// What the line said when it last said any, for the picker to show while it says none.
    @State private var last: Date

    init(_ part: LinePart, line: String, text: Binding<String>, device: LumennaApp.Device, opensOn: Date = .now, calendar: Bool = false) {
        self.part = part
        self.line = line
        _text = text
        self.device = device
        self.calendar = calendar
        _last = State(initialValue: part.plain(text.wrappedValue) ?? opensOn)
    }

    var body: some View {
        picker.onChange(of: text, initial: true) { _, text in
            if let said = part.read(text, on: device) { last = said }
        }
    }

    /// What the picker shows: what the line says, read from the line itself. Kept only as the line
    /// changes, it was once left behind by one typed quickly on a slow iPhone, for good.
    private var shown: Date { part.read(text, on: device) ?? last }

    private var chosen: Binding<Date> {
        Binding(get: { shown }, set: { date in
            // The watch's picker gives back the value it opened with, which nobody chose: written in
            // the line, it moved a block begun on tomorrow's day to today.
            guard part.written(date) != part.written(shown) else { return }
            last = date
            text = part.written(date)
        })
    }

    @ViewBuilder private var picker: some View {
        #if os(iOS)
        if calendar {
            DatePicker(part.name, selection: chosen, displayedComponents: .date).datePickerStyle(.graphical)
        } else {
            named
        }
        #else
        named
        #endif
    }

    private var named: some View {
        NamedDatePicker(part.name, selection: chosen, displayedComponents: part == .day ? .date : .hourAndMinute, hint: line)
    }
}
