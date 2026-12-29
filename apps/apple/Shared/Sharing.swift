#if !os(watchOS)
import Foundation
import LumennaApp
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// A file for somebody else (`SaveFile.share`): an event, given to the system's own share sheet, or
/// the Mac's share menu, by the file it is, since every app that takes a calendar file takes it so.
@MainActor
enum Sharing {
    static func share(_ file: LumennaApp.SaveFile) {
        // Its own folder, so that it goes by its own name whatever else is being shared.
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("sharing-\(UUID().uuidString)", isDirectory: true)
        let url = folder.appendingPathComponent(file.name)
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try Data(file.bytes).write(to: url)
        } catch {
            return Announcer.say(LumennaApp.couldNotSave(what: file.name, reason: error.localizedDescription))
        }
        show(url)
    }

    #if os(macOS)
    private static func show(_ url: URL) {
        guard let window = NSApp.mainWindow ?? NSApp.keyWindow, let content = window.contentView else { return }
        // Beside the row it is of, where the keyboard is, else under the window's middle.
        let list = window.firstResponder as? NSTableView
        let row = list.map { $0.selectedRow >= 0 ? $0.rect(ofRow: $0.selectedRow) : $0.visibleRect }
        let picker = NSSharingServicePicker(items: [url])
        picker.show(relativeTo: row ?? NSRect(x: content.bounds.midX, y: content.bounds.midY, width: 1, height: 1), of: list ?? content, preferredEdge: .minY)
    }
    #else
    private static func show(_ url: URL) {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let scene = scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
        var front = scene?.windows.first { $0.isKeyWindow }?.rootViewController
        while let next = front?.presentedViewController, !next.isBeingDismissed { front = next }
        guard let front, let view = front.view else { return }
        let sheet = UIActivityViewController(activityItems: [url], applicationActivities: nil)
        sheet.completionWithItemsHandler = { _, _, _, _ in try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
        // An iPad's is a popover, and needs somewhere to be from.
        sheet.popoverPresentationController?.sourceView = view
        sheet.popoverPresentationController?.sourceRect = CGRect(x: view.bounds.midX, y: view.bounds.midY, width: 1, height: 1)
        sheet.popoverPresentationController?.permittedArrowDirections = []
        front.present(sheet, animated: true)
    }
    #endif
}
#endif
