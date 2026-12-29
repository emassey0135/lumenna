"""The desktop entry's actions: `--launch <id>`, the core's launch shortcuts, done by the app as it
starts, or by the copy already running when it is started again."""

import json
import unittest

from harness import Session, pump


class LaunchTest(unittest.TestCase):
    def tearDown(self):
        self.session.close()

    def test_new_task_on_a_first_start_opens_quick_add(self):
        self.session = Session(arguments=("--launch", "new-task"))
        self.session.wait_for_window("New Task")
        self.assertEqual(self.session.focused().get_name(), "Task")

    def test_new_task_from_another_start_opens_quick_add_in_the_running_app(self):
        self.session = Session()
        pump(1)
        started = self.session.start_again("--launch", "new-task")
        self.assertEqual(started.returncode, 0, started.stderr)
        self.session.wait_for_window("New Task")
        self.session.press("Escape", wait=1)
        self.assertIn("Lumenna", self.session.active_window())

    def test_today_from_another_start_shows_the_day(self):
        self.session = Session()
        # Away from the day first: the app opens on it.
        self.session.press("Control+2", wait=1)
        self.assertNotIn("Today", self.session.active_window())
        started = self.session.start_again("--launch", "today")
        self.assertEqual(started.returncode, 0, started.stderr)
        self.session.wait_for_window("Today – Lumenna")

    def test_a_link_adds_its_task_whether_the_app_runs_yet_or_not(self):
        titles = lambda: [row["title"] for row in json.loads(self.session.lum("task", "list", "--json"))["rows"]]
        self.session = Session(arguments=("lumenna://add?text=Buy%20milk",))
        pump(1)
        self.assertEqual(titles(), ["Buy milk"])
        started = self.session.start_again("lumenna://open/new-task?text=Call%20Sam")
        self.assertEqual(started.returncode, 0, started.stderr)
        self.session.wait_for_window("New Task")
        self.session.press("Return", wait=1)
        self.assertEqual(sorted(titles()), ["Buy milk", "Call Sam"])

    def test_cancelling_an_old_question_does_not_cancel_a_question_opened_by_a_launch(self):
        self.session = Session([("task", "add", "Buy milk"), ("task", "add", "Call Sam")])
        for row in json.loads(self.session.lum("task", "list", "--json"))["rows"]:
            self.session.lum("task", "rm", row["id"])
        self.session.press("Control+4", wait=1.5)
        self.session.press("Delete")
        old = self.session.wait_for_alert()
        started = self.session.start_again("--launch", "energy-today")
        self.assertEqual(started.returncode, 0, started.stderr)
        pump(1)
        self.assertEqual(self.session.active_window(), old, "the question asked is answered first")
        self.session.press("Escape", wait=1)
        self.session.wait_for_window("How Is Your Energy Today?")
        self.session.press("Escape", wait=1)
        self.assertTrue(self.session.active_window().startswith("Today"), self.session.active_window())


if __name__ == "__main__":
    unittest.main()
