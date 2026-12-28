import Foundation
import LumennaApp

/// The backup folder the person chose, reachable again at every launch where the system lets the
/// app into it only until it quits: on the iPhone and iPad, and in the Mac's App Store edition.
/// The choice is kept as a security-scoped bookmark (in the app's own defaults: this device's, as
/// the folder setting is) and taken up again before the first backup. The Mac's direct download is
/// not sandboxed and reaches the folder by its path, as `lum` does, so it keeps nothing here.
///
/// The default folder needs none of this: beside the profile, in the App Group's container.
enum BackupFolder {
    #if os(iOS) || APP_STORE
    private static let key = "BackupFolderBookmark"
    /// The path the bookmark was made for, which the folder setting has while it is the one chosen.
    private static let pathKey = "BackupFolderPath"
    /// The folder the app is in now, let go of when another is chosen. Taken up from the queue
    /// backups run on, and chosen on the main thread.
    private static var holding: URL?
    private static let lock = NSLock()

    #if os(iOS)
    // Every bookmark of a picked folder is security-scoped there.
    private static let making: URL.BookmarkCreationOptions = []
    private static let taking: URL.BookmarkResolutionOptions = []
    #else
    private static let making: URL.BookmarkCreationOptions = .withSecurityScope
    private static let taking: URL.BookmarkResolutionOptions = .withSecurityScope
    #endif
    #endif

    /// `url` was chosen for backups in the system's picker: kept for the launches to come.
    static func chosen(_ url: URL) {
        #if os(iOS) || APP_STORE
        lock.withLock { keep(url) }
        #endif
    }

    /// Before a backup: back into the folder chosen, if the setting still has it. One moved or
    /// renamed since, or whose path the system gave anew, is where the backups go from then on.
    /// It may wait on a folder in the cloud, so never on the main thread.
    static func resume(_ device: LumennaApp.Device) {
        #if os(iOS) || APP_STORE
        lock.withLock {
            guard holding == nil, let bookmark = UserDefaults.standard.data(forKey: key),
                  let setting = try? device.settings(key: "backup-dir").settings.first?.value,
                  setting == UserDefaults.standard.string(forKey: pathKey) ?? setting
            else { return }
            var stale = false
            guard let url = try? URL(resolvingBookmarkData: bookmark, options: taking, relativeTo: nil, bookmarkDataIsStale: &stale) else {
                return
            }
            hold(url)
            guard stale || url.path != setting else { return }
            keep(url)
            if url.path != setting { _ = try? device.setSetting(key: "backup-dir", value: url.path) }
        }
        #endif
    }

    #if os(iOS) || APP_STORE
    /// Into the folder first: on iOS its bookmark can be made only from inside it.
    private static func keep(_ url: URL) {
        hold(url)
        guard let bookmark = try? url.bookmarkData(options: making, includingResourceValuesForKeys: nil, relativeTo: nil) else { return }
        UserDefaults.standard.set(bookmark, forKey: key)
        UserDefaults.standard.set(url.path, forKey: pathKey)
    }

    /// Out of the folder, as the app is once it quits.
    static func letGo() {
        lock.withLock {
            holding?.stopAccessingSecurityScopedResource()
            holding = nil
        }
    }

    private static func hold(_ url: URL) {
        guard url != holding else { return }
        holding?.stopAccessingSecurityScopedResource()
        holding = url.startAccessingSecurityScopedResource() ? url : nil
    }
    #endif
}
