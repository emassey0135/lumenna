import Foundation
import LumennaApp

/// A question asking for a day — Go to Day, Another Day's — the app's question, its words the
/// core's: the day typed, or chosen in the platform's picker beside the line, which fills it, and
/// why the last answer was refused. It stays open while the app refuses what was given, saying why
/// with the typing kept, and is taken down once the app has taken an answer.
final class DayAsked: ObservableObject {
    let label: String
    let hint: String
    /// The day the picker opens on, and the answer to a line left empty.
    let opensOn: Date
    /// The store the picker reads the line by.
    let device: LumennaApp.Device
    @Published var typed: String
    /// Why the last day given could not be read, in the core's words.
    @Published private(set) var problem: String?
    /// Moves each time a day is refused, for VoiceOver to go to why.
    @Published private(set) var refusals = 0
    /// Where the answer goes, once; nil is cancelled.
    private var answer: ((String?) -> Void)?

    init(label: String, hint: String, typed: String, problem: String?, day: String, device: LumennaApp.Device, answered: @escaping (String?) -> Void) {
        self.label = label
        self.hint = hint
        self.typed = typed
        self.problem = problem
        self.device = device
        opensOn = Clock.day(day) ?? .now
        answer = answered
    }

    /// Asked again: the app refused the last answer, and says why.
    func askAgain(problem: String?, answered: @escaping (String?) -> Void) {
        self.problem = problem
        answer = answered
        refusals += 1
    }

    /// Whether it waits for an answer: false once one is given, until asked again.
    var waiting: Bool { answer != nil }

    /// Answers with the line, or left empty with the day the picker shows. The app reads it: a day
    /// it cannot read asks again (`askAgain`), and one it takes takes the sheet down.
    func go() {
        guard waiting else { return }
        give(Self.answer(typed, opensOn: opensOn))
    }

    /// The answer a line gives: what is typed in it, else the day the picker beside it opened on.
    static func answer(_ typed: String, opensOn: Date) -> String {
        let typed = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        return typed.isEmpty ? Clock.isoDay(opensOn) : typed
    }

    /// Answers nothing: Cancel, or the sheet swiped away.
    func cancel() {
        give(nil)
    }

    private func give(_ given: String?) {
        let answer = self.answer
        self.answer = nil
        answer?(given)
    }
}
