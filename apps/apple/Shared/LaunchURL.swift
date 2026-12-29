import Foundation
import LumennaApp

/// A link into Lumenna (`lumenna_records::links`) under the scheme each app registers
/// (`CFBundleURLTypes`): what another app opens, and what a widget opens its own app with
/// (`widgetURL`). The app is handed it whole as `ShellEvent.launch`, so what a link does is the
/// core's. A file opened with the app comes the same way.
enum LaunchURL {
    /// The URL that opens the app on launch `id`.
    static func of(_ id: String) -> URL {
        URL(string: LumennaApp.launchLink(launch: id))!
    }

    /// What `url` asks of the app: what a link into Lumenna says, or a calendar file opened with it,
    /// read here. Null for a file that cannot be read, after `refused` has said why.
    static func launch(in url: URL, refused: (String) -> Void) -> Launch? {
        guard url.isFileURL else { return .core(url.absoluteString) }
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        do {
            let bytes = try Data(contentsOf: url)
            // iOS copies each file into the app's Inbox, which is the app's to empty.
            if url.deletingLastPathComponent().lastPathComponent == "Inbox" { try? FileManager.default.removeItem(at: url) }
            return .file(name: url.lastPathComponent, bytes: bytes)
        } catch {
            refused(LumennaApp.couldNotRead(what: url.lastPathComponent, reason: error.localizedDescription))
            return nil
        }
    }
}
