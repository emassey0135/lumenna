import AppKit
import LumennaApp
import SwiftUI
import UniformTypeIdentifiers

/// Settings, in the Mac's own shape: a window of tabs, opened with ⌘,.
final class SettingsWindowController: NSWindowController {
    private let tabs: NSTabViewController

    init(core: Core) {
        let tabs = NSTabViewController()
        self.tabs = tabs
        tabs.tabStyle = .toolbar
        let model = SettingsModel(core: core)
        SettingsPage.width = Self.width(fitting: model.pages.map(\.title))
        // The core's pages, in its order and words; what each draws beyond its settings is this
        // app's: the login item and the shortcuts on General, the device list on Devices.
        tabs.tabViewItems = model.pages.map { page in
            let controller: NSViewController = switch page.id {
            case "general": HostedForm(page.title, rootView: GeneralSettings(model: model))
            // With a status line of its own: what the app says of a device, a refusal included.
            case "devices": StatusLineController(content: DevicesViewController(core: core), app: core.app)
            default: HostedForm(page.title, rootView: SettingsPageForm(model: model, id: page.id))
            }
            // The window takes its size from the page shown. With none, it kept the tab view
            // controller's own 500 points, narrower than the pages: their controls at the right
            // lay outside the window, and the tabs overflowed into a menu all the same.
            controller.preferredContentSize = NSSize(width: SettingsPage.width, height: Self.height)
            let item = NSTabViewItem(viewController: controller)
            item.identifier = page.id
            item.label = page.title
            item.image = NSImage(systemSymbolName: Self.symbol(page.id), accessibilityDescription: page.title)
            return item
        }
        let window = NSWindow(contentViewController: tabs)
        window.title = Commands.title("settings")
        window.identifier = NSUserInterfaceItemIdentifier("settings")
        window.styleMask = [.titled, .closable]
        super.init(window: window)
        model.window = window
    }

    /// How tall every page is, as the window always was; a longer page scrolls.
    private static let height: CGFloat = 500

    /// A page width at which the toolbar shows every tab, never narrower than 520: each tab is
    /// its label (or its symbol, if wider) with the toolbar's padding around it. The core adds
    /// pages (Energy made seven), and one the toolbar has no room for goes into an overflow
    /// menu with no name, where VoiceOver no longer finds it among the tabs.
    private static func width(fitting titles: [String]) -> CGFloat {
        let font = NSFont.systemFont(ofSize: NSFont.smallSystemFontSize)
        let tabs = titles.reduce(CGFloat(0)) { sum, title in
            sum + max(32, (title as NSString).size(withAttributes: [.font: font]).width) + 36
        }
        return max(520, ceil(tabs + 40))
    }

    /// Each page's toolbar symbol, by what the page is.
    private static func symbol(_ page: String) -> String {
        switch page {
        case "general": "gearshape"
        case "planning": "calendar"
        case "energy": "bolt.heart"
        case "reminders": "bell"
        case "devices": "laptopcomputer.and.iphone"
        case "backups": "externaldrive"
        case "export": "square.and.arrow.up"
        case "accounts": "person.crop.circle"
        case "hooks": "bolt.horizontal"
        default: "circle"
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not used") }

    /// Shows the page `id` (the core's), wherever it sits among the tabs.
    func show(_ id: String) {
        let index = tabs.tabView.indexOfTabViewItem(withIdentifier: id)
        if index != NSNotFound { tabs.selectedTabViewItemIndex = index }
    }
}

extension SettingsModel {
    // MARK: - Shortcuts from anywhere

    func shortcutDescription(_ kind: HotKeys.Kind) -> String {
        HotKeys.description(kind)
    }

    func recordShortcut(_ kind: HotKeys.Kind) {
        guard let window else { return }
        HotKeys.record(kind, on: window) { [weak self] in self?.objectWillChange.send() }
    }

    func toggleShortcut(_ kind: HotKeys.Kind) {
        objectWillChange.send()
        HotKeys.set(kind, to: HotKeys.shortcut(kind) == nil ? kind.standard : nil)
        Announcer.say(LumennaApp.shortcutChanged(name: kind.name, described: HotKeys.shortcut(kind)?.description))
    }

    // MARK: - Opening at login

    /// Opening at login, as the app offers it among this device's settings, in its words: the
    /// system holds its value, which the app asks it to change (`LoginItem`).
    var openingAtLogin: LumennaApp.Setting? {
        settings.first { $0.key == "background" }
    }

    // MARK: - Claude Desktop

    #if !APP_STORE
    /// Hands Claude Desktop the extension that runs this app's `lum`, which it asks before adding. To
    /// Claude Desktop by name: other apps say they open any file at all.
    func addToClaudeDesktop() {
        let file: URL
        do {
            file = URL(fileURLWithPath: try LumennaApp.claudeDesktopExtension())
        } catch {
            failure = error.sentence
            return
        }
        let unopened = Wording.claudeDesktopUnopened
        guard let claude = NSWorkspace.shared.urlForApplication(withBundleIdentifier: "com.anthropic.claudefordesktop") else {
            failure = unopened
            return
        }
        NSWorkspace.shared.open([file], withApplicationAt: claude, configuration: NSWorkspace.OpenConfiguration()) { _, error in
            DispatchQueue.main.async {
                if error == nil { Announcer.say(Wording.claudeDesktopOpening) } else { self.failure = unopened }
            }
        }
    }
    #endif

    // MARK: - Files

    func chooseBackupFolder() {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.canCreateDirectories = true
        panel.prompt = Wording.backUpHere
        panel.message = Wording.folder.intro
        guard let window else { return }
        panel.beginSheetModal(for: window) { response in
            guard response == .OK, let url = panel.url else { return }
            BackupFolder.chosen(url)
            self.set("backup-dir", url.path)
        }
    }

    /// Writes an export, as the app makes it, where the person chooses. It holds the present
    /// state only, nothing from the trash.
    func export(_ format: LumennaApp.ExportFormat) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = exportName(format)
        panel.canCreateDirectories = true
        // What a shell's own file dialogs ask, the core's.
        panel.message = Wording.files.saveIn
        guard let window else { return }
        panel.beginSheetModal(for: window) { response in
            guard response == .OK, let url = panel.url else { return }
            self.exporting(format) { made in
                do {
                    // The panel already asked about replacing an existing file. Whole or not at all,
                    // the way the sandbox allows: the core's `saveFile` writes beside it first.
                    try Data(made.bytes).write(to: url, options: .atomic)
                } catch {
                    self.failure = error.localizedDescription
                }
            }
        }
    }

    /// Reads a file in; the core tells what it is.
    func importFile() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = Wording.importableExtensions.map { UTType(filenameExtension: $0) ?? .data }
        panel.prompt = Wording.`import`
        panel.message = Wording.files.`import`
        guard let window else { return }
        panel.beginSheetModal(for: window) { response in
            guard response == .OK, let url = panel.url else { return }
            self.importFile(at: url)
        }
    }

}

struct GeneralSettings: View {
    @ObservedObject var model: SettingsModel
    /// The shortcuts' words, the core's. Its caption is about a PC's keys, so the Mac keeps its
    /// own, about Control-Command and VoiceOver.
    private let words = Wording.hotkeys

    var body: some View {
        Form {
            if let login = model.openingAtLogin {
                Section {
                    Labelled(login.title) {
                        Toggle(login.title, isOn: Binding(
                            get: { model.values[login.key] == "true" },
                            set: { model.set(login.key, $0 ? "true" : "false") }
                        ))
                    }
                    FormParts.caption(login.hint)
                }
            }
            if let page = model.page("general") {
                let others = model.settings(on: page).filter { $0.key != model.openingAtLogin?.key }
                if !others.isEmpty {
                    Section { ForEach(others, id: \.key) { SettingControl(model: model, setting: $0) } }
                }
            }
            Section {
                ForEach(HotKeys.Kind.allCases, id: \.self) { kind in
                    Named(kind.name) {
                        HStack {
                            // Whole: the buttons squeezed it to "Control-Comma…".
                            Text(model.shortcutDescription(kind)).fixedSize()
                            Button(words.change + "…") { model.recordShortcut(kind) }
                                .accessibilityLabel(LumennaApp.changeShortcutFor(name: kind.name))
                            let toggle = HotKeys.shortcut(kind) == nil ? words.turnOn : words.turnOff
                            Button(toggle) { model.toggleShortcut(kind) }
                                .accessibilityLabel("\(toggle), \(kind.name)")
                        }
                    }
                }
            } header: {
                FormParts.heading(words.heading)
            } footer: {
                Text(Wording.macHotkeysCaption)
                    .font(.footnote).foregroundStyle(Color.quietLabel)
            }
            #if !APP_STORE
            if let buttons = model.page("general")?.buttons, !buttons.isEmpty {
                Section { PageButtons(model: model, buttons: buttons) }
            }
            #endif
        }
        .modifier(SettingsPage(model: model))
    }
}
