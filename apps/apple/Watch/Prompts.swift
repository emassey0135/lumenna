import LumennaApp
import SwiftUI

/// What could go at the end of a line the app reads — a project, a label, a date word —
/// offered once the line is entered, as the BTSpeak app offers it: on a watch the line is
/// typed or dictated on the system's own input screen, which takes no suggestions. Choosing
/// one puts it in place of what it completes. A section of its own, headed by what it offers, or
/// `inSection`, rows after a field of a form's section.
struct CompletionOffer: View {
    @EnvironmentObject private var core: Core
    @Binding var text: String
    let syntax: LumennaApp.Syntax
    var inSection = false

    var body: some View {
        if let offered, !offered.candidates.isEmpty {
            if inSection {
                rows(offered)
            } else {
                Section {
                    rows(offered)
                } header: {
                    FormParts.heading(offered.announcement.prefix(1).uppercased() + offered.announcement.dropFirst())
                }
            }
        }
    }

    private func rows(_ offered: LumennaApp.Completions) -> some View {
        ForEach(offered.candidates, id: \.text) { candidate in
            // "project Work", not "#Work": the sigil is punctuation VoiceOver may skip.
            Button(candidate.text) { text = Self.insert(candidate, into: text, at: offered) }
                .accessibilityLabel(candidate.label)
        }
    }

    private var offered: LumennaApp.Completions? {
        guard offersUnasked(text: text, syntax: syntax) else { return nil }
        return try? core.app.complete(text, cursor: UInt32(text.utf8.count), syntax: syntax)
    }

    static func insert(_ candidate: LumennaApp.Candidate, into text: String, at offered: LumennaApp.Completions) -> String {
        CompletionText.insert(candidate.text, into: text, start: offered.start, end: offered.end).text
    }
}

/// A line of text asked for, as the phone's prompts ask: what for, then the field, then
/// Save. With `syntax`, the core's completions follow the field.
struct TextPrompt: View {
    @Environment(\.dismiss) private var dismiss
    let title: String
    var message: String?
    var placeholder = ""
    var action = Wording.save
    var syntax: LumennaApp.Syntax?
    /// Whether it is hidden as it is entered (`Asking.secret`).
    var secret = false
    /// Whether an empty line is handed on: the core's questions take it, and refuse it
    /// themselves where they must.
    var allowsEmpty = false
    let done: (String) -> Void
    @State private var text: String

    init(
        _ title: String, message: String? = nil, initial: String = "", placeholder: String = "",
        action: String = Wording.save, syntax: LumennaApp.Syntax? = nil, secret: Bool = false, allowsEmpty: Bool = false, done: @escaping (String) -> Void
    ) {
        self.secret = secret
        self.allowsEmpty = allowsEmpty
        self.title = title
        self.message = message
        self.placeholder = placeholder
        self.action = action
        self.syntax = syntax
        self.done = done
        _text = State(initialValue: initial)
    }

    var body: some View {
        List {
            if let message {
                Text(message).font(.footnote)
            }
            // Named explicitly: with text in it, a field's title gives way to the text.
            let prompt = placeholder.isEmpty ? nil : example(placeholder)
            Group {
                if secret {
                    SecureField(title, text: $text, prompt: prompt)
                } else {
                    TextField(title, text: $text, prompt: prompt)
                }
            }
            .textInputAutocapitalization(.never)
            .accessibilityLabel(title)
            if let syntax {
                CompletionOffer(text: $text, syntax: syntax)
            }
            Button(action) {
                dismiss()
                done(text.trimmingCharacters(in: .whitespaces))
            }
            .disabled(!allowsEmpty && text.trimmingCharacters(in: .whitespaces).isEmpty)
        }
        .navigationTitle(title)
    }
}

/// A choice among several, each a button, as the phone's action sheets offer them.
struct ChoicePrompt: View {
    @Environment(\.dismiss) private var dismiss
    let title: String
    var message: String?
    /// Cancel first, before what cannot be taken back.
    var cancel = false
    let choices: [(String, () -> Void)]

    var body: some View {
        List {
            if let message {
                Text(message).font(.footnote)
            }
            if cancel {
                Button(Wording.cancel, role: .cancel) { dismiss() }
            }
            ForEach(Array(choices.enumerated()), id: \.offset) { _, choice in
                Button(choice.0) {
                    dismiss()
                    choice.1()
                }
            }
        }
        .navigationTitle(title)
    }
}

/// A sheet to show: a prompt or a choice, built when it is asked for.
final class Asked: Identifiable {
    let id = UUID()
    let view: AnyView
    /// What its closing without an answer means, if anything.
    var gone: (() -> Void)?
    /// Whether it is a screen the app has open (a reminder list, a form), which a question asked
    /// from it only covers, rather than a question itself.
    let stays: Bool

    init(_ view: some View, stays: Bool = false, gone: (() -> Void)? = nil) {
        self.view = AnyView(view)
        self.stays = stays
        self.gone = gone
    }
}
