"""The tray icon's menu, as a tray's host asks for it over D-Bus."""

import json
import unittest

from harness import Session, pump

from gi.repository import Gio, GLib


class TrayTest(unittest.TestCase):
    def setUp(self):
        self.session = Session([
            ("block", "add", "All day", "--at", "00:00", "--minutes", "1440"),
            ("task", "add", "Write the report"),
        ])
        self.addCleanup(self.session.close)
        rows = lambda *what: json.loads(self.session.lum(*what, "--json"))["rows"]
        self.session.lum("assign", rows("task", "list")[0]["id"], "--block", rows("block", "list")[0]["id"], "--minutes", "45")
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)

    def call(self, method, arguments):
        name = f"org.kde.StatusNotifierItem-{self.session.process.pid}-1"
        return self.bus.call_sync(name, "/MenuBar", "com.canonical.dbusmenu", method, arguments, None, 0, -1, None).unpack()

    def menu(self):
        """The menu's items by their labels, each with its number, in order."""
        _, (_, _, items) = self.call("GetLayout", GLib.Variant("(iias)", (0, -1, ["label"])))
        return {item[1]["label"].replace("_", ""): item[0] for item in items if item[1].get("label")}

    def wait_for(self, start, there=True):
        """The menu once it has an item starting with `start`, or once it has none."""
        for _ in range(50):
            menu = self.menu()
            if any(label.startswith(start) for label in menu) == there:
                return menu
            pump(0.2)
        raise AssertionError(f"{start!r} {'never came' if there else 'stayed'}: {list(self.menu())}")

    def press(self, menu, start):
        number = next(number for label, number in menu.items() if label.startswith(start))
        self.call("Event", GLib.Variant("(isvu)", (number, "clicked", GLib.Variant("i", 0), 0)))

    def test_a_running_timer_can_be_paused_or_stopped_from_the_tray(self):
        menu = self.wait_for("Start Timer")
        self.assertFalse([label for label in menu if label.startswith("Pause Timer")], "nothing runs to pause")
        self.session.said(within=0)
        self.press(menu, "Start Timer")
        menu = self.wait_for("Pause Timer")
        labels = list(menu)
        self.assertTrue(labels[labels.index("Pause Timer") + 1].startswith("Stop Timer"), labels)
        self.session.said(within=0)
        self.press(menu, "Pause Timer")
        self.wait_for("Pause Timer", there=False)
        said = self.session.said()
        self.assertEqual(len(said), 1, said)
        self.assertTrue(said[0].startswith("Paused timer"), said)


if __name__ == "__main__":
    unittest.main()
