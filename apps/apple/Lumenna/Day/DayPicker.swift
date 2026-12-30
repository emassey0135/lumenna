import LumennaApp
import SwiftUI
import UIKit

/// Choosing a day (`DayAsked`): a line for one in the core's words ("next friday", "12 October"),
/// and the system's own calendar under it, which fills it, in a sheet.
struct DayPickerScreen: View {
    @ObservedObject var model: DayAsked
    @AccessibilityFocusState private var refused: Bool

    var body: some View {
        // Scrolls, so the calendar is still reached under the field at the largest sizes.
        ScrollView {
            VStack(alignment: .leading, spacing: 8) {
                // Wraps rather than scrolling sideways at large sizes, as every line here does.
                TextField(model.label, text: $model.typed, axis: .vertical)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .accessibilityLabel(model.label)
                    // What it takes, said by VoiceOver as the hint and shown beneath for sight.
                    .accessibilityHint(model.hint)
                    .takesTouchesAround()
                    .onChange(of: model.typed) { _, text in
                        // Return, which a wrapping field takes as a new line, goes there.
                        guard text.contains("\n") else { return }
                        model.typed = text.replacingOccurrences(of: "\n", with: "")
                        model.go()
                    }
                Divider()
                FormParts.caption(model.hint)
                    .accessibilityHidden(true)
                if let problem = model.problem {
                    Text(problem)
                        .font(.footnote)
                        .foregroundStyle(Color.warningLabel)
                        .fixedSize(horizontal: false, vertical: true)
                        .accessibilityFocused($refused)
                }
                LinePicker(.day, line: model.label, text: $model.typed, device: model.device, opensOn: model.opensOn, calendar: true)
                    .tint(Color.lumennaTint)
                    .padding(.top, 8)
            }
            .padding()
        }
        .onChange(of: model.refusals, initial: true) { _, _ in
            // Refused: VoiceOver goes to why, once it is on screen.
            if model.problem != nil { DispatchQueue.main.async { refused = true } }
        }
    }
}

/// A day asked for, as a sheet: the SwiftUI screen under UIKit's bar, with Cancel and the
/// question's own answer button.
final class DayPickerViewController: UIHostingController<DayPickerScreen>, UIAdaptivePresentationControllerDelegate {
    let model: DayAsked

    init(title: String, label: String, hint: String, typed: String, problem: String?, day: String, device: LumennaApp.Device, yes: String, answered: @escaping (String?) -> Void) {
        let model = DayAsked(label: label, hint: hint, typed: typed, problem: problem, day: day, device: device, answered: answered)
        self.model = model
        super.init(rootView: DayPickerScreen(model: model))
        self.title = title
        navigationItem.leftBarButtonItem = UIBarButtonItem(
            systemItem: .cancel, primaryAction: UIAction { [weak self] _ in
                self?.model.cancel()
                self?.dismiss(animated: true)
            }
        )
        let go = UIBarButtonItem(title: yes, primaryAction: UIAction { [weak model] _ in model?.go() })
        go.style = .done
        navigationItem.rightBarButtonItem = go
    }

    @available(*, unavailable)
    required dynamic init?(coder: NSCoder) { fatalError("not used") }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        // Swiped away, the question is cancelled, as Cancel cancels it.
        navigationController?.presentationController?.delegate = self
    }

    func presentationControllerDidDismiss(_ presentationController: UIPresentationController) {
        model.cancel()
    }

    /// Whether it is still up, to be asked again in place.
    var isOpen: Bool { view.window != nil && !(navigationController?.isBeingDismissed ?? true) }
}
