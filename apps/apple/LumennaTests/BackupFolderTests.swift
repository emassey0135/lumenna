import LumennaApp
import XCTest
@testable import Lumenna

/// The folder a person picks for backups, on a device whose system lets the app into it by a
/// bookmark alone.
@MainActor
final class BackupFolderTests: XCTestCase {
    private var core: Core!
    private var folder: URL!

    override func setUp() async throws {
        setenv("LUMENNA_TEST_PROFILE", "unit-\(UUID().uuidString)", 1)
        core = try Core()
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("Backups \(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: folder)
    }

    private func settle(_ done: () -> Bool) {
        let deadline = Date().addingTimeInterval(5)
        while !done(), Date() < deadline { RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.05)) }
    }

    private var setting: String? { try? core.app.device.settings(key: "backup-dir").settings.first?.value }

    func testAFolderPickedForBackupsIsWhereTheyGo() throws {
        let model = SettingsModel(core: core)
        settle { !model.settings.isEmpty }
        XCTAssertTrue(model.settings.contains { $0.key == "backup-dir" }, "the phone lists the folder")
        model.documentPicker(UIDocumentPickerViewController(forOpeningContentTypes: [.folder]), didPickDocumentsAt: [folder])
        settle { setting == folder.path }
        XCTAssertEqual(setting, folder.path)
        model.backUpNow()
        settle { (try? FileManager.default.contentsOfDirectory(atPath: folder.path).isEmpty) == false }
        XCTAssertFalse(try FileManager.default.contentsOfDirectory(atPath: folder.path).isEmpty, model.failure ?? "")
    }

    func testAFolderMovedSinceItWasPickedIsFollowed() throws {
        BackupFolder.chosen(folder)
        _ = try core.app.device.setSetting(key: "backup-dir", value: folder.path)
        let moved = folder.deletingLastPathComponent().appendingPathComponent("Moved \(UUID().uuidString)", isDirectory: true)
        try FileManager.default.moveItem(at: folder, to: moved)
        defer { try? FileManager.default.removeItem(at: moved) }
        BackupFolder.letGo()
        BackupFolder.resume(core.app.device)
        XCTAssertEqual(setting.map { URL(fileURLWithPath: $0).lastPathComponent }, moved.lastPathComponent)
    }

    func testAFolderOfAnotherSettingIsLeftAlone() throws {
        BackupFolder.chosen(folder)
        BackupFolder.letGo()
        let before = setting
        BackupFolder.resume(core.app.device)
        XCTAssertEqual(setting, before, "the default folder is still where they go")
    }
}
