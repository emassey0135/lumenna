"""The planner, as a screen reader is given it."""

import json
import os
import unittest
from urllib.parse import unquote
from pathlib import Path

from harness import Atspi, Session, pump

# A block over the whole day is happening now whenever the tests run.
SEED = [
    ("task", "add", "Write the report"),
    ("block", "add", "All day", "--at", "00:00", "--minutes", "1440"),
]


class DrawnDayTest(unittest.TestCase):
    """The day to scale, over the list or beside it: nothing to a screen reader, so it is pressed by
    where it is, from the list's own place."""

    def test_a_block_is_put_in_hand_dragged_and_opened_where_it_is_drawn(self):
        session = Session([("block", "add", "Deep work", "--at", "9:00", "--minutes", "60", "--date", "tomorrow")])
        self.addCleanup(session.close)
        # From the corner of the screen, so that a place in the window is one on the screen.
        session.press("Super+Up", wait=1)
        session.press("Control+1", "Control+Page_Down", wait=1)
        session.press("Home", wait=0.5)
        self.assertNotIn("Deep work", session.focus())
        tree = session.focused()
        while tree.get_role() != Atspi.Role.TREE:
            tree = tree.get_parent()
        # Once the window, made as large as the screen, is laid out: on a slow machine it was measured before.
        at, before = tree.get_extents(Atspi.CoordType.WINDOW), None
        for _ in range(10):
            if before and (at.x, at.y, at.width, at.height) == before:
                break
            before = (at.x, at.y, at.width, at.height)
            pump(1)
            at = tree.get_extents(Atspi.CoordType.WINDOW)
        # Over the list, as tall as it is; it opens an hour before the block, an hour being four lines.
        top, across = at.y - 8 - at.height, at.x + at.width // 2
        mouse = session.keyboard
        mouse.point(across, top + 80)
        # Until it is there to press: it is drawn, and scrolled to its place, a while after the list on a
        # slow machine. Far enough apart to be presses each alone.
        for _ in range(5):
            for down in (True, False):
                mouse.button(down)
            pump(2)
            if "Deep work" in session.focus():
                break
        self.assertIn("Deep work", session.focus())
        mouse.drag(across, top + 140)
        pump(1)
        self.assertRegex(session.focus(), r"(9:[45]|10:)\d+.*Deep work.*1 hour")
        self.assertEqual(session.said(within=0)[-1:], ["Changed block Deep work"])
        session.press("Control+z", wait=1)
        self.assertIn("9:00", session.focus())
        # Escape puts it back where it was.
        mouse.point(across, top + 80)
        mouse.button(True)
        for _ in range(5):
            mouse._notify("NotifyPointerMotionRelative", "(dd)", 0.0, 8.0)
            pump(0.05)
        session.press("Escape")
        mouse.button(False)
        pump(1)
        self.assertIn("9:00", session.focus())
        mouse.point(across, top + 80)
        for down in (True, False, True, False):
            mouse.button(down)
        pump(1.5)
        self.assertIn("Deep work", session.active_window())


class FilesTest(unittest.TestCase):
    """What the app makes for paper and for somebody else."""

    def setUp(self):
        self.session = Session([("block", "add", "Dinner", "--at", "23:00", "--minutes", "30", "--kind", "event")])
        self.addCleanup(self.session.close)
        self.session.press("Control+1", wait=1.5)

    def wait_for_file_dialog(self):
        """Where to save a file is asked by the desktop's portal, in a window of its own."""
        for _ in range(100):
            apps = [Atspi.get_desktop(0).get_child_at_index(at) for at in range(Atspi.get_desktop(0).get_child_count())]
            windows = [app.get_child_at_index(at).get_name() for app in apps if app for at in range(app.get_child_count())]
            if "Export" in windows:
                self.session.press("Escape")
                return
            pump(0.1)
        self.fail(f"nothing asks where to save: {windows}")

    def test_a_page_opens_in_the_browser_and_a_braille_file_asks_where_to_go(self):
        self.session.press("Control+p")
        self.session.wait_for_window("Print")
        self.session.said(within=0)
        self.session.press("Return")
        self.assertIn("Opened in your browser, to print from there", self.session.said())
        opened = (Path(os.environ["LUMENNA_HEADLESS"]) / "opened").read_text().splitlines()[-1]
        page = Path(unquote(opened.removeprefix("file://")))
        self.assertRegex(page.name, r"^Lumenna \d{4}-\d\d-\d\d\.html$")
        self.assertIn("Dinner", page.read_text())
        self.assertEqual(page.parent.stat().st_mode & 0o77, 0, "its folder is its user's alone")
        self.session.press("Control+p")
        self.session.wait_for_window("Print")
        # After the day, the week and the month to print, the day as braille.
        self.session.press("Down", "Down", "Down")
        self.assertIn("a braille file, to emboss", self.session.focus())
        self.session.press("Return")
        self.wait_for_file_dialog()

    def test_an_event_shared_asks_where_to_go_as_there_is_no_share_sheet(self):
        dinner = next(row for row in range(8) if "Dinner" in self.session.focus() or self.session.press("Down"))
        self.assertLess(dinner, 7)
        self.session.press("Shift+F10")
        for _ in range(20):
            if self.session.menu_item().startswith("Share Event"):
                break
            self.session.press("Down")
        self.assertTrue(self.session.menu_item().startswith("Share Event"), self.session.menu_item())
        self.session.press("Return")
        self.wait_for_file_dialog()


class DayTest(unittest.TestCase):
    def setUp(self):
        self.session = Session(SEED)
        self.block = json.loads(self.session.lum("block", "list", "--json"))["rows"][0]["id"]
        self.task = json.loads(self.session.lum("task", "list", "--json"))["rows"][0]["id"]
        self.session.lum("assign", self.task, "--block", self.block, "--minutes", "45")
        self.session.press("Control+1", wait=1.5)
        self.session.said(within=0)

    def tearDown(self):
        self.session.close()

    def test_the_day_opens_on_the_block_happening_now(self):
        focus = self.session.focus()
        self.assertIn("All day", focus)
        self.assertIn("now, 1 task assigned' level 1", focus)

    def test_the_summary_comes_first(self):
        self.session.press("Home")
        self.assertIn("1 block", self.session.focus())

    def test_a_sitting_sits_under_its_block(self):
        self.session.press("Down")
        self.assertEqual(self.session.focus(), "[tree item] 'Write the report, planned for 45 minutes' level 2 1 of 1")

    def test_mark_done_on_a_sitting_toggles_its_task(self):
        self.session.press("Down")
        self.session.press("Control+k", wait=1)
        self.assertEqual(self.session.said(), ["Completed Write the report"])
        self.session.press("Control+k", wait=1)
        self.assertEqual(len(self.session.said()), 1)
        self.assertIn("Write the report", self.session.lum("task", "list"))

    def test_space_on_a_sitting_starts_pauses_and_resumes_its_timer(self):
        self.session.press("Down", "space")
        self.assertEqual(self.session.said(), ["Started timer"])
        self.assertIn("in progress", self.session.focus())
        self.session.press("space")
        said = self.session.said()
        self.assertEqual(len(said), 1)
        self.assertTrue(said[0].startswith("Paused timer"), said)
        self.assertIn("paused", self.session.focus())
        self.session.press("space")
        self.assertEqual(self.session.said(), ["Resumed timer"])
        self.assertIn("in progress", self.session.focus())

    def test_stop_in_a_running_sittings_menu_ends_the_sitting(self):
        self.session.press("Down", "space", "Shift+F10")
        self.assertIn("[menu item]", self.session.focus())
        self.session.press("Down", "Return", wait=1)
        said = self.session.said()
        self.assertEqual(len(said), 2, said)
        self.assertNotIn("in progress", self.session.focus())
        self.assertNotIn("paused", self.session.focus())

    def edit_block(self):
        self.session.press("Return")
        # A block that does not repeat is changed whole, so its form says no more.
        self.session.wait_for_window("Change All day")

    def test_the_block_form_sends_a_flag_set_apart_from_the_kind(self):
        self.edit_block()
        # Past All day, the start and its clock, hours and minutes.
        self.session.press(*["Tab"] * 9)
        self.assertEqual(self.session.focus(), "[check box] 'Anchored, never moved when the day slips'")
        self.session.press("space", "Alt+v", wait=1)
        self.assertEqual(self.session.said(), ["Changed block All day"])
        self.assertIn("anchored", self.session.focus())
        self.assertIn("anchored: yes", self.session.lum("block", "show", self.block))

    def test_a_new_kind_brings_its_own_flags(self):
        self.edit_block()
        # Past All day, the start and its clock, hours and minutes, to the kind.
        self.session.press(*["Tab"] * 6, "space", "Down", "Return", "Tab")
        self.assertEqual(self.session.focus(), "[check box] 'Takes tasks'", "a break takes no tasks")
        self.session.press("Alt+v", wait=1)
        shown = self.session.lum("block", "show", self.block)
        self.assertIn("kind: break", shown)
        self.assertIn("takes tasks: no", shown)

    def test_one_days_form_holds_only_what_a_day_can_change(self):
        self.session.lum("block", "edit", self.block, "--repeat", "every day")
        self.session.press("Shift", wait=1.5)
        self.session.press("Return")
        self.session.wait_for_alert()
        self.assertEqual(self.session.focus(), "[button] 'Cancel'", "Cancel is the default")
        self.session.tab_to("Today Only")
        self.session.press("Return")
        self.session.wait_for_window("Change All day, This Day Only")
        # Past the start and its clock, hours and minutes.
        self.session.press(*["Tab"] * 8)
        self.assertEqual(self.session.focus(), "[check box] 'Anchored, never moved when the day slips'")
        for field in ["Place", "Time to get there, in minutes", "Link to join"]:
            self.session.press("Tab")
            self.assertEqual(self.session.focus(), f"[text] '{field}'")
        self.session.press("Tab")
        self.assertEqual(self.session.focus(), "[button] 'Cancel'", "no days, repetition, filter, colour or notes")
        self.session.press("Alt+w", "Alt+v", wait=1)
        self.assertIn("changed for this day", self.session.focus())
        self.assertIn("anchored: no", self.session.lum("block", "show", self.block), "every other day as it was")

    def starts_at(self):
        return Atspi.Text.get_text(self.session.find("text", "Starts at"), 0, -1)

    def test_a_new_blocks_start_follows_its_day_until_it_is_changed(self):
        # Today's start depends on the hour; another day's is when the day starts, 8:00.
        self.session.press("Control+Shift+n")
        self.session.wait_for_window("New Block")
        self.session.press("Alt+d", "Control+a")
        self.session.type("tomorrow")
        self.assertEqual(self.starts_at(), "08:00")
        self.session.press("Alt+a", "Control+a")
        self.session.type("10:15")
        self.session.press("Alt+d", "Control+a")
        self.session.type("in 3 days")
        self.assertEqual(self.starts_at(), "10:15", "a start the person chose stays")

    def test_a_new_blocks_day_and_start_have_gtks_pickers_beneath_their_lines(self):
        self.session.press("Control+Shift+n")
        self.session.wait_for_window("New Block")
        # The calendar is a pointer's: Tab goes past it to All day, then the start's line.
        self.assertIsNotNone(self.session.find("grouping", "Choose a Day"))
        self.session.press("Alt+d", "Tab")
        self.assertEqual(self.session.focus(), "[check box] 'All day, at no set time'")
        self.session.press("Tab")
        self.assertEqual(self.session.focus(), "[text] 'Starts at'")
        self.session.press("Control+a")
        self.session.type("09:30")
        # The clock beneath the line follows it, and fills it as it turns.
        self.session.press("Tab")
        self.assertIn("'Hours'", self.session.focus())
        self.session.press("Up", wait=0.5)
        self.assertEqual(self.starts_at(), "10:30")
        self.session.press("Tab", "Down", wait=0.5)
        self.assertIn("'Minutes'", self.session.focus())
        self.assertEqual(self.starts_at(), "10:29")

    def test_a_blocks_tasks_from_completes_as_the_lists_filter_does(self):
        self.session.lum("project", "add", "Work")
        self.session.press("Control+Shift+n")
        self.session.wait_for_window("New Block")
        self.session.press("Alt+f")
        self.assertEqual(self.session.focus(), "[text] 'Tasks from'")
        self.session.type("#W")
        # Down offers what fits at the cursor, as in the list's filter, and puts it in.
        self.session.press("Down", wait=1)
        self.assertTrue(self.session.focus().startswith("[menu item] "), self.session.focus())
        self.assertEqual(self.session.menu_item(), "Work, project")
        self.session.press("Return", wait=1)
        self.assertEqual(self.session.focus(), "[text] 'Tasks from'")
        self.assertEqual(Atspi.Text.get_text(self.session.find("text", "Tasks from"), 0, -1), "#Work")

    def test_a_blocks_colour_is_one_of_the_palettes(self):
        self.edit_block()
        # Its mnemonic opens the list: No colour, then red, orange, yellow, green and teal.
        self.session.press("Alt+c", *["Down"] * 5, "Return", wait=1)
        self.assertEqual(self.session.focus(), "[toggle button] 'Colour'")
        self.session.press("Alt+v", wait=1)
        self.assertIn("colour: teal", self.session.lum("block", "show", self.block))

    def test_a_blocks_energy_then_is_a_choice_that_is_read_back(self):
        self.edit_block()
        # Not Rated, then best hours and worst.
        self.session.press("Alt+y", "Down", "Return", wait=1)
        self.assertEqual(self.session.focus(), "[toggle button] 'Energy then'")
        self.session.press("Alt+v", wait=1)
        self.assertEqual(self.hours(), "best")
        # Opened again it holds what was saved, so saving something else leaves it.
        self.edit_block()
        self.session.press("Alt+o")
        self.session.type("x")
        self.session.press("BackSpace")
        self.session.press("Alt+m", "End")
        self.session.type(" long")
        self.session.press("Alt+v", wait=1)
        self.assertEqual(self.hours(), "best")

    def hours(self):
        return json.loads(self.session.lum("block", "show", self.block, "--json")).get("hours")

    def test_a_block_form_refused_again_says_why_again(self):
        self.edit_block()
        self.session.press("Alt+a", "Control+a")
        self.session.type("noon-ish")
        for _ in range(2):
            self.session.press("Alt+v")
            self.session.wait_for_alert()
            self.session.press("Return")
            self.session.wait_for_window("Change All day")

    def test_a_block_longer_than_a_day_is_refused_in_the_form_which_stays_as_typed(self):
        self.edit_block()
        # Past All day, the start and its clock.
        self.session.press(*["Tab"] * 5)
        self.assertEqual(self.session.focus(), "[text] 'Lasts, in minutes'")
        self.session.press("Control+a")
        self.session.type("1441")
        self.session.press("Alt+v")
        self.assertEqual(self.session.wait_for_alert(), "A block can last at most 24 hours")
        self.session.press("Return")
        self.session.wait_for_window("Change All day")
        self.assertEqual(self.session.focus(), "[text] 'Lasts, in minutes'")

    def test_a_new_block_with_no_time_of_day_asks_how_many_days(self):
        self.session.press("Control+Shift+n")
        self.session.wait_for_window("New Block")
        self.session.type("Conference")
        # Alt+L is the length shown: in minutes, then once it is all day, in days.
        self.session.press("Alt+l")
        self.assertEqual(self.session.focus(), "[text] 'Lasts, in minutes'")
        self.session.press("Alt+s", wait=1)
        self.assertEqual(self.session.focus(), "[text] 'Lasts, in days'", "focus was in what went")
        self.session.press("Shift+Tab")
        self.assertEqual(self.session.focus(), "[check box] 'All day, at no set time' checked", "in place of its start")
        self.session.press("Alt+a", "Alt+l", "Control+a")
        self.assertEqual(self.session.focus(), "[text] 'Lasts, in days'")
        self.session.type("3")
        self.session.press("Alt+p")
        self.session.type("Smith Hall")
        self.session.press("Return", wait=1)
        self.assertIn("All day, Conference, day 1 of 3", self.session.focus())
        self.assertIn("at Smith Hall", self.session.focus())

    def test_a_block_made_all_day_from_its_starts_clock_leaves_focus_on_how_many_days(self):
        self.edit_block()
        # Past All day and the start, to its clock's hours.
        self.session.press(*["Tab"] * 3)
        self.assertIn("spin", self.session.focus())
        self.session.press("Alt+s", wait=1)
        self.assertEqual(self.session.focus(), "[text] 'Lasts, in days'")

    def run_on_block(self, action, *edit):
        """Edits the block, then picks `action` from its row's menu; what was said of it."""
        self.session.lum("block", "edit", self.block, *edit)
        self.session.press("Shift", wait=1.5)
        self.session.said(within=0)
        self.session.press("Shift+F10")
        for _ in range(20):
            if self.session.menu_item() == action:
                break
            self.session.press("Down")
        self.session.press("Return", wait=1.5)
        return self.session.said()

    def opened(self, address):
        """Whether the desktop's browser (headless.sh) was opened with `address`."""
        written = Path(os.environ["LUMENNA_HEADLESS"]) / "opened"
        for _ in range(50):
            if written.exists() and address in written.read_text().split():
                return True
            pump(0.1)
        return False

    def test_a_meeting_opens_in_the_browser(self):
        self.assertEqual(self.run_on_block("Join Meeting", "--link", "meet.example.com/abc"), [])
        self.assertTrue(self.opened("https://meet.example.com/abc"))

    def test_a_place_opens_in_the_browser_where_there_are_no_maps(self):
        self.assertEqual(self.run_on_block("Open in Maps", "--location", "Smith Hall"), [])
        self.assertTrue(self.opened("https://www.google.com/maps/search/?api=1&query=Smith%20Hall"))

    def test_a_number_nothing_here_calls_says_so(self):
        self.assertEqual(self.run_on_block("Call to Join", "--link", "tel:+15551234"), ["Nothing on this device can open tel:+15551234."])

    def test_a_blocks_emoji_is_a_line_of_its_own_after_the_colour(self):
        self.edit_block()
        # One line, which GNOME's own picker (Ctrl+.) fills: the app keeps no set of emoji.
        self.session.press("Alt+o", wait=1)
        self.assertEqual(self.session.focus(), "[text] 'Emoji'")

    def test_a_blocks_own_field_is_a_line_of_its_form(self):
        self.session.lum("block", "edit", self.block, "--field", "Trainer=Sam")
        self.session.press("Shift", wait=1.5)
        self.edit_block()
        self.assertEqual(Atspi.Text.get_text(self.session.find("text", "Trainer"), 0, -1), "Sam")
        self.assertTrue(self.session.find("text", "Another field"))

    def test_delete_on_a_sitting_takes_it_out_of_the_block(self):
        self.session.press("Down", "Delete")
        self.assertIn("nothing assigned", self.session.focus())
        self.assertEqual(len(self.session.said()), 1)

    def test_the_next_day_says_its_summary(self):
        self.session.press("Control+Page_Down")
        said = self.session.said()
        self.assertEqual(len(said), 1)
        self.assertTrue(said[0].startswith("Tomorrow"), said)
        self.assertIn("Tomorrow – Lumenna", [w.get_name() for w in self.session.find_all("frame")])

    def test_a_sitting_shows_its_task_in_the_details(self):
        self.session.press("Down", "F6")
        self.assertEqual(self.session.focus(), "[text] 'Title'")

    def test_the_task_menu_is_named_for_the_details_task_while_focus_is_there(self):
        self.session.press("Down")
        self.session.lum("task", "done", self.task)
        self.session.press("Shift", wait=2.5)
        self.session.press("F6")
        self.assertEqual(self.session.focus(), "[text] 'Title'")
        self.session.said(within=0)
        # File, Edit, View, Task.
        self.session.open_menu(3)
        self.assertEqual(self.session.menu_item(), "Mark Not Done")
        self.session.press("Return", wait=1)
        self.assertEqual(self.session.said(), ["Uncompleted Write the report"])
        self.assertIn("Write the report", self.session.lum("task", "list"))

    def test_last_nights_block_is_todays_until_it_ends_and_its_form_changes_the_day_it_started(self):
        from datetime import datetime, timedelta

        now = datetime.now()
        yesterday = (now - timedelta(days=1)).strftime("%Y-%m-%d")
        # A day long from an hour later than now, yesterday: under way until then today.
        start = f"{now.hour + 1:02}:00" if now.hour < 23 else "23:59"
        self.session.lum("block", "rm", self.block)
        self.session.lum("block", "add", "Night shift", "--at", start, "--minutes", "1440", "--date", yesterday,
                         "--repeat", "every day", "--until", yesterday)
        self.session.press("Shift", wait=2.5)
        self.session.press("Home", "Down")
        self.assertIn("Night shift", self.session.focus())
        self.session.press("Return")
        self.session.wait_for_alert()
        self.session.tab_to("Yesterday Only")
        self.session.press("Return")
        self.session.wait_for_window("Change Night shift, This Day Only")
        self.session.press("Alt+a", "Control+a")
        # Never the start it has, which in the day's last hour is 23:59.
        self.session.type("23:58")
        self.session.press("Alt+v", wait=1)
        plan = json.loads(self.session.lum("plan", yesterday, "--json"))
        block = next(block for block in plan["blocks"] if block["title"] == "Night shift")
        self.assertEqual((block["date"], block["start"], block["changed_for_this_day"]), (yesterday, "23:58", True))


if __name__ == "__main__":
    unittest.main()
