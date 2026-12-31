import LumennaApp
import SwiftUI
import UserNotifications

/// A task's or block's reminders, the app's open list (`ViewModel.reminders`), as the Mac and
/// the watch show them; the iPhone's is a UIKit list (`RemindersViewController`). The heading
/// says how many and whether they are the defaults; each reads as the core's line for it
/// (`Lines.reminders`: a moment in this device's clock, the devices it is for); its own offer Change Time and Remove Reminder; Add Reminder takes a phrase the core reads, and a refused one stays in
/// its field with the app's reason. Held in the reminder list's hand, so a change lands here.
final class RemindersModel: ObservableObject {
    let core: Core
    @Published private(set) var list: LumennaApp.ReminderList?
    /// The reminders, each with its line.
    @Published private(set) var rows: [Row] = []

    struct Row: Hashable, Identifiable {
        var reminder: LumennaApp.ReminderView
        var line: LumennaApp.Line
        var id: String { reminder.id }
    }

    /// The phrase being typed for Add Reminder.
    @Published var typed = ""
    /// The app's reason it refused the phrase, shown with the field.
    @Published var problem: String?
    @Published var failure: String?
    /// Whether the person turned Lumenna's notifications off, said under the list.
    @Published private(set) var silenced = false
    /// Closes the list's screen once the app has put it away; set by whoever shows it.
    var close: () -> Void = {}
    private var observer: NSObjectProtocol?

    init(core: Core) {
        self.core = core
        draw()
        observer = NotificationCenter.default.addObserver(forName: AppModel.shown, object: core.app, queue: .main) { [weak self] _ in
            guard let self else { return }
            self.draw()
            if self.list == nil { self.close() }
        }
    }

    deinit {
        if let observer { NotificationCenter.default.removeObserver(observer) }
    }

    private func draw() {
        list = core.app.view.reminders
        rows = zip(list?.reminders ?? [], core.app.lines.reminders).map(Row.init)
    }

    /// Someone looking at reminders wants them shown: the moment to ask, if never asked.
    func appeared() {
        Reminders.askIfUndecided { [weak self] in
            UNUserNotificationCenter.current().authorization { status in self?.silenced = status == .denied }
        }
    }

    /// Puts the list away in the app.
    func done() {
        core.app.send(.closeReminders)
    }

    /// Add Reminder, the list's own action, whole: its question's words are this list's field.
    var adding: LumennaApp.Action? { list?.actions.first }

    /// Add Reminder's line: its title, the field's name and hint, and its button.
    var question: (title: String, label: String, hint: String, yes: String)? {
        guard case let .text(title, label, _, hint, _, yes, _) = adding?.question else { return nil }
        return (title, label, hint, yes)
    }

    /// Adds the phrase typed, answering the app's Add Reminder itself (`AppQuestions` leaves it
    /// to the list: `answersItself`): once the app is still, a phrase it refused stays in the
    /// field with why, the question put away again.
    func add() {
        guard let adding = list?.offered.first else { return }
        core.app.act(adding, on: .reminders)
        core.app.send(.answer(.text(text: typed)))
        core.app.whenStill { [weak self] in
            guard let self else { return }
            if let refusal = self.core.app.view.asking?.refusal {
                self.core.app.send(.cancel)
                self.problem = refusal
                Announcer.say(refusal, from: self.core.app)
            } else {
                self.typed = ""
                self.problem = nil
            }
        }
    }

    /// Whether `asking` is the list's own Add Reminder, which it answers itself.
    static func answersItself(_ asking: LumennaApp.Asking) -> Bool {
        asking.action?.subject == .reminder && asking.action?.kind == .new
    }

    /// One of a reminder's actions, the app's: Remove Reminder, or Change Time and Deliver On,
    /// whose questions the window asks.
    func run(_ action: LumennaApp.Offered, on reminder: String) {
        core.app.run(action, on: reminder, side: .reminders)
    }
}

struct RemindersForm: View {
    @ObservedObject var model: RemindersModel
    #if !os(macOS)
    @State private var offered: RemindersModel.Row?
    #endif

    var body: some View {
        Form {
            Section {
                ForEach(model.rows) { row($0) }
            } header: {
                FormParts.heading(model.list?.announcement ?? model.core.app.view.remindersTitle ?? "")
            } footer: {
                if model.silenced {
                    FormParts.caption(Wording.notifications.off)
                }
            }
            if let question = model.question, let adding = model.adding {
                Section {
                    Named(question.label) {
                        field(question).onSubmit { model.add() }
                    }
                    .modifier(FieldHint(question.hint))
                    if let problem = model.problem {
                        Text(problem)
                            .font(.footnote)
                            .foregroundStyle(Color.warningLabel)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    // Named by the action, Add Reminder, not its question's bare Add: on the watch a
                    // button's own text wins over any label given it.
                    Button(adding.title) { model.add() }
                } header: {
                    FormParts.heading(question.title)
                }
            }
            #if os(macOS)
            Section {
                Button(Wording.close) { model.done() }.keyboardShortcut(.cancelAction)
            }
            #endif
        }
        #if os(macOS)
        .formStyle(.grouped)
        .frame(width: 440)
        .fixedSize(horizontal: false, vertical: true)
        #endif
        .onAppear { model.appeared() }
        #if !os(macOS)
        .confirmationDialog(offered?.line.title ?? "", isPresented: Binding(get: { offered != nil }, set: { if !$0 { offered = nil } }), presenting: offered) { row in
            ForEach(row.reminder.offered, id: \.self) { action in
                Button(action.title, role: action.destructive ? .destructive : nil) { model.run(action, on: row.id) }
            }
        }
        #endif
        .modifier(FailureAlert(failure: $model.failure))
    }

    @ViewBuilder private func field(_ question: (title: String, label: String, hint: String, yes: String)) -> some View {
        #if os(macOS)
        TextField(question.label, text: $model.typed)
        #else
        TextField("", text: $model.typed)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
        #endif
    }

    /// A reminder: its line, the rest of it beneath. One of its own offers its actions: on the Mac
    /// as buttons beside it, on the watch when tapped.
    @ViewBuilder private func row(_ row: RemindersModel.Row) -> some View {
        #if os(macOS)
        LabeledContent {
            ForEach(row.reminder.offered, id: \.self) { action in
                Button(action.title) { model.run(action, on: row.id) }
                    .accessibilityLabel("\(action.title), \(row.line.title)")
            }
        } label: {
            Text(row.line.title)
            if !row.line.detail.isEmpty { Text(row.line.detail).foregroundStyle(Color.quietLabel) }
        }
        #else
        if row.reminder.offered.isEmpty {
            words(row.line)
        } else {
            Button { offered = row } label: {
                words(row.line).frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        #endif
    }

    #if !os(macOS)
    private func words(_ line: LumennaApp.Line) -> some View {
        VStack(alignment: .leading) {
            Text(line.title)
            if !line.detail.isEmpty { Text(line.detail).font(.footnote).foregroundStyle(Color.quietLabel) }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(line.text)
    }
    #endif
}
