"""More than one window: each with a place of its own, over the one app."""

import unittest

from gi.repository import Gio, GLib

from harness import Session, _walk, pump
from test_sidebar import SEED, Places


class WindowsTest(Places):
    def setUp(self):
        self.session = Session(SEED)
        self.session.said(within=0)

    def tearDown(self):
        self.session.close()

    def open_on_work(self):
        """Opens the project Work in a window of its own from its place's menu, the first left on it."""
        self.go_to("Work")
        self.choose("Open in New Window")
        self.wait_for_windows(2)
        self.session.wait_for_window("Work – Lumenna")

    def windows(self):
        app = self.session.app
        return sorted(app.get_child_at_index(at).get_name() for at in range(app.get_child_count()))

    def wait_for_windows(self, many):
        for _ in range(100):
            if len(self.windows()) == many:
                return
            pump(0.1)
        self.fail(f"{self.windows()} are open, not {many}")

    def test_a_place_opened_in_a_new_window_leaves_the_first_where_it_goes(self):
        self.open_on_work()
        # The first goes elsewhere, and this one stays.
        self.session.press("F6")
        self.session.press("Control+1")
        self.session.wait_for_window("Today – Lumenna")
        self.assertIn("Work – Lumenna", self.windows())

    def test_what_a_window_does_is_said_there_and_shown_in_every_other(self):
        self.open_on_work()
        self.assertIn("Write the report", self.session.focus())
        self.session.press("space", wait=1)
        said = self.session.said()
        self.assertEqual(len(said), 1, said)
        self.assertIn("Write the report", said[0])
        # The other shows the same project, without the task done in it.
        for index in range(self.session.app.get_child_count()):
            window = self.session.app.get_child_at_index(index)
            rows = []
            _walk(window, lambda a: rows.append(a.get_name()) if a.get_role_name() == "tree item" else None)
            self.assertFalse([row for row in rows if row.startswith("Write the report")], rows)

    def test_a_task_added_in_a_window_goes_in_the_place_it_shows(self):
        self.open_on_work()
        self.session.press("Control+n")
        self.session.wait_for_window("New Task")
        self.session.type("Ring the plumber")
        self.session.press("Return")
        self.session.wait_for_window("Work – Lumenna")
        self.assertIn("Ring the plumber", self.session.lum("task", "list", "#Work"))

    def test_a_new_window_opens_where_this_one_is_and_closing_it_leaves_the_app(self):
        self.go_to("Tasks")
        pump(0.5)
        self.session.press("Control+Shift+w")
        self.wait_for_windows(2)
        self.assertEqual(self.windows(), ["Tasks – Lumenna", "Tasks – Lumenna"])
        # Closed for good, where the first is only hidden.
        pump(1)
        self.session.press("Control+w")
        self.wait_for_windows(1)
        self.assertIsNone(self.session.process.poll())
        self.session.wait_for_window("Tasks – Lumenna")
        # And one opened after it works as the first did.
        self.session.press("Control+Shift+w")
        self.wait_for_windows(2)

    def test_a_new_window_keeps_the_task_in_hand_with_its_details(self):
        self.session.lum("task", "add", "Ring the plumber #Work")
        self.go_to("Work")
        pump(1)
        self.session.press("F6")
        self.session.press("Down")
        row = self.session.focus()
        self.assertIn("Ring the plumber", row)
        self.session.press("Control+Shift+w")
        self.wait_for_windows(2)
        pump(1)
        self.assertEqual(self.session.focus(), row)
        self.session.press("F6")
        self.assertIn("Title", self.session.focus())

    def test_another_day_opens_in_a_window_of_its_own(self):
        self.session.press("Control+Page_Down", wait=1)
        self.session.press("Control+Shift+w")
        self.wait_for_windows(2)
        first, second = self.windows()
        self.assertEqual(first, second)
        self.assertIn("Tomorrow", first)

    def close_from_outside(self, number):
        """Closes the app's window `number` though another window has focus, as a desktop's overview does:
        by its action on the bus."""
        bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        names = bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "ListNames",
                              None, None, Gio.DBusCallFlags.NONE, -1).unpack()[0]
        name = next(name for name in names if name.startswith("dev.emassey0135.Lumenna"))
        path = f"/{name.replace('.', '/').replace('-', '_')}/window/{number}"
        bus.call_sync(name, path, "org.gtk.Actions", "Activate", GLib.Variant("(sava{sv})", ("close-window", [], {})),
                      None, Gio.DBusCallFlags.NONE, 10000)

    def test_a_window_closed_under_its_dialog_takes_the_dialog_with_it(self):
        self.open_on_work()
        self.session.press("Control+n")
        self.session.wait_for_window("New Task")
        self.close_from_outside(2)
        self.wait_for_windows(1)
        # And the first still opens and closes its own.
        self.session.wait_for_window("Work – Lumenna")
        self.session.press("Control+n")
        self.session.wait_for_window("New Task")
        self.session.press("Escape")
        self.wait_for_windows(1)


if __name__ == "__main__":
    unittest.main()
