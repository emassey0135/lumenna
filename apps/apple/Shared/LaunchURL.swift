import Foundation
import LumennaApp

/// A link into Lumenna (`lumenna_records::links`) under the scheme each app registers
/// (`CFBundleURLTypes`): what another app opens, and what a widget opens its own app with
/// (`widgetURL`). The app is handed it whole as `ShellEvent.launch`, so what a link does is the
/// core's.
enum LaunchURL {
    /// The URL that opens the app on launch `id`.
    static func of(_ id: String) -> URL {
        URL(string: LumennaApp.launchLink(launch: id))!
    }

    /// What `url` hands the app, if it is a link into Lumenna rather than a file.
    static func launch(in url: URL) -> String? {
        url.isFileURL ? nil : url.absoluteString
    }
}
