import LumennaApp
import SwiftUI
import UIKit

/// Lumenna in the share sheet: quick add on what was shared, read back before it is added as quick
/// add always is. A share extension cannot open its app, so this is a form of its own, over the
/// store the app keeps in the App Group.
@objc(ShareViewController)
final class ShareViewController: UIViewController {
    override func viewDidLoad() {
        super.viewDidLoad()
        let model = ShareModel { [weak self] in self?.extensionContext?.completeRequest(returningItems: nil) }
        let form = UIHostingController(rootView: ShareView(model: model))
        addChild(form)
        form.view.frame = view.bounds
        form.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(form.view)
        form.didMove(toParent: self)
        let items = extensionContext?.inputItems ?? []
        Task { @MainActor in
            let shared = await SharedFromApp(items)
            model.text = LumennaApp.capturedLine(title: shared.title, text: shared.text, address: shared.address)
            model.ready = true
        }
    }
}

/// The line as it stands, read back by the core from the store, which is opened for each asking and
/// closed again (`GlanceStore`): iOS ends an extension suspended with a file of the group's open.
@MainActor
final class ShareModel: ObservableObject {
    @Published var text = "" {
        didSet { if text != oldValue { read() } }
    }
    /// Whether what was shared is in the line: nothing is typed over before it is.
    @Published var ready = false
    @Published private(set) var said = ""
    @Published private(set) var canAdd = false
    @Published private(set) var refused = false

    private let close: () -> Void
    private var reading: Task<Void, Never>?

    init(close: @escaping () -> Void) {
        self.close = close
    }

    /// Reads the line back, once typing rests.
    private func read() {
        reading?.cancel()
        canAdd = false
        let line = text
        reading = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(150))
            guard !Task.isCancelled else { return }
            let read = await ShareModel.onStore { try $0.readLine(text: line, style: Clock.style) }
            guard !Task.isCancelled, let self else { return }
            switch read {
            case let .success(read): show(read.readback, refused: read.hasErrors, canAdd: !read.hasErrors)
            case let .failure(error): show(error.sentence, refused: true, canAdd: false)
            }
        }
    }

    private func show(_ said: String, refused: Bool, canAdd: Bool) {
        (self.said, self.refused, self.canAdd) = (said, refused, canAdd)
    }

    /// Adds the line, then writes what the widgets show and arms its reminders, the app perhaps not
    /// running; and says what was added, before the share sheet goes and takes the words with it.
    func add() {
        guard canAdd else { return }
        reading?.cancel()
        canAdd = false
        let line = text
        Task {
            let until = Instant.rfc3339(Date().addingTimeInterval(Reminders.window))
            let added = await ShareModel.onStore { device -> (LumennaApp.Change, LumennaApp.DueReminders?) in
                let change = try device.addTask(text: line)
                try? GlanceFile(device: device)?.writeNow()
                return (change, try? device.upcomingReminders(until: until))
            }
            switch added {
            case let .failure(error):
                show(error.sentence, refused: true, canAdd: true)
            case let .success((change, upcoming)):
                if let upcoming {
                    let left = await Reminders.arm(upcoming)
                    _ = await ShareModel.onStore { try $0.remindersHandedOver(until: until, left: left) }
                }
                GlanceFile.reload()
                await Self.say(([change.announcement] + change.notices).joined(separator: " "))
                close()
            }
        }
    }

    func cancel() {
        close()
    }

    private nonisolated static func onStore<T>(_ body: @escaping (LumennaApp.Device) throws -> T) async -> Result<T, Error> {
        await Task.detached { Result { try body(try GlanceStore.open(AppGroup.store)) } }.value
    }

    /// Says `sentence` with VoiceOver, returning once it has been said.
    private static func say(_ sentence: String) async {
        guard UIAccessibility.isVoiceOverRunning else { return }
        UIAccessibility.post(notification: .announcement, argument: sentence)
        await withTaskGroup(of: Void.self) { group in
            group.addTask {
                for await _ in NotificationCenter.default.notifications(named: UIAccessibility.announcementDidFinishNotification) { return }
            }
            group.addTask { try? await Task.sleep(for: .seconds(6)) }
            await group.next()
            group.cancelAll()
        }
    }
}

struct ShareView: View {
    @ObservedObject var model: ShareModel
    @FocusState private var typing: Bool

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField(Wording.quickAdd.label, text: $model.text, prompt: Text(Wording.quickAdd.example), axis: .vertical)
                        .focused($typing)
                        .disabled(!model.ready)
                        // The prompt takes the label's place, and is not read once the line holds something.
                        .accessibilityLabel(Wording.quickAdd.label)
                } footer: {
                    Text(model.said).foregroundStyle(model.refused ? AnyShapeStyle(.red) : AnyShapeStyle(.secondary))
                }
            }
            .navigationTitle(Wording.quickAdd.title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(Wording.quickAdd.cancel, action: model.cancel) }
                ToolbarItem(placement: .confirmationAction) { Button(Wording.quickAdd.add, action: model.add).disabled(!model.canAdd) }
            }
            .onChange(of: model.ready) { typing = true }
        }
    }
}
