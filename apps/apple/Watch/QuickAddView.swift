import LumennaApp
import SwiftUI

/// Quick add: the app's quick-add line (`ViewModel.line`), read back by the core before
/// anything is saved, as on every app. Dictation, Scribble and the keyboard all come with the
/// text field.
struct QuickAddView: View {
    @Environment(\.dismiss) private var dismiss
    @StateObject private var model: QuickAddModel
    /// Whether the line starts empty, whatever the place shown adds: from the places.
    private let fresh: Bool
    @State private var text = ""

    init(app: AppModel, fresh: Bool = false) {
        _model = StateObject(wrappedValue: QuickAddModel(app: app))
        self.fresh = fresh
    }

    var body: some View {
        List {
            // Named explicitly: with text in it, a field's title gives way to the text.
            TextField(QuickAddText.label, text: $text)
                .accessibilityLabel(QuickAddText.label)
                .onChange(of: text) { _, text in model.type(text) }
            // After the line is entered, what could finish its last word, beside it.
            CompletionOffer(text: $text, syntax: .quickAdd)
            if let refused = model.refused {
                Text(refused).font(.footnote).foregroundStyle(Color.warningLabel)
            } else if let readback = model.readback {
                // What will be saved, before anything is, the errors with it: a misheard date
                // is caught here.
                Text(readback).font(.footnote)
            }
            // The app adds it and says what it added; a line it refuses stays here with why.
            Button(QuickAddText.add) { model.add() }
                .disabled(!model.canAdd)
        }
        .navigationTitle(QuickAddText.title)
        .onAppear {
            model.finished = { dismiss() }
            // The line opens with what the place shown adds, there to be seen and changed.
            text = model.open(fresh: fresh)
        }
        .onDisappear { model.close() }
    }
}
