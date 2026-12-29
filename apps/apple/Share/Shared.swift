import Foundation
import UniformTypeIdentifiers

/// What another app shares, as the share sheet hands it over: what it calls it, the text of it, and
/// a page's address. Making a quick-add line of the three is the core's (`records::links`).
struct SharedFromApp {
    var title = ""
    var text = ""
    var address = ""

    init(_ items: [Any]) async {
        for item in items.compactMap({ $0 as? NSExtensionItem }) {
            title = title.isEmpty ? item.attributedTitle?.string ?? "" : title
            text = text.isEmpty ? item.attributedContentText?.string ?? "" : text
            for provider in item.attachments ?? [] {
                if address.isEmpty, let url = await Self.url(of: provider), !url.isFileURL {
                    address = url.absoluteString
                } else if text.isEmpty, let plain = await Self.plain(of: provider) {
                    text = plain
                }
            }
        }
    }

    // A Mac hands over an address, and some apps their text, as the bytes of it.
    private static func url(of provider: NSItemProvider) async -> URL? {
        let item = try? await provider.loadItem(forTypeIdentifier: UTType.url.identifier)
        return item as? URL ?? (item as? Data).flatMap { URL(dataRepresentation: $0, relativeTo: nil) }
    }

    private static func plain(of provider: NSItemProvider) async -> String? {
        let item = try? await provider.loadItem(forTypeIdentifier: UTType.plainText.identifier)
        return item as? String ?? (item as? Data).flatMap { String(data: $0, encoding: .utf8) }
    }
}
