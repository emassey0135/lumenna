import LumennaApp
import UIKit

extension UIViewController {
    /// Offers a choice among a few actions, as a sheet anchored to `source` on iPad.
    func choose(
        _ title: String,
        message: String? = nil,
        from source: UIView? = nil,
        actions: [(String, () -> Void)]
    ) {
        let sheet = UIAlertController(title: title, message: message, preferredStyle: .actionSheet)
        for (name, run) in actions {
            sheet.addAction(UIAlertAction(title: name, style: .default) { _ in run() })
        }
        sheet.addAction(UIAlertAction(title: Wording.cancel, style: .cancel))
        sheet.popoverPresentationController?.sourceView = source ?? view
        present(sheet, animated: true)
    }
}

/// How the iPhone and iPad ask the app's questions (`AppQuestions`): the system's alerts and
/// action sheets, and a sheet listing the choices, each saying when it was cancelled.
final class PhoneAsker {
    private let core: Core
    private weak var presenter: UIViewController?
    /// What the app's question is asked in, while it is up: an alert, or a sheet's navigation.
    private(set) weak var prompt: UIViewController?
    /// The day asked for, while its sheet is up.
    private weak var dayPicker: DayPickerViewController?
    /// Whether a prompt taken down is still going, and what to ask in once it has gone.
    private var going = false
    private var next: (() -> Void)?

    init(core: Core, from presenter: UIViewController) {
        self.core = core
        self.presenter = presenter
    }

    /// What questions are asked over: whatever is in front, so an answer asked after a sheet
    /// closes is not asked of a screen already covered.
    private var front: UIViewController? {
        var shown = presenter
        while let next = shown?.presentedViewController, !next.isBeingDismissed { shown = next }
        return shown
    }
}

extension AppQuestions {
    /// Clears what is over the window for a screen a command goes to: a question open there is
    /// left, as its Cancel leaves it.
    func clear(_ root: UIViewController) {
        leave()
        root.presentedViewController?.dismiss(animated: false)
    }

    /// Clears what is over the window for the place the app has gone to by itself, a launch from
    /// outside or a reminder chosen: what the app itself has open stays over it, and a question
    /// that came with it, asked over a sheet that goes, is asked again.
    func clear(_ root: UIViewController, keepingWhat asker: PhoneAsker, _ sheets: AppSheets?) {
        guard let presented = root.presentedViewController, presented !== asker.prompt, sheets?.shows(presented) != true else { return }
        presented.dismiss(animated: false) { [weak self] in self?.askAgain() }
    }
}

extension UIBarButtonItem {
    /// Undo or Redo for a navigation bar: the system's arrows, named in words for VoiceOver.
    /// Words would take the bar's room from the title, which is then clipped at large text sizes.
    static func undo(_ action: @escaping () -> Void) -> UIBarButtonItem {
        arrow("arrow.uturn.backward", name: Commands.title("undo"), action)
    }

    static func redo(_ action: @escaping () -> Void) -> UIBarButtonItem {
        arrow("arrow.uturn.forward", name: Commands.title("redo"), action)
    }

    private static func arrow(_ symbol: String, name: String, _ action: @escaping () -> Void) -> UIBarButtonItem {
        let item = UIBarButtonItem(image: UIImage(systemName: symbol), primaryAction: UIAction { _ in action() })
        item.accessibilityLabel = name
        // Shown with the name when a button is pressed and held, for those who read the arrows
        // with Large Content Viewer.
        item.title = name
        return item
    }
}

extension PhoneAsker: QuestionAsking {
    func withdraw() {
        next = nil
        guard let prompt else { return }
        self.prompt = nil
        guard let over = prompt.presentingViewController, !prompt.isBeingDismissed else { return }
        going = true
        over.dismiss(animated: true) { [weak self] in
            guard let self else { return }
            going = false
            let next = self.next
            self.next = nil
            next?()
        }
    }

    /// Asks in `prompt`, over whatever is in front, once the prompt before it has gone: a day's
    /// sheet stays up until the app has taken the day, and what comes next is asked over what the
    /// sheet was over, never over the sheet, whose going would take it along. `otherwise` where
    /// there is nothing to ask over.
    private func ask(in prompt: UIViewController, otherwise: @escaping () -> Void) {
        withdraw()
        self.prompt = prompt
        let ask = { [weak self] in
            guard let self, let front else { return otherwise() }
            front.present(prompt, animated: true)
        }
        if going { next = ask } else { ask() }
    }

    func tell(title: String, _ sentence: String) {
        front?.showFailure(sentence, title: title)
    }

    func confirm(title: String, message: String, yes: String, destructive: Bool, answered: @escaping (Bool) -> Void) {
        let alert = UIAlertController(title: title, message: message, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: Wording.cancel, style: .cancel) { _ in answered(false) })
        alert.addAction(UIAlertAction(title: yes, style: destructive ? .destructive : .default) { _ in answered(true) })
        ask(in: alert) { answered(false) }
    }

    func text(title: String, label: String, initial: String, hint: String, problem: String?, yes: String, syntax: LumennaApp.Syntax?, day: String?, secret: Bool, answered: @escaping (String?) -> Void) {
        // A day (Go to Day, Another Day): the line, and the system's calendar beside it. Asked
        // again after a refusal, the sheet still up says why, the typing kept.
        if let day {
            if let open = dayPicker, open.isOpen, !open.model.waiting {
                open.model.askAgain(problem: problem, answered: answered)
                return
            }
            let picker = DayPickerViewController(
                title: title, label: label, hint: hint, typed: initial, problem: problem,
                day: day, device: core.app.device, yes: yes, answered: answered
            )
            dayPicker = picker
            ask(in: UINavigationController(rootViewController: picker)) { answered(nil) }
            return
        }
        let message = [problem, hint.isEmpty ? nil : hint].compactMap { $0 }.joined(separator: "\n\n")
        // The filter language completes, which an alert's field cannot: a sheet of its own.
        if let syntax {
            let question = CompletingQuestionViewController(
                core: core, title: title, label: label, initial: initial, message: message, yes: yes, syntax: syntax, answered: answered
            )
            ask(in: UINavigationController(rootViewController: question)) { answered(nil) }
            return
        }
        let alert = UIAlertController(title: title, message: message.isEmpty ? nil : message, preferredStyle: .alert)
        alert.addTextField { field in
            field.text = initial
            field.placeholder = label
            field.accessibilityLabel = label
            field.autocapitalizationType = secret ? .none : .sentences
            field.isSecureTextEntry = secret
            field.clearButtonMode = .whileEditing
        }
        alert.addAction(UIAlertAction(title: Wording.cancel, style: .cancel) { _ in answered(nil) })
        let answer = UIAlertAction(title: yes, style: .default) { [weak alert] _ in
            answered(alert?.textFields?.first?.text ?? "")
        }
        alert.addAction(answer)
        // Return answers, as in the system's own text alerts; what it does is never destructive.
        alert.preferredAction = answer
        ask(in: alert) { answered(nil) }
    }

    func pick(title: String, offered: [Offered], yes: String, answered: @escaping (Picked) -> Void) {
        let items = offered.map { AppItem(key: $0.id, title: $0.title, detail: $0.detail, depth: $0.depth, level: $0.level, reason: $0.reason, swatch: $0.swatch) }
        let picker = ChoicePicker(core: core, title: title, items: items, chosen: { id in
            answered(.chose(id))
        }, cancelled: { answered(.cancelled) })
        ask(in: UINavigationController(rootViewController: picker)) { answered(.cancelled) }
    }

    func choose(title: String, message: String, answers: [(id: String, title: String)], destructive: Bool, answered: @escaping (String?) -> Void) {
        let sheet = UIAlertController(title: title, message: message, preferredStyle: .actionSheet)
        for answer in answers {
            sheet.addAction(UIAlertAction(title: answer.title, style: destructive ? .destructive : .default) { _ in answered(answer.id) })
        }
        sheet.addAction(UIAlertAction(title: Wording.cancel, style: .cancel) { _ in answered(nil) })
        sheet.popoverPresentationController?.sourceView = front?.view
        ask(in: sheet) { answered(nil) }
    }
}
