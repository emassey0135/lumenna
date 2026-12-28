import UIKit
import XCTest
@testable import Lumenna

/// The one-line entry quick add and a saved filter's query are typed in. Text is put in it as the
/// keyboard and a paste put it: over the selection, the delegate asked first.
@MainActor
final class LineEntryTests: XCTestCase {
    private var window: UIWindow!
    private var entry: LineEntry!
    private var submitted: [String] = []
    private var changes = 0

    override func setUp() async throws {
        entry = LineEntry(name: "Task")
        entry.submitted = { [weak self] in self?.submitted.append(self?.entry.text ?? "") }
        entry.changed = { [weak self] in self?.changes += 1 }
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 300, height: 300))
        window.addSubview(entry)
        window.isHidden = false
    }

    override func tearDown() async throws { window.isHidden = true }

    /// As the keyboard and a paste put text in: the delegate asked first.
    private func put(_ text: String) {
        if entry.textView(entry, shouldChangeTextIn: entry.selectedRange, replacementText: text) { entry.insertText(text) }
    }

    func testLinesPastedAreJoinedIntoOneInPlaceOfWhatIsSelectedAndNothingIsSubmitted() {
        put("call the bank\nabout the loan\r\n")
        XCTAssertEqual(entry.text, "call the bank about the loan")
        XCTAssertEqual(submitted, [], "what was pasted is there to be looked over first")
        XCTAssertEqual(changes, 1, "and read back")

        entry.selectedRange = (entry.text as NSString).range(of: "the bank")
        put("Ana\n")
        XCTAssertEqual(entry.text, "call Ana about the loan")
        XCTAssertEqual(submitted, [])
        XCTAssertEqual(changes, 2)
        put(" today")
        XCTAssertEqual(entry.text, "call Ana today about the loan", "the cursor is after what was pasted")
    }

    func testReturnSubmitsTheLineAsItStands() {
        put("call the bank")
        put("\n")
        XCTAssertEqual(submitted, ["call the bank"])
        XCTAssertEqual(entry.text, "call the bank")
    }
}
