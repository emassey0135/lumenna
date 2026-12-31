import LumennaApp
import SwiftUI

/// The block form the app has open (`ViewModel.blockForm`): a new block, a block changed for
/// every occurrence, or one day of it. Which fields it shows and in what words, what a kind
/// brings with it, a start that follows the day chosen until the person sets one, and what
/// saving sends — only what changed — are all the app's; each field goes to it as the person
/// changes it. The form closes when the app lets it go.
final class AppBlockFormModel: ObservableObject {
    let core: Core
    /// Closes the form; set by whoever presents it, since SwiftUI's `dismiss` does not reach
    /// a UIKit or AppKit sheet reliably.
    var close: () -> Void = {}

    /// The form's fields, the app's, in order: what it shows.
    @Published private(set) var shown: [LumennaApp.FormField] = []
    @Published private(set) var heading = ""
    /// The button that saves: "Add" or "Save".
    @Published private(set) var yes = Wording.save
    @Published var fields: LumennaApp.BlockFields {
        didSet { typed(from: oldValue) }
    }
    /// When it starts and on what day, as typed or as their pickers fill them: read by the core.
    @Published var start: String {
        didSet { if !following, start != oldValue { send("start", start) } }
    }
    @Published var minutes: Int {
        didSet { if !following { send("minutes", String(minutes)) } }
    }
    @Published var day: String {
        didSet { if !following, day != oldValue { send("date", day) } }
    }
    /// Whose the block is, where its source keeps fields of it to itself: the core's line, before them.
    @Published private(set) var comesFrom: String?
    /// Why the app refused the form, for an alert each time it does.
    @Published var failure: String?
    private var refusals: UInt32

    /// Whether the fields are being set from the app's, not typed.
    private var following = false
    /// Whether the app's values are waiting for the app to be still.
    private var filling = false
    private var observer: NSObjectProtocol?

    init(core: Core) {
        self.core = core
        refusals = core.app.view.refusals
        let form = core.app.view.blockForm
        let values = form?.values ?? LumennaApp.BlockFields(
            title: "", start: "09:00", minutes: "60", allDay: false, days: "", dayMinutes: "", kind: "work", acceptsTasks: true,
            countsCapacity: true, anchored: false, location: "", travelMinutes: "", link: "", repeat: "", until: "", minMinutes: "", taskFilter: "", colour: "", hours: "", emoji: "", custom: [], anotherField: "", notes: ""
        )
        fields = values
        start = values.start
        minutes = Int(values.minutes) ?? 60
        day = form?.date ?? ""
        observer = NotificationCenter.default.addObserver(forName: AppModel.shown, object: core.app, queue: .main) { [weak self] _ in
            self?.follow()
        }
        follow()
    }

    deinit {
        if let observer { NotificationCenter.default.removeObserver(observer) }
    }

    /// The field `key` as the app words it, if the form shows it.
    func field(_ key: String) -> LumennaApp.FormField? {
        shown.first { $0.key == key }
    }

    func shows(_ key: String) -> Bool { field(key) != nil }

    /// What the person's own field on the line `key` says.
    func own(_ key: String) -> Binding<String> {
        Binding(get: { LumennaApp.blockFieldValue(fields: self.fields, date: "", key: key) }) { [weak self] text in
            guard let self, let name = self.field(key)?.label, let at = self.fields.custom.firstIndex(where: { $0.name == name }) else { return }
            self.fields.custom[at].text = text
        }
    }

    /// The kind, which brings its own flags with it, the app's.
    var kind: String {
        get { fields.kind }
        set { fields.kind = newValue }
    }

    /// The app's form, into this one: its fields, and its values unless typing is still on its
    /// way. Gone, it closes.
    private func follow() {
        guard let form = core.app.view.blockForm else {
            close()
            return
        }
        shown = form.fields
        heading = form.heading
        yes = form.yes
        comesFrom = form.comesFrom
        // The form keeps its reason until it is saved again: only a new refusal is said.
        let refusals = core.app.view.refusals
        if refusals != self.refusals, let refusal = form.refusal { failure = refusal }
        self.refusals = refusals
        guard !filling else { return }
        filling = true
        core.app.whenStill { [weak self] in
            self?.filling = false
            self?.fill()
        }
    }

    /// The app's values, into the form's, once nothing is on its way.
    private func fill() {
        guard let form = core.app.view.blockForm else { return }
        following = true
        defer { following = false }
        if fields != form.values { fields = form.values }
        if start != form.values.start { start = form.values.start }
        if let minutes = Int(form.values.minutes), minutes != self.minutes { self.minutes = minutes }
        if day != form.date { day = form.date }
    }

    /// What changed in `fields`, each to the app by its key in the core's block form.
    private func typed(from old: LumennaApp.BlockFields) {
        guard !following else { return }
        let value = { (values: LumennaApp.BlockFields, key: String) in LumennaApp.blockFieldValue(fields: values, date: "", key: key) }
        for key in shown.map(\.key) where value(old, key) != value(fields, key) {
            send(key, value(fields, key))
        }
    }

    private func send(_ key: String, _ value: String) {
        core.app.send(.block(.field(key: key, value: value)))
    }

    /// Saves what changed; the app closes the form, or says why not and keeps it open.
    func save() {
        core.app.send(.block(.save))
    }

    /// Puts the form away, making nothing.
    func cancel() {
        core.app.send(.block(.cancel))
    }

    /// The longest a block lasts, in minutes: what the length's own controls go up to. A longer
    /// one typed is the core's to refuse.
    static let longest = 24 * 60
}

struct AppBlockForm: View {
    @ObservedObject var model: AppBlockFormModel

    var body: some View {
        Form {
            Section {
                if let comesFrom = model.comesFrom { Text(comesFrom) }
                if let title = model.field("title") {
                    namedField(title.label, text: $model.fields.title, example: title.example).modifier(FieldHint(title.hint))
                }
                if let date = model.field("date") {
                    namedField(date, text: $model.day).modifier(Lowercase())
                    LinePicker(.day, line: date.label, text: $model.day, device: model.core.app.device)
                }
                toggle("all_day", $model.fields.allDay)
                if let start = model.field("start") {
                    namedField(start, text: $model.start).modifier(Lowercase())
                    LinePicker(.time, line: start.label, text: $model.start, device: model.core.app.device)
                }
                if model.shows("minutes") { lasts }
                text("days", $model.fields.days).modifier(Numeric())
                text("day_minutes", $model.fields.dayMinutes).modifier(Numeric())
            } header: {
                #if os(macOS)
                // A sheet has no title bar to say what it is for.
                FormParts.heading(model.heading)
                #endif
            } footer: {
                hints(["day_minutes"])
            }
            if let kind = model.field("kind") {
                ChoiceSection(
                    kind.label,
                    selection: $model.kind,
                    choices: kind.options.map { ($0.title, $0.id) },
                    footer: kind.hint
                )
            }
            if flags.contains(where: model.shows) {
                Section {
                    toggle("accepts_tasks", $model.fields.acceptsTasks)
                    toggle("counts_capacity", $model.fields.countsCapacity)
                    toggle("anchored", $model.fields.anchored)
                }
            }
            if outside.contains(where: model.shows) {
                Section {
                    text("location", $model.fields.location).modifier(Address())
                    text("travel_minutes", $model.fields.travelMinutes).modifier(Numeric())
                    text("link", $model.fields.link).modifier(WebAddress())
                } footer: {
                    // Seen as well as heard: how long another block at the place said it takes too.
                    hints(outside)
                }
                .autocorrectionDisabled()
            }
            if let repetition = model.field("repeat") {
                Section {
                    namedField(repetition.label, text: $model.fields.repeat, example: repetition.example)
                        #if os(iOS) || os(watchOS)
                        .textInputAutocapitalization(.never)
                        #endif
                } footer: {
                    // The core's hint, with the rule the words cannot say where there is one.
                    FormParts.caption(repetition.hint)
                }
            }
            if more.contains(where: model.shows) {
                Section {
                    text("until", $model.fields.until)
                    text("min_minutes", $model.fields.minMinutes)
                    // Tasks from is the filter language, which completes.
                    if let field = model.field("task_filter") {
                        CompletedField(core: model.core, field: field, text: $model.fields.taskFilter)
                    }
                    colour
                    hours
                    // Beside the colour, the other thing drawn beside its name and never said:
                    // the platform's own picker fills it.
                    text("emoji", $model.fields.emoji)
                    text("notes", $model.fields.notes, axis: .vertical)
                    // The person's own, a line each, then the one that adds another.
                    ForEach(model.shown.filter { $0.key.hasPrefix("field:") }, id: \.key) { field in
                        text(field.key, model.own(field.key))
                    }
                    if let field = model.field("another_field") {
                        CompletedField(core: model.core, field: field, text: $model.fields.anotherField)
                    }
                } header: {
                    FormParts.heading(Wording.more)
                } footer: {
                    // What the fields take, seen as well as heard: the core's sentences, in
                    // the fields' order.
                    hints(["until", "min_minutes", "task_filter", "another_field"])
                }
                .autocorrectionDisabled()
            }
            #if os(macOS)
            HStack {
                Spacer()
                Button(Wording.cancel) { model.cancel() }
                    .keyboardShortcut(.cancelAction)
                Button(model.yes) { model.save() }
                    .keyboardShortcut(.defaultAction)
            }
            #elseif os(watchOS)
            // A watch's sheet has its own close button, and no bar button for Save. Found by
            // tests by its identifier: the length stepper's increment is called Add too.
            Button(model.yes) { model.save() }
                .accessibilityIdentifier("blockForm.save")
            #endif
        }
        #if os(macOS)
        .formStyle(.grouped)
        // A grouped form scrolls, so in a sheet it would otherwise ask for no height at all.
        .frame(width: 480, height: 640)
        #endif
        .modifier(FailureAlert(failure: $model.failure))
    }

    /// Where it is, the way there, and what joins it.
    private let flags = ["accepts_tasks", "counts_capacity", "anchored"]
    private let outside = ["location", "travel_minutes", "link"]

    /// What `keys`' fields take, those shown, in the core's sentences.
    @ViewBuilder private func hints(_ keys: [String]) -> some View {
        let said = keys.compactMap { model.field($0)?.hint }.filter { !$0.isEmpty }.joined(separator: " ")
        if !said.isEmpty { FormParts.caption(said) }
    }

    /// The fields under More.
    private let more = ["until", "min_minutes", "task_filter", "colour", "hours", "emoji", "notes", "another_field"]

    /// A text field for one of the app's fields, if the form shows it.
    @ViewBuilder private func text(_ key: String, _ value: Binding<String>, axis: Axis = .horizontal) -> some View {
        if let field = model.field(key) {
            namedField(field.label, text: value, example: field.example, axis: axis).modifier(FieldHint(field.hint))
        }
    }

    /// The colour, one of the core's palette or none: a menu of names, each beside its colour.
    @ViewBuilder private var colour: some View {
        if let field = model.field("colour") {
            Labelled(field.label) {
                Picker(field.label, selection: $model.fields.colour) {
                    ForEach(field.options, id: \.id) { choice in
                        Label { Text(choice.title) } icon: { SwatchMark(swatch: choice.swatch) }.tag(choice.id)
                    }
                }
                #if !os(watchOS)
                .pickerStyle(.menu)
                #endif
            }
            .modifier(FieldHint(field.hint))
        }
    }

    /// Whether it is the person's best or worst hours for energy, or ordinary: the core's choices.
    @ViewBuilder private var hours: some View {
        if let field = model.field("hours") {
            Labelled(field.label) {
                Picker(field.label, selection: $model.fields.hours) {
                    ForEach(field.options, id: \.id) { choice in
                        Text(choice.title).tag(choice.id)
                    }
                }
                #if !os(watchOS)
                .pickerStyle(.menu)
                #endif
            }
            .modifier(FieldHint(field.hint))
        }
    }

    /// A toggle for one of the app's on-or-off fields, if the form shows it.
    @ViewBuilder private func toggle(_ key: String, _ isOn: Binding<Bool>) -> some View {
        if let field = model.field(key) {
            Labelled(field.label) { Toggle(field.label, isOn: isOn) }
        }
    }

    /// How long it lasts: a stepper in fives on the phone and the watch, where typing a number
    /// is the slow way; minutes to type, with a stepper beside them, on the Mac.
    @ViewBuilder private var lasts: some View {
        #if os(iOS) || os(watchOS)
        // The stepper says what it stands for, the length in words, rather than the core's
        // name for a field of minutes to type.
        Stepper(value: $model.minutes, in: 5...AppBlockFormModel.longest, step: 5) {
            Text(LumennaApp.lasts(minutes: Clock.minutes(model.minutes)))
        }
        #else
        if let field = model.field("minutes") {
            Named(field.label) {
                HStack {
                    TextField(field.label, value: $model.minutes, format: .number)
                        .frame(width: 70)
                    // Says the length it stands for, as VoiceOver hears it.
                    SpokenStepper(value: $model.minutes, in: 1...AppBlockFormModel.longest, step: 5, name: Wording.length) { Clock.length($0) }
                    Text(Clock.length(model.minutes)).foregroundStyle(Color.quietLabel)
                }
            }
        }
        #endif
    }
}

/// A line that holds a whole number, with the phone's number pad.
private struct Numeric: ViewModifier {
    func body(content: Content) -> some View {
        #if os(iOS)
        content.keyboardType(.numberPad)
        #else
        content
        #endif
    }
}

/// A line that holds a place, which the phone offers addresses for.
private struct Address: ViewModifier {
    func body(content: Content) -> some View {
        #if os(iOS)
        content.textContentType(.fullStreetAddress)
        #else
        content
        #endif
    }
}

/// A line that holds a web address, never given a capital.
private struct WebAddress: ViewModifier {
    func body(content: Content) -> some View {
        #if os(iOS)
        content.keyboardType(.URL).textContentType(.URL).textInputAutocapitalization(.never)
        #elseif os(watchOS)
        content.textInputAutocapitalization(.never)
        #else
        content
        #endif
    }
}
