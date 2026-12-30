import Foundation
import LumennaApp

/// One of what a pick offers, as the app words it (the turn's `lines`): its line's two parts,
/// its depth in a tree of them, and why it is offered.
struct Offered {
    let id: String
    let title: String
    let detail: String?
    let depth: UInt32
    /// Its level where it changes from the choice before, the app's ("level 2").
    let level: String?
    let reason: String?
    /// A colour's, drawn before its name.
    var swatch: LumennaApp.Swatch? = nil
}

/// What came of a pick.
enum Picked {
    case chose(String)
    case cancelled
}

/// How a platform asks the app's questions, its own way: alerts and a picker on iOS, sheets on
/// the Mac and the watch. Every question reports its answer or that it was cancelled, which the
/// app needs to close it.
protocol QuestionAsking: AnyObject {
    /// Whether to go ahead. Cancel is the platform's, first, and the default.
    func confirm(title: String, message: String, yes: String, destructive: Bool, answered: @escaping (Bool) -> Void)
    /// A line of text, starting from `initial`; `problem` is the app's sentence when it refused
    /// the last answer. Nil is cancelled. With `day` (ISO), it asks for a day (Go to Day, Another
    /// Day): the platform's calendar beside the line, open on that day, a day chosen there
    /// answered as its ISO date when nothing is typed.
    func text(title: String, label: String, initial: String, hint: String, problem: String?, yes: String, syntax: LumennaApp.Syntax?, day: String?, secret: Bool, answered: @escaping (String?) -> Void)
    /// One of `offered`: Put in a Block's ends in the app's Another Day, which asks the day next.
    func pick(title: String, offered: [Offered], yes: String, answered: @escaping (Picked) -> Void)
    /// One of a few answers, each its own button. Nil is cancelled.
    func choose(title: String, message: String, answers: [(id: String, title: String)], destructive: Bool, answered: @escaping (String?) -> Void)
    /// Says something the person should hear and see before going on: why a pick offers nothing.
    func tell(title: String, _ sentence: String)
    /// Takes down what it last asked with, if that is still up: the app has no such question any
    /// more. Whatever answer its going gives is no answer (`AppQuestions` drops it).
    func withdraw()
}

/// The question the app has open (`ViewModel.asking`), asked through the platform's
/// `QuestionAsking` and answered back to the app: which question is open, its words, what a pick
/// offers, what was typed and why an answer was refused are all the app's. One per window, at its
/// root.
///
/// Each question has a number (`Asking.number`), and its prompt is up for that one alone: a
/// question the app has closed or replaced — a widget, a control or a reminder opened while an
/// alert was up — is taken down, and an answer to it goes nowhere. A question answered is asked
/// again, with why and with what was typed, only once the app has refused the answer
/// (`ViewModel.refusals`), never by a turn drawn while the answer is still under way.
final class AppQuestions {
    private let app: AppModel
    private weak var asker: QuestionAsking?
    /// Opens the app's own form for an action that asks one (`Question.form`): a task's
    /// details, a reminder list.
    private let form: (LumennaApp.Action) -> Void
    /// The questions a screen answers itself, which this leaves alone: the reminder list's Add
    /// Reminder on the Mac and the watch, whose field is the list's own.
    var answeredElsewhere: (LumennaApp.Asking) -> Bool = { _ in false }
    /// The question being asked and not yet answered.
    private var asking: UInt32?
    /// The question last answered, and how many refusals the app had made when it was.
    private var answered: (number: UInt32, refusals: UInt32)?
    private var observer: NSObjectProtocol?

    init(app: AppModel, asker: QuestionAsking, form: @escaping (LumennaApp.Action) -> Void) {
        self.app = app
        self.asker = asker
        self.form = form
        observer = NotificationCenter.default.addObserver(forName: AppModel.shown, object: app, queue: .main) { [weak self] _ in
            self?.update()
        }
        update()
    }

    deinit {
        if let observer { NotificationCenter.default.removeObserver(observer) }
    }

    /// Leaves the question being asked, as its Cancel does: the person has gone on to something
    /// else by a command.
    func leave() {
        guard let asking else { return }
        give(.cancel, to: asking)
        asker?.withdraw()
    }

    /// The window took down everything over it, a question among it: what the app has open is
    /// asked again.
    func askAgain() {
        asking = nil
        update()
    }

    /// `event`, which answers the question `number` or cancels it, unless that is no longer the one
    /// being asked.
    private func give(_ event: LumennaApp.ShellEvent, to number: UInt32) {
        guard asking == number else { return }
        asking = nil
        let view = app.current.view
        guard view.asking?.number == number else { return }
        answered = (number, view.refusals)
        app.send(event)
    }

    /// Asks what the app has open, unless it is being asked already, and takes down what it no
    /// longer has. As the app holds it now: a turn from before the last answer, still on its way,
    /// shows the question answered.
    func update() {
        guard let asker, asking != nil || answered != nil || app.view.asking != nil else { return }
        let (view, lines) = app.current
        guard let open = view.asking, !answeredElsewhere(open) else {
            (asking, answered) = (nil, nil)
            asker.withdraw()
            return
        }
        if asking == open.number { return }
        if asking != nil { asker.withdraw() }
        asking = nil
        // Answered, and what the answer does still under way.
        if let answered, answered.number == open.number, answered.refusals == view.refusals { return }
        let number = open.number
        let action = open.action
        let cancel = { [weak self] () -> Void in self?.give(.cancel, to: number) }
        let answer = { [weak self] (given: LumennaApp.Answer) -> Void in self?.give(.answer(given), to: number) }
        asking = number
        switch open.question {
        case .immediate:
            asking = nil
        case .form:
            if let action { form(action) }
            cancel()
        case let .confirm(title, message, yes):
            asker.confirm(title: title, message: message, yes: yes, destructive: action?.destructive == true) { yes in
                yes ? answer(.yes) : cancel()
            }
        case let .text(title, label, initial, hint, _, yes, _):
            // Asked again after a refusal: with what was typed, and why it was refused.
            asker.text(
                title: title, label: label, initial: open.typed ?? initial, hint: hint, problem: open.refusal, yes: yes,
                syntax: open.syntax, day: open.day, secret: open.secret
            ) { text in
                if let text { answer(.text(text: text)) } else { cancel() }
            }
        case let .pick(title, _, yes):
            // What a pick offers comes with the question once the app has worked it out.
            guard let offered = open.choices else {
                asking = nil
                return
            }
            guard !offered.choices.isEmpty else {
                asker.tell(title: title, offered.announcement)
                cancel()
                return
            }
            // An answer the app refused, said before the pick again.
            if let refusal = open.refusal { asker.tell(title: title, refusal) }
            let worded = lines.choices
            let rows = offered.choices.enumerated().map { index, choice in
                let line = index < worded.count ? worded[index] : nil
                return Offered(
                    id: choice.id, title: line?.title ?? choice.title, detail: line.flatMap { $0.detail.isEmpty ? nil : $0.detail },
                    depth: choice.depth, level: line?.level, reason: choice.reason, swatch: choice.swatch
                )
            }
            asker.pick(title: title, offered: rows, yes: yes) { picked in
                switch picked {
                case let .chose(id): answer(.picked(id: id, length: nil))
                case .cancelled: cancel()
                }
            }
        case let .choose(title, message, answers):
            asker.choose(title: title, message: message, answers: answers.map { ($0.id, $0.title) }, destructive: action?.destructive == true) { id in
                guard let id else { return cancel() }
                answer(.picked(id: id, length: nil))
            }
        }
    }
}
