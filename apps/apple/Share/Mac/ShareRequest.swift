import AppKit
import LumennaApp

/// Lumenna in the Mac's share menus: the app opens in front with quick add on what was shared, read
/// back there before it is added. It shows nothing itself, though a share menu's extension has to be a
/// view controller, and reaches no store: the direct download's is outside the sandbox every extension
/// runs in.
@objc(ShareRequest)
final class ShareRequest: NSViewController {
    override func loadView() { view = NSView() }

    override func beginRequest(with context: NSExtensionContext) {
        super.beginRequest(with: context)
        let items = context.inputItems
        Task { @MainActor in
            let shared = await SharedFromApp(items)
            let link = LumennaApp.captureLink(title: shared.title, text: shared.text, address: shared.address)
            // Waited for: the extension goes as its request completes, and an opening not yet asked for with it.
            if let url = URL(string: link) { _ = try? await NSWorkspace.shared.open(url, configuration: NSWorkspace.OpenConfiguration()) }
            context.completeRequest(returningItems: nil)
        }
    }
}
