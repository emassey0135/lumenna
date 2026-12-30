"""The places: projects, labels and saved filters, and what can be done to them."""

import json
import os
import signal
import unittest
from pathlib import Path

from harness import Session, pump

SEED = [
    ("project", "add", "Work"),
    ("task", "add", "Write the report #Work"),
    ("label", "add", "calls"),
    ("label", "add", "phone"),
    ("filter", "add", "Urgent", "p1"),
]


class Places(unittest.TestCase):
    def go_to(self, text):
        """Moves down the places to the first whose line starts with `text`."""
        for _ in range(20):
            if f"'{text}" in self.session.focus():
                return
            self.session.press("Down", wait=0.2)
        self.fail(f"no place {text!r}")

    def choose(self, title):
        """Chooses `title` from the menu of the row in hand."""
        self.session.press("Menu")
        for _ in range(20):
            if self.session.menu_item().startswith(title):
                self.session.press("Return")
                return
            self.session.press("Down", wait=0.2)
        self.fail(f"no {title!r} in the menu")


class SidebarTest(Places):
    def setUp(self):
        self.session = Session(SEED)
        self.session.said(within=0)

    def tearDown(self):
        self.session.close()

    def test_going_back_to_a_place_at_once_shows_it_again(self):
        self.go_to("Tasks")
        pump(1)
        self.assertEqual(self.session.active_window(), "Tasks – Lumenna")
        # Both keys wait for the app together, so the second is taken before the first is drawn.
        os.kill(self.session.process.pid, signal.SIGSTOP)
        self.session.press("Up", "Down", wait=0)
        os.kill(self.session.process.pid, signal.SIGCONT)
        pump(1)
        self.assertIn("'Tasks", self.session.focus())
        self.assertEqual(self.session.active_window(), "Tasks – Lumenna")

    def test_a_new_project_from_the_projects_heading_is_gone_to(self):
        self.go_to("Projects")
        self.session.press("Shift+F10")
        self.assertIn("[menu item]", self.session.focus())
        self.session.press("Return")
        self.session.wait_for_window("New Project")
        self.assertEqual(self.session.focus(), "[text] 'Name'")
        self.session.type("Home")
        self.session.press("Return", wait=1)
        self.assertEqual(self.session.said(), ["Added project Home"])
        self.assertEqual(self.session.active_window(), "Home – Lumenna")
        self.assertIn("Home", self.session.lum("project", "list"))

    def test_a_blank_name_is_refused_and_said(self):
        self.go_to("Projects")
        self.session.press("Shift+F10", "Return")
        self.session.wait_for_window("New Project")
        self.session.press("Return")
        # The refusal is said in an alert.
        self.session.wait_for_alert()
        self.assertTrue(self.session.lum("project", "list").startswith("2 projects"))

    def test_renaming_a_project_keeps_it_shown(self):
        self.go_to("Work")
        self.session.press("Menu")
        self.session.press("Return")
        self.session.wait_for_window("Rename Work")
        self.session.press("Control+a")
        self.session.type("Job")
        self.session.press("Return", wait=1)
        self.assertEqual(self.session.active_window(), "Job – Lumenna")
        self.assertIn("'Job, 1 open task' level 2", self.session.focus())

    def test_a_weight_that_does_not_read_is_refused_and_asked_again(self):
        self.go_to("Work")
        self.session.press("Menu")
        # Rename, New Project Inside, New Section, Move Under, Move Up (it is below the Inbox), Weight.
        self.session.press(*["Down"] * 5)
        self.session.press("Return")
        self.session.wait_for_window("Weight of Work")
        self.session.press("Control+a")
        self.session.type("1,5")
        self.session.press("Return")
        self.session.wait_for_alert()
        self.session.press("Return")
        self.session.wait_for_window("Weight of Work")
        self.session.press("Control+a")
        self.session.type("1.5")
        self.session.press("Return", wait=1)
        said = self.session.said()
        self.assertEqual(len(said), 1, said)
        self.assertIn("1.5", said[0])

    def test_a_saved_filters_query_completes_as_the_lists_filter_does(self):
        self.go_to("Urgent")
        self.session.press("Menu", "Down", "Return")
        self.session.wait_for_window("Query of Urgent")
        self.session.press("End")
        self.session.type(" & #W")
        # Down offers what fits at the cursor, as in the list's filter, and puts it in.
        self.session.press("Down", wait=1)
        self.assertTrue(self.session.focus().startswith("[menu item] "), self.session.focus())
        self.assertEqual(self.session.menu_item(), "Work, project")
        self.session.press("Return", wait=1)
        self.assertEqual(self.session.focus(), "[text] 'Query'")
        self.session.press("Return", wait=1)
        self.assertEqual(self.session.said(), ["Changed filter Urgent tasks priority 1, and in Work"])

    def test_a_labels_colour_is_picked_from_the_palette_and_said_with_it(self):
        self.go_to("calls")
        self.session.press("Menu")
        for _ in range(12):
            if self.session.menu_item().startswith("Colour"):
                break
            self.session.press("Down", wait=0.2)
        self.session.press("Return")
        self.session.wait_for_window("Colour of calls")
        self.assertEqual(self.session.said(), ["12 choices"])
        self.assertEqual(self.session.focus(), "[tree item] 'No colour, its colour now' level 1 1 of 12")
        # Each colour is said by its name; its dot is nothing a screen reader is given.
        self.session.press("t")
        self.assertEqual(self.session.focus(), "[tree item] 'teal' level 1 6 of 12")
        self.session.press("Return", wait=1)
        self.assertEqual(self.session.said(), ["Coloured label calls teal"])
        self.assertEqual(self.session.focus(), "[tree item] 'calls, no open tasks, teal' level 2 1 of 2")

    def test_delete_on_a_label_asks_first_and_cancel_is_the_default(self):
        self.go_to("calls")
        self.session.press("Delete")
        self.session.wait_for_alert()
        self.session.press("Return")
        self.assertIn("calls", self.session.lum("label", "list"))

    def test_delete_on_a_label_deletes_it_when_confirmed(self):
        self.go_to("calls")
        self.session.press("Delete")
        self.session.wait_for_alert()
        self.assertEqual(self.session.focus(), "[button] 'Cancel'", "Cancel is the default")
        self.session.tab_to("Delete Label")
        self.session.press("Return", wait=1)
        self.assertNotIn("calls", self.session.lum("label", "list"))
        self.assertEqual(self.session.said(), ["Deleted label calls; tasks that wore it are unchanged"])

    def test_the_fixed_places_have_no_delete(self):
        self.go_to("Tasks")
        self.session.press("Delete", wait=1)
        self.assertEqual(self.session.active_window(), "Tasks – Lumenna")

    def test_delete_on_the_inbox_says_why_it_stays(self):
        self.go_to("Inbox")
        self.session.said(within=0)
        self.session.press("Delete", wait=1)
        # The app's refusal, in the core's words; the Inbox is still there and still in hand.
        self.assertEqual(self.session.said(), ["The Inbox keeps its name and its place; only its order and weight change."])
        self.assertIn("'Inbox", self.session.focus())

    def test_a_menus_command_acts_on_the_place_in_hand_while_focus_is_in_the_places(self):
        # The list's row in hand first; then the places, gone back to with no arrow pressed.
        self.go_to("Work")
        self.session.press("F6", wait=1)
        self.assertIn("'Write the report", self.session.focus())
        self.session.press("Shift+F6", wait=1)
        self.assertIn("'Work, 1 open task'", self.session.focus())
        # File, Edit, View, Task, whose Move to Trash is Delete there, as a project has it.
        self.session.open_menu(3)
        self.assertEqual(self.session.menu_item(), "Mark Done")
        for _ in range(20):
            if self.session.menu_item() == "Delete":
                break
            self.session.press("Down", wait=0.2)
        self.assertEqual(self.session.menu_item(), "Delete")
        self.session.press("Return", wait=1)
        self.session.wait_for_alert()
        self.assertEqual(self.session.focus(), "[button] 'Cancel'")
        self.assertEqual(self.session.active_window(), "Delete Work?")
        self.session.press("Escape", wait=1)
        self.assertIn("Write the report", self.session.lum("task", "list"))
        # The list once focus is in it again: GTK leaves focus in the menu bar, ahead of the places.
        self.session.press("F6", "F6", wait=1)
        self.assertIn("'Write the report", self.session.focus())
        self.session.said(within=0)
        self.session.press("Control+k", wait=1)
        self.assertEqual(self.session.said(), ["Completed Write the report"])

    def test_a_place_arrowed_to_is_what_a_command_acts_on(self):
        self.go_to("Work")
        self.session.press("Control+k", wait=1)
        self.assertIn("Write the report", self.session.lum("task", "list"), "the place's list is not where focus is")


def from_another_device(session, *commands):
    """What these `lum` commands make, as another device of the person's made it before the two met:
    a Work of its own, unlike this one's, with a task in it."""
    other = Path(session.directory) / f"other-{len(commands)}"
    for command in commands or [("project", "add", "Work"), ("task", "add", "Theirs #Work")]:
        session.lum(*command, "--profile", str(other))
    export = str(other) + ".json"
    session.lum("export", "-o", export, "--profile", str(other))
    session.lum("import", export)


class NamesakesTest(Places):
    def setUp(self):
        self.session = Session([("project", "add", "Work"), ("task", "add", "Mine #Work"), from_another_device])
        self.session.said(within=0)

    def tearDown(self):
        self.session.close()

    def listed(self):
        return [name for name in (row.get_name() for row in self.session.find_all("tree item")) if name in ("Mine", "Theirs")]

    def projects(self):
        return [row["title"] for row in json.loads(self.session.lum("project", "list", "--json"))["rows"]]

    def test_two_projects_of_one_name_each_show_and_act_on_their_own(self):
        self.go_to("Work")
        pump(1)
        first = self.listed()
        self.assertEqual(len(first), 1, first)
        self.session.press("Down", wait=1)
        self.assertIn("'Work, 1 open task'", self.session.focus())
        second = self.listed()
        self.assertEqual(sorted(first + second), ["Mine", "Theirs"])
        # Back at once, and what is done to the second is done to it alone.
        self.session.press("Up", wait=1)
        self.assertEqual(self.listed(), first)
        self.session.press("Down", wait=1)
        self.choose("Rename")
        self.session.wait_for_window("Rename Work")
        self.session.press("Control+a")
        self.session.type("Job")
        self.session.press("Return", wait=1)
        self.assertEqual(self.projects(), ["Inbox", "Work", "Job"])
        self.assertEqual(self.session.active_window(), "Job – Lumenna")
        self.assertEqual(self.listed(), second)

    def test_a_project_is_merged_into_the_other_of_its_name(self):
        self.go_to("Work")
        self.session.press("Down", wait=1)
        self.choose("Merge Into")
        pump(1)
        self.assertEqual(self.session.focus(), "[tree item] 'Work, 1 open task' level 1 1 of 1")
        self.session.press("Return", wait=1)
        self.assertEqual(self.projects(), ["Inbox", "Work"])
        self.assertEqual(sorted(self.listed()), ["Mine", "Theirs"])

    def test_a_project_to_choose_says_its_level_though_others_have_its_name(self):
        from_another_device(self.session, ("project", "add", "Trips"), ("project", "add", "Work", "--parent", "Trips"))
        self.go_to("Work")
        self.session.press("F6", "Return", wait=1)
        self.session.press("Alt+j", "Home", wait=0.5)
        rows = {}
        for _ in range(9):
            row = self.session.focused()
            if row.get_role_name() == "list item":
                rows[row.get_index_in_parent()] = (row.get_child_at_index(0).get_name(), row.get_description())
            self.session.press("Down")
        self.assertEqual(sorted(rows.values()), [("Inbox", ""), ("Trips", ""), ("Work", ""), ("Work", ""), ("Work", "level 2")])

    def test_a_tasks_project_is_the_one_of_two_of_a_name_chosen(self):
        self.go_to("Work")
        self.session.press("F6", "Return", wait=1)
        self.session.said(within=0)
        shown = self.listed()
        self.assertEqual(len(shown), 1, shown)
        # The other Work is beside it in the open list, by its name alone.
        self.session.press("Alt+j", "Down", "End", "Return", "Control+s", wait=0.7)
        self.assertEqual(self.session.said(), ["Edited Mine"])
        self.assertEqual(self.listed(), [], "moved to the other")
        counts = [row["value"] for row in json.loads(self.session.lum("project", "list", "--json"))["rows"]]
        self.assertEqual(counts, ["no open tasks", "no open tasks", "2 open tasks"])


if __name__ == "__main__":
    unittest.main()
