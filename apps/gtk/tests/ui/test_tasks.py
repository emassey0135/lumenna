"""The task list and its tree, as a screen reader is given them."""

import datetime
import json
import os
import signal
import subprocess
import unittest

from harness import Atspi, Session, pump

SEED = [
    # The tree as added: these tests are about nesting and focus, not urgency.
    ("config", "set", "task-order", "added"),
    ("project", "add", "Work"),
    ("project", "add", "Reports", "--parent", "Work"),
    ("task", "add", "Buy milk"),
    ("task", "add", "Write the report p1 #Work"),
    ("task", "add", "Outline #Work"),
    ("task", "add", "Find sources #Work"),
]


class TaskListTest(unittest.TestCase):
    def setUp(self):
        self.session = Session(SEED)
        ids = {row["title"]: row["id"] for row in json.loads(self.session.lum("task", "list", "--json"))["rows"]}
        self.ids = ids
        self.session.lum("task", "move", ids["Outline"], "--parent", ids["Write the report"])
        self.session.lum("task", "move", ids["Find sources"], "--parent", ids["Write the report"])
        # Another process wrote those; the app notices within a second.
        self.session.press("Control+2", wait=1.5)
        self.session.said(within=0)

    def tearDown(self):
        self.session.close()

    def test_the_places_are_a_tree_with_levels_and_positions_among_siblings(self):
        self.session.press("Shift+F6", "Down", "Down")
        self.assertEqual(self.session.focus(), "[tree item] 'Inbox, 1 open task' level 2 1 of 2")
        self.session.press("Down")
        self.assertEqual(self.session.focus(), "[tree item] 'Work, 3 open tasks' level 2 2 of 2 expanded")
        # A subproject under its parent, not after the Inbox, which would nest it there.
        self.session.press("Down")
        self.assertEqual(self.session.focus(), "[tree item] 'Reports, no open tasks' level 3 1 of 1")

    def test_a_subtask_is_a_level_deeper_and_counted_among_its_own_siblings(self):
        self.assertEqual(self.session.focus(), "[tree item] 'Buy milk' level 1 1 of 2")
        self.session.press("Down")
        self.assertEqual(self.session.focus(), "[tree item] 'Write the report, priority 1, 0 of 2 subtasks done' level 1 2 of 2 expanded")
        self.session.press("Right")
        self.assertEqual(self.session.focus(), "[tree item] 'Outline, subtask' level 2 1 of 2")

    def test_typing_a_rows_first_letters_goes_to_it(self):
        # One letter goes to the next row starting with it, and again to the one after.
        self.session.press("o", wait=1.2)
        self.assertEqual(self.session.focus(), "[tree item] 'Outline, subtask' level 2 1 of 2")
        self.session.press("w", wait=1.2)
        self.assertEqual(self.session.focus(), "[tree item] 'Write the report, priority 1, 0 of 2 subtasks done' level 1 2 of 2 expanded")
        # Letters typed together are one prefix, a space in it included: Space there finds,
        # and never runs the row's Mark Done.
        self.session.type("buy m", wait=1.2)
        self.assertEqual(self.session.focus(), "[tree item] 'Buy milk' level 1 1 of 2")
        self.assertIn("Buy milk", self.session.lum("task", "list"))
        # Nothing starting so leaves focus where it is.
        self.session.press("z", wait=1.2)
        self.assertEqual(self.session.focus(), "[tree item] 'Buy milk' level 1 1 of 2")

    def test_left_collapses_then_goes_to_the_parent_and_right_expands(self):
        self.session.press("Down", "Down")
        self.session.press("Left")
        self.assertEqual(self.session.focus(), "[tree item] 'Write the report, priority 1, 0 of 2 subtasks done' level 1 2 of 2 expanded")
        self.session.press("Left")
        self.assertEqual(self.session.focus(), "[tree item] 'Write the report, priority 1, 0 of 2 subtasks done' level 1 2 of 2 collapsed")
        self.session.press("Right")
        self.assertEqual(self.session.focus(), "[tree item] 'Write the report, priority 1, 0 of 2 subtasks done' level 1 2 of 2 expanded")

    def test_space_completes_a_task_and_says_so_from_the_row_focus_moved_to(self):
        self.session.press("space")
        self.assertEqual(self.session.focus(), "[tree item] 'Write the report, priority 1, 0 of 2 subtasks done' level 1 1 of 1 expanded")
        self.assertEqual(self.session.said(), ["Completed Buy milk"])

    def test_undo_puts_the_task_back_and_focus_stays_where_it_was(self):
        self.session.press("space", "Control+z")
        self.assertEqual(self.session.focus(), "[tree item] 'Write the report, priority 1, 0 of 2 subtasks done' level 1 2 of 2 expanded")
        self.assertEqual(self.session.said(), ["Completed Buy milk", "Undid: Completed Buy milk"])

    def test_mark_done_from_the_details_keeps_the_task_and_toggles_it(self):
        self.session.press("Return")
        self.session.press("Control+k", wait=1)
        self.assertEqual(self.session.said(), ["Completed Buy milk"])
        self.assertEqual(self.session.focus(), "[text] 'Title'")
        self.assertEqual(Atspi.Text.get_text(self.session.focused(), 0, -1), "Buy milk")
        self.assertTrue(self.session.find("button", "Mark Not Done"))
        self.session.press("Control+k", wait=1)
        said = self.session.said()
        self.assertEqual(len(said), 1, said)
        self.assertIn("Buy milk", said[0])
        self.assertIn("Write the report", self.session.lum("task", "list"))
        self.assertIn("Buy milk", self.session.lum("task", "list"))

    def test_alt_enter_opens_the_details_as_gnome_opens_properties(self):
        self.session.press("Alt+Return")
        self.assertEqual(self.session.focus(), "[text] 'Title'")

    def test_f1_lists_every_key_by_group(self):
        self.session.press("F1")
        self.session.wait_for_window("Keyboard Shortcuts")
        self.assertEqual(self.session.focus(), "[tree item] 'File' level 1 1 of 7 expanded")
        self.session.press("Down")
        self.assertEqual(self.session.focus(), "[tree item] 'New Task, Ctrl+N' level 2 1 of 8")
        self.session.press("Escape")
        self.assertIn("Lumenna", self.session.active_window())

    def test_enter_opens_the_details_and_escape_comes_back(self):
        self.session.press("Return")
        self.assertEqual(self.session.focus(), "[text] 'Title'")
        self.session.press("Escape")
        self.assertEqual(self.session.focus(), "[tree item] 'Buy milk' level 1 1 of 2")

    def test_saving_the_details_sends_what_changed(self):
        self.session.press("Return", "End")
        self.session.type(" today")
        self.session.press("Return")
        self.assertIn("Buy milk today", self.session.lum("task", "list"))

    def test_a_field_of_ones_own_added_in_the_details_is_a_line_of_them(self):
        self.session.press("Return")
        for _ in range(20):
            if self.session.focus() == "[text] 'Another field'":
                break
            self.session.press("Tab")
        self.session.type("Client=Acme")
        self.session.press("Return", wait=1)
        self.assertEqual(self.session.said(), ["Set Client to Acme on Buy milk"])
        self.assertEqual(self.session.focus(), "[text] 'Another field'")
        client = self.session.find("text", "Client")
        self.assertEqual(Atspi.Text.get_text(client, 0, -1), "Acme")
        self.session.press("Shift+Tab")
        self.assertEqual(self.session.focus(), "[text] 'Client'")
        self.session.press("End")
        self.session.type(" Corp")
        self.session.press("Return", wait=1)
        self.assertEqual(self.session.said(), ["Set Client to Acme Corp on Buy milk"])

    def test_a_field_with_focus_keeps_it_as_another_is_added_elsewhere(self):
        milk = self.ids["Buy milk"]
        self.session.lum("task", "edit", milk, "--field", "Client=Acme")
        self.session.press("Shift", wait=1.5)
        self.session.press("Return")
        for _ in range(20):
            if self.session.focus() == "[text] 'Client'":
                break
            self.session.press("Tab")
        self.session.press("End")
        # One before it and one after it, by name.
        self.session.lum("task", "edit", milk, "--field", "Budget=500", "--field", "Dose=2")
        self.session.press("Shift", wait=1.5)
        self.assertEqual(self.session.focus(), "[text] 'Client'")
        self.assertTrue(self.session.find("text", "Budget"))
        self.session.type(" Corp")
        self.assertEqual(Atspi.Text.get_text(self.session.find("text", "Client"), 0, -1), "Acme Corp", "the cursor stayed")
        self.session.press("Return", "Shift+Tab", wait=1)
        self.assertEqual(self.session.focus(), "[text] 'Budget'")
        self.session.press("Tab", "Tab")
        self.assertEqual(self.session.focus(), "[text] 'Dose'")
        # The one it is in taken off elsewhere leaves focus on the line that adds one.
        self.session.lum("task", "edit", milk, "--field", "Dose=")
        self.session.press("Shift", wait=1.5)
        self.assertEqual(self.session.focus(), "[text] 'Another field'")

    def title(self):
        return Atspi.Text.get_text(self.session.find("text", "Title"), 0, -1)

    def test_the_details_opened_for_another_task_from_outside_show_and_change_that_one(self):
        self.session.press("Return")
        self.assertEqual(self.session.focus(), "[text] 'Title'")
        self.session.start_again("--launch", f"task:{self.ids['Write the report']}")
        self.session.press("Shift", wait=1.5)
        self.assertEqual(self.title(), "Write the report")
        self.session.press("Alt+i", "End")
        self.session.type(" today")
        self.session.press("Return", wait=1)
        tasks = self.session.lum("task", "list")
        self.assertIn("Write the report today", tasks)
        self.assertIn("Buy milk", tasks)

    def test_a_details_field_with_focus_takes_a_change_made_elsewhere_once_nothing_is_typed(self):
        self.session.press("Return")
        self.session.lum("task", "edit", self.ids["Buy milk"], "--title", "Buy oat milk")
        self.session.press("Shift", wait=2.5)
        self.assertEqual(self.session.focus(), "[text] 'Title'")
        self.assertEqual(self.title(), "Buy oat milk")
        # Typing goes on at its end, and what is typed is kept.
        self.session.type(" now", wait=1)
        self.assertEqual(self.title(), "Buy oat milk now")
        self.session.press("Return", wait=1)
        self.assertIn("Buy oat milk now", self.session.lum("task", "list"))

    def test_a_place_renamed_elsewhere_keeps_focus_in_its_list(self):
        self.session.press("Shift+F6", *["Down"] * 3)
        self.assertIn("'Work,", self.session.focus())
        self.session.press("F6", wait=1)
        self.assertIn("Write the report", self.session.focus())
        self.session.lum("project", "rename", "Work", "Job")
        self.session.press("Shift", wait=2.5)
        self.assertEqual(self.session.active_window(), "Job – Lumenna")
        self.assertIn("Write the report", self.session.focus())

    def test_a_place_renamed_elsewhere_keeps_the_filter_being_typed_in_it(self):
        self.session.press("Shift+F6", *["Down"] * 3)
        self.session.press("Control+f")
        self.session.type("p1")
        focus = self.session.focus()
        self.assertTrue(focus.startswith("[text] "), focus)
        self.session.lum("project", "rename", "Work", "Job")
        self.session.press("Shift", wait=2.5)
        self.assertEqual(self.session.active_window(), "Job – Lumenna")
        self.assertEqual(self.session.focus(), focus)
        self.assertEqual(Atspi.Text.get_text(self.session.focused(), 0, -1), "p1")
        # The list is called by its new name too.
        self.assertIsNotNone(self.session.find("tree", "Job"))

    def test_a_project_to_choose_in_the_details_says_the_level_it_is_at(self):
        self.session.press("Return")
        self.session.press("Alt+j", wait=0.5)
        rows = []
        for _ in range(3):
            self.session.press("Down")
            row = self.session.focused()
            rows.append((row.get_child_at_index(0).get_name(), row.get_description()))
        self.assertEqual(rows, [("Inbox", ""), ("Work", ""), ("Reports", "level 2")])

    def test_tab_leaves_a_tree_rather_than_going_through_its_rows(self):
        self.session.press("Tab")
        self.assertEqual(self.session.focus(), "[text] 'Title'")
        self.session.press("Shift+Tab")
        self.assertEqual(self.session.focus(), "[tree item] 'Buy milk' level 1 1 of 2")
        self.session.press("Shift+Tab")
        self.assertEqual(self.session.focus(), "[text] 'Filter'")

    def test_a_line_typed_quickly_in_quick_add_keeps_every_key(self):
        self.session.press("Control+n")
        self.session.wait_for_window("New Task")
        line = "phone the plumber about the kitchen sink and the bathroom tap"
        self.session.type(line, wait=1)
        self.assertEqual(Atspi.Text.get_text(self.session.focused(), 0, -1), line)
        self.session.press("Return", wait=1)
        self.assertIn(line, self.session.lum("task", "list"))

    def test_going_back_to_a_row_at_once_puts_it_in_hand_again(self):
        # Both keys wait for the app together, so the second is taken before the first is drawn.
        os.kill(self.session.process.pid, signal.SIGSTOP)
        self.session.press("Down", "Up", wait=0)
        os.kill(self.session.process.pid, signal.SIGCONT)
        pump(1)
        self.assertIn("Buy milk", self.session.focus())
        self.session.press("Control+k", wait=1)
        self.assertEqual(self.session.said(), ["Completed Buy milk"], "the command is the row focus is on's")

    def test_a_chooser_is_a_list_tab_leaves(self):
        self.session.press("Control+Shift+m")
        self.session.wait_for_window("Move Buy milk to")
        # The core's choices, nested as the projects are.
        self.assertEqual(self.session.focus(), "[tree item] 'Work' level 1 1 of 1 expanded")
        self.session.press("Down")
        self.assertEqual(self.session.focus(), "[tree item] 'Reports' level 2 1 of 1")
        self.session.press("Tab")
        self.assertEqual(self.session.focus(), "[button] 'Cancel'")
        self.session.press("Shift+Tab", "Return", wait=1)
        # How many the pick offers, said as it opens, then what it did.
        self.assertEqual(self.session.said(), ["2 projects", "Moved Buy milk"])
        self.assertIn("Buy milk", self.session.lum("task", "list", '#Reports'))

    def test_another_day_in_put_in_a_block_offers_that_days_blocks_in_the_same_pick(self):
        self.session.lum("block", "add", "Errands", "--at", "10:00", "--minutes", "60", "--date", "tomorrow")
        self.session.press("Control+2", wait=1.5)
        self.session.said(within=0)
        self.session.press("Control+b")
        self.session.wait_for_window("Put Buy milk in a block")
        # The app's own last choice, after the blocks it offers.
        self.session.press("Down")
        self.assertEqual(self.session.focus(), "[tree item] 'Another Day' level 1 2 of 2")
        self.session.press("Return")
        # Which day is the app's question, asked as any other.
        self.session.wait_for_window("Go to Day")
        self.assertEqual(self.session.focus(), "[text] 'Day'")
        # A day, so GTK's calendar is beneath the line.
        self.assertIsNotNone(self.session.find("grouping", "Choose a Day"))
        self.session.said(within=0)
        self.session.type("tomorrow")
        self.session.press("Return")
        # The same pick, offering that day's blocks.
        self.session.wait_for_window("Put Buy milk in a block")
        # The time in the desktop's clock: CI's locale says 10:00 as 10:00.
        self.assertIn(
            self.session.focus(),
            ["[tree item] 'Tomorrow, 10:00 AM to 11:00 AM, Errands' level 1 1 of 2", "[tree item] 'Tomorrow, 10:00 to 11:00, Errands' level 1 1 of 2"],
        )

    def test_f6_goes_through_the_places_the_list_and_the_details(self):
        self.session.press("F6")
        self.assertEqual(self.session.focus(), "[text] 'Title'")
        self.session.press("F6")
        self.assertEqual(self.session.focus(), "[tree item] 'Tasks' level 1 5 of 14")
        self.session.press("F6")
        self.assertEqual(self.session.focus(), "[tree item] 'Buy milk' level 1 1 of 2")
        self.session.press("Shift+F6")
        self.assertEqual(self.session.focus(), "[tree item] 'Tasks' level 1 5 of 14")

    def test_the_filter_narrows_the_list_and_enter_says_what_it_found(self):
        self.session.press("Control+f")
        self.assertEqual(self.session.focus(), "[text] 'Filter'")
        self.session.type("p1")
        self.session.press("Return")
        # Only the parent matches, so it is listed without its subtasks.
        self.assertEqual(self.session.focus(), "[tree item] 'Write the report, priority 1, 0 of 2 subtasks done' level 1 1 of 1")
        said = self.session.said()
        self.assertEqual(len(said), 1)
        self.assertIn("1 task", said[0])

    def test_down_in_the_filter_offers_what_could_come_next(self):
        # The pointer left where the menu comes up, which takes no item until it moves.
        self.session.keyboard.point(420, 240)
        self.session.press("Control+f")
        self.session.press("Control+a", "BackSpace")
        self.session.type("#")
        self.session.press("Down")
        self.assertTrue(self.session.focus().startswith("[menu item] "), self.session.focus())
        self.assertEqual(self.session.menu_item(), "Inbox, project")
        self.session.press("Down", "Return")
        self.assertEqual(self.session.focus(), "[text] 'Filter'")
        self.assertEqual(Atspi.Text.get_text(self.session.focused(), 0, -1), "#Work")

    def test_a_change_from_another_process_appears_without_moving_focus(self):
        self.session.press("Down")
        self.session.lum("task", "add", "Call the bank")
        self.session.press("Shift", wait=2.5)
        self.assertEqual(self.session.focus(), "[tree item] 'Write the report, priority 1, 0 of 2 subtasks done' level 1 2 of 3 expanded")
        self.assertIn("Call the bank", [a.get_name() for a in self.session.find_all("tree item")])

    def test_delete_in_the_trash_asks_first_and_undo_brings_it_back(self):
        self.session.lum("task", "rm", self.ids["Buy milk"])
        self.session.press("Control+4", wait=1.5)
        self.assertIn("Buy milk", self.session.focus())
        self.session.press("Delete")
        self.session.wait_for_alert()
        self.assertEqual(self.session.focus(), "[button] 'Cancel'", "Cancel is the default")
        self.session.tab_to("Delete")
        self.session.press("Return", wait=1)
        said = self.session.said()
        self.assertEqual(len(said), 1, said)
        self.assertIn("Buy milk", said[0])
        self.assertNotIn("Buy milk", self.session.lum("task", "list", "deleted"))
        self.session.press("Control+z", wait=1)
        self.assertIn("Buy milk", self.session.lum("task", "list", "deleted"))

    def test_a_trashed_tasks_menu_offers_erase_permanently_after_delete_from_trash_and_asks_first(self):
        self.session.lum("task", "rm", self.ids["Buy milk"])
        self.session.press("Control+4", wait=1.5)
        self.assertIn("Buy milk", self.session.focus())
        offered = [self.session.open_row_menu()]
        while offered[-1] != "Erase Permanently…" and len(offered) < 6:
            offered.append(self.session.next_menu_item())
        self.assertEqual(offered, ["Restore", "Delete from Trash…", "Erase Permanently…"])
        self.session.press("Return")
        self.assertEqual(self.session.wait_for_alert(), "Erase Buy milk permanently?")
        texts = [Atspi.Text.get_text(label, 0, -1) for label in self.session.find_all_in_front("label")]
        self.assertTrue(any(text.startswith("Permanently erase — rebuilds your database") for text in texts), texts)
        self.assertEqual(self.session.focus(), "[button] 'Cancel'", "Cancel is the default")
        self.session.tab_to("Erase Permanently")
        self.session.press("Return", wait=2)
        said = self.session.said()
        self.assertTrue(said and said[0].startswith("Erased Buy milk permanently"), said)
        self.assertNotIn("Buy milk", self.session.lum("task", "list", "deleted"))

    def test_a_pointer_resting_on_a_rows_menu_takes_no_key_and_counts_once_it_moves(self):
        self.session.lum("task", "rm", self.ids["Buy milk"])
        self.session.press("Control+4", wait=1.5)
        every = ["Restore", "Delete from Trash…", "Erase Permanently…"]
        mouse = self.session.keyboard
        rested = set()
        # Wherever the menu is: on each of its items, and above and below it.
        for down in range(200, 340, 20):
            mouse.point(420, down)
            pump(0.3)
            offered = [self.session.open_row_menu()] + [self.session.next_menu_item() for _ in range(3)]
            self.assertEqual(offered, every + every[:1], f"the pointer {down} down")
            for _ in range(2):
                mouse.nudge(3, 0)
                pump(0.4)
            rested.add(self.session.menu_item())
            self.session.press("Escape", wait=0.8)
        self.assertEqual(rested, set(every), "moved, the pointer takes each item it is over")

    def test_history_lists_what_was_done_and_its_rows_keep_their_actions(self):
        self.session.press("space", wait=1)
        self.session.said(within=0)
        self.session.press("Control+5", wait=1.5)
        self.assertEqual(self.session.active_window(), "History – Lumenna")
        # When it was done, in the desktop's clock.
        self.assertTrue(self.session.focus().startswith("[tree item] 'Buy milk, completed today at "), self.session.focus())
        # Its row is a task row: Space is still its Mark Not Done.
        self.session.press("space", wait=1)
        self.assertEqual(self.session.said(), ["Uncompleted Buy milk"])

    def test_delete_moves_a_task_to_the_trash(self):
        self.session.press("Delete")
        self.assertEqual(self.session.said(), ["Deleted Buy milk"])
        self.assertEqual(self.session.focus(), "[tree item] 'Write the report, priority 1, 0 of 2 subtasks done' level 1 1 of 1 expanded")


SECTIONS = [
    ("project", "add", "Garden"),
    ("section", "add", "Garden", "Spring"),
    ("section", "add", "Garden", "Autumn"),
    ("section", "add-task", "Garden/Spring", "Prune roses"),
    ("task", "add", "Buy milk"),
]


class SectionsTest(unittest.TestCase):
    def setUp(self):
        self.session = Session(SECTIONS)
        self.session.said(within=0)

    def tearDown(self):
        self.session.close()

    def go_to(self, text):
        """Moves down the places to the first whose line starts with `text`, which opens it,
        then into its list."""
        for _ in range(20):
            if f"'{text}" in self.session.focus():
                self.session.press("F6", wait=1)
                return
            self.session.press("Down", wait=0.2)
        self.fail(f"no place {text!r}")

    def test_a_section_is_a_heading_over_its_tasks(self):
        self.go_to("Garden")
        self.assertTrue(self.session.focus().startswith("[heading] 'Spring"), self.session.focus())
        self.session.press("Down")
        self.assertEqual(self.session.focus(), "[tree item] 'Prune roses' level 2 1 of 1")

    def test_a_tasks_details_offer_its_projects_sections_only_where_it_has_some(self):
        # The Inbox has none, so its task's details have no Section.
        self.go_to("Inbox")
        self.session.press("Return")
        self.assertEqual(self.session.focus(), "[text] 'Title'")
        self.assertIsNone(self.session.find("combo box", "Section"), "the Inbox has none")
        # A task in Garden is offered Garden's.
        self.session.press("Escape", "Shift+F6")
        self.go_to("Garden")
        self.session.press("Down", "Return")
        self.assertEqual(self.session.focus(), "[text] 'Title'")
        self.assertEqual(Atspi.Text.get_text(self.session.focused(), 0, -1), "Prune roses")
        self.assertIsNotNone(self.session.find("combo box", "Section"), "Garden has sections")


class WeeksTest(unittest.TestCase):
    def test_weeks_and_months_move_by_the_days_keys_and_return_goes_down_to_a_day(self):
        self.session = Session([("block", "add", "Deep work", "--at", "9:00", "--minutes", "60")])
        self.addCleanup(self.session.close)
        year = datetime.date.today().year
        self.session.press("Control+9", wait=1.5)
        self.assertIn("'Today, 1 block", self.session.focus())
        # View, Year; then the day's own keys, which are the year's here.
        self.session.open_menu(2)
        self.session.press("y", wait=1)
        self.session.said(within=0)
        # Two on, whose first day is never near enough to be "tomorrow".
        self.session.press("Control+Page_Down", "Control+Page_Down", wait=1)
        self.assertTrue(self.session.said()[-1].startswith(f"{year + 2}, "))
        self.assertIn("'January, ", self.session.focus())
        self.session.press("Return", wait=1)
        self.assertIn("1 January", self.session.focus())
        self.session.press("Return", wait=1)
        self.assertIn("1 January", self.session.active_window())


class UpcomingTest(unittest.TestCase):
    def test_a_task_on_two_days_of_upcoming_is_two_rows_and_each_can_be_in_hand(self):
        def starting(session):
            for title in ("Essay", "Call Sam"):
                row = next(row for row in json.loads(session.lum("task", "list", "--json"))["rows"] if row["title"] == title)
                session.lum("task", "edit", row["id"], "--start", "tomorrow")

        self.session = Session([
            ("task", "add", "Essay in 3 days"),
            ("task", "add", "Call Sam"),
            ("task", "add", "Email in 3 days"),
            ("task", "add", "Water plants in 3 days"),
            starting,
        ])
        self.addCleanup(self.session.close)
        self.session.press("Control+8", wait=1.5)
        self.session.press("Home", wait=0.5)
        # Every row, going down the list: where it is and what it says.
        rows = [self.session.focus()]
        while True:
            self.session.press("Down", wait=0.3)
            if self.session.focus() == rows[-1]:
                break
            rows.append(self.session.focus())
        essays = [at for at, row in enumerate(rows) if "'Essay" in row]
        self.assertEqual(len(essays), 2, rows)
        self.session.press(*["Up"] * (len(rows) - 1 - essays[1]))
        self.assertEqual(self.session.focus(), rows[essays[1]])
        # The list drawn again leaves it in hand.
        self.session.lum("task", "add", "Buy milk in 3 days")
        pump(2)
        self.assertEqual(self.session.focus().split(" level ")[0], rows[essays[1]].split(" level ")[0])
        # Done, it leaves both days, and focus lands where the row acted on was, not where the
        # task's first row was.
        self.session.said(within=0)
        self.session.press("space", wait=1)
        self.assertEqual(self.session.said(), ["Completed Essay"])
        self.assertNotIn("Call Sam", self.session.focus())
        self.assertRegex(self.session.focus(), "Email|Water plants|Buy milk")


class ClockTest(unittest.TestCase):
    def test_a_due_time_is_said_in_the_desktops_own_clock(self):
        # GNOME's clock format defaults by the locale's time: 24-hour under C, 12-hour under
        # en_US. The core says when it is due; the time is the desktop's to word.
        installed = subprocess.run(["locale", "-a"], capture_output=True, text=True).stdout.lower()
        for locale, expected in [("C.UTF-8", "15:00"), ("en_US.UTF-8", "3:00 PM")]:
            with self.subTest(locale=locale):
                # A locale not installed falls back to C, which would test nothing.
                if locale.lower().replace("-", "") not in installed.replace("-", ""):
                    self.skipTest(f"{locale} is not installed")
                session = Session([("task", "add", "Call the bank tomorrow at 3pm")], environment={"LC_TIME": locale})
                try:
                    session.press("Control+2", wait=1.5)
                    names = [row.get_name() for row in session.find_all("tree item")]
                    self.assertIn(f"Call the bank, due tomorrow at {expected}", names)
                finally:
                    session.close()


if __name__ == "__main__":
    unittest.main()
