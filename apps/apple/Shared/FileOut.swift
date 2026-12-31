#if !os(watchOS)
import Foundation
import LumennaApp
import WebKit
#if os(macOS)
import AppKit
#else
import UIKit
#endif

#if os(iOS)
extension UIWindowScene {
    /// The window what the app hands over goes over: the one whose screen it is for, else the one in front.
    static var asking: UIWindowScene? {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        return scenes.first { $0 === AppModel.asking } ?? scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
    }
}
#endif

/// A file the app made that no screen asked for by itself (`AppModel.file`), taken where it is for: an
/// event for somebody else to the system's own share sheet, or the Mac's share menu, by the file it is,
/// since every app that takes a calendar file takes it so; a page to the system's print dialog; and a
/// file to keep, a braille one, to where the person says.
@MainActor
enum FileOut {
    /// Takes `file`, over the window `model` draws.
    static func take(_ file: LumennaApp.SaveFile, from model: AppModel) {
        switch file.purpose {
        case .print: Printing.print(file, from: model)
        case .share: if let url = written(file, from: model) { share(url, from: model) }
        case .keep: keep(file, from: model)
        }
    }

    #if os(macOS)
    /// The window it goes over: the one its screen is on, else, where that is put away, the one in front.
    fileprivate static func window(_ model: AppModel) -> NSWindow? {
        if let own = model.window, own.isVisible { return own }
        return NSApp.mainWindow ?? NSApp.keyWindow
    }
    #endif

    /// `file` in a folder of its own, so that it goes by its own name whatever else is under way; said why
    /// where it cannot be.
    private static func written(_ file: LumennaApp.SaveFile, from model: AppModel) -> URL? {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("sharing-\(UUID().uuidString)", isDirectory: true)
        let url = folder.appendingPathComponent(file.name)
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            try Data(file.bytes).write(to: url)
            return url
        } catch {
            failed(file, error, from: model)
            return nil
        }
    }

    private static func failed(_ file: LumennaApp.SaveFile, _ error: Error, from model: AppModel) {
        Announcer.say(LumennaApp.couldNotSave(what: file.name, reason: error.localizedDescription), from: model)
    }

    #if os(macOS)
    private static func share(_ url: URL, from model: AppModel) {
        guard let window = window(model), let content = window.contentView else { return }
        // Beside the row it is of, where the keyboard is, else under the window's middle.
        let list = window.firstResponder as? NSTableView
        let row = list.map { $0.selectedRow >= 0 ? $0.rect(ofRow: $0.selectedRow) : $0.visibleRect }
        let picker = NSSharingServicePicker(items: [url])
        picker.show(relativeTo: row ?? NSRect(x: content.bounds.midX, y: content.bounds.midY, width: 1, height: 1), of: list ?? content, preferredEdge: .minY)
    }

    private static func keep(_ file: LumennaApp.SaveFile, from model: AppModel) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = file.name
        panel.canCreateDirectories = true
        let save: (NSApplication.ModalResponse) -> Void = { response in
            guard response == .OK, let url = panel.url else { return }
            // The panel already asked about replacing a file that was there.
            do { try Data(file.bytes).write(to: url, options: .atomic) } catch { failed(file, error, from: model) }
        }
        if let window = window(model) { panel.beginSheetModal(for: window, completionHandler: save) } else { panel.begin(completionHandler: save) }
    }
    #else
    /// What is in front in the window `model` draws, to put a sheet over.
    fileprivate static func front(_ model: AppModel) -> UIViewController? {
        let scene = model.scene ?? .asking
        var front = (scene?.windows.first { $0.isKeyWindow } ?? scene?.windows.first)?.rootViewController
        while let next = front?.presentedViewController, !next.isBeingDismissed { front = next }
        return front
    }

    /// The middle of `view`, for an iPad's popover to be from.
    fileprivate static func middle(_ view: UIView) -> CGRect { CGRect(x: view.bounds.midX, y: view.bounds.midY, width: 1, height: 1) }

    private static func share(_ url: URL, from model: AppModel) {
        guard let front = front(model), let view = front.view else { return }
        let sheet = UIActivityViewController(activityItems: [url], applicationActivities: nil)
        sheet.completionWithItemsHandler = { _, _, _, _ in try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
        sheet.popoverPresentationController?.sourceView = view
        sheet.popoverPresentationController?.sourceRect = middle(view)
        sheet.popoverPresentationController?.permittedArrowDirections = []
        front.present(sheet, animated: true)
    }

    /// Into Files, or wherever else a provider offers. What it was made from is the system's to clear.
    private static func keep(_ file: LumennaApp.SaveFile, from model: AppModel) {
        guard let url = written(file, from: model) else { return }
        front(model)?.present(UIDocumentPickerViewController(forExporting: [url]), animated: true)
    }
    #endif
}

/// A page of the core's, laid out by the system's web view, which runs nothing in it, for the system's
/// own print dialog. The view is kept while the page loads and prints: nothing else holds it.
@MainActor
private final class Printing: NSObject, WKNavigationDelegate {
    private static var under: Set<Printing> = []

    private let web: WKWebView
    private let name: String
    private let model: AppModel

    static func print(_ page: LumennaApp.SaveFile, from model: AppModel) { under.insert(Printing(page, from: model)) }

    private init(_ page: LumennaApp.SaveFile, from model: AppModel) {
        self.model = model
        let runningNothing = WKWebViewConfiguration()
        runningNothing.defaultWebpagePreferences.allowsContentJavaScript = false
        // As wide as a sheet, about, so that what is worked out before it prints is near what it prints.
        web = WKWebView(frame: CGRect(x: 0, y: 0, width: 612, height: 792), configuration: runningNothing)
        name = (page.name as NSString).deletingPathExtension
        super.init()
        web.navigationDelegate = self
        web.loadHTMLString(String(decoding: page.bytes, as: UTF8.self), baseURL: nil)
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        #if os(macOS)
        // The page's own margins are the sheet's.
        let info = NSPrintInfo.shared.copy() as? NSPrintInfo ?? NSPrintInfo()
        (info.topMargin, info.bottomMargin, info.leftMargin, info.rightMargin) = (0, 0, 0, 0)
        let operation = web.printOperation(with: info)
        operation.jobTitle = name
        // A web view's has no size of its own, and prints nothing without one.
        operation.view?.frame = web.bounds
        guard let window = FileOut.window(model) else { return done() }
        operation.runModal(for: window, delegate: self, didRun: #selector(printed(_:success:contextInfo:)), contextInfo: nil)
        #else
        let printing = UIPrintInteractionController.shared
        let info = UIPrintInfo(dictionary: nil)
        info.jobName = name
        info.outputType = .general
        printing.printInfo = info
        printing.printFormatter = web.viewPrintFormatter()
        let done: UIPrintInteractionController.CompletionHandler = { [weak self] _, _, _ in self?.done() }
        if UIDevice.current.userInterfaceIdiom == .pad, let view = FileOut.front(model)?.view {
            printing.present(from: FileOut.middle(view), in: view, animated: true, completionHandler: done)
        } else {
            printing.present(animated: true, completionHandler: done)
        }
        #endif
    }

    /// Lets go of the page.
    private func done() { Self.under.remove(self) }

    /// Not loaded, there is nothing to print.
    func webView(_: WKWebView, didFail _: WKNavigation!, withError _: Error) { done() }

    #if os(macOS)
    @objc private func printed(_: NSPrintOperation, success _: Bool, contextInfo _: UnsafeMutableRawPointer?) { done() }
    #endif
}
#endif
