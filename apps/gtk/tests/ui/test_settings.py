"""Settings: each page applies a change as it is made, and says so."""

import json
import unittest
from pathlib import Path

from harness import Atspi, Session


class SettingsTest(unittest.TestCase):
    def setUp(self):
        self.session = Session([])
        self.session.press("Control+comma")
        self.session.wait_for_window("Settings")
        self.session.said(within=0)

    def tearDown(self):
        self.session.close()

    def page(self, steps):
        self.session.press(*["Control+Page_Down"] * steps)

    def tab_to_check(self, name, most=16):
        """Tabs to the check box `name`: what comes before it on a page is the core's order."""
        for _ in range(most):
            if self.session.focus().startswith(f"[check box] {name!r}"):
                return
            self.session.press("Tab")
        raise AssertionError(f"no check box {name!r}; at {self.session.focus()}")

    def test_settings_opens_on_its_tab_and_tab_comes_back_to_it(self):
        self.assertEqual(self.session.focus(), "[page tab] 'General' selected")
        self.session.press("Tab")
        self.assertIn("[check box]", self.session.focus())
        self.session.press("Shift+Tab")
        self.assertEqual(self.session.focus(), "[page tab] 'General' selected")

    def test_the_arrows_and_control_tab_go_from_page_to_page(self):
        self.session.press("Right")
        self.assertEqual(self.session.focus(), "[page tab] 'Planning' selected")
        self.session.press("Tab")
        self.assertEqual(self.session.focus(), "[text] 'Day starts'")
        self.session.press("Control+Tab")
        self.assertEqual(self.session.focus(), "[page tab] 'Reminders' selected")
        self.session.press("Control+Tab")
        self.assertEqual(self.session.focus(), "[page tab] 'Devices and Sync' selected")
        self.session.press("Control+Shift+Tab", "Control+Shift+Tab")
        self.assertEqual(self.session.focus(), "[page tab] 'Planning' selected")
        self.session.press("Control+Page_Up")
        self.assertEqual(self.session.focus(), "[page tab] 'General' selected")
        # The tabs are a column, so Down goes on too.
        self.session.press("Down")
        self.assertEqual(self.session.focus(), "[page tab] 'Planning' selected")

    def test_every_tab_is_on_a_small_screen(self):
        for tab in self.session.find_all("page tab"):
            extents = Atspi.Component.get_extents(tab, Atspi.CoordType.WINDOW)
            self.assertLess(extents.x + extents.width, 400, tab.get_name())
            self.assertLess(extents.y + extents.height, 600, tab.get_name())

    def test_the_tabs_are_the_pages_this_device_lists(self):
        tabs = [tab.get_name() for tab in self.session.find_all("page tab")]
        # About is the menu bar's, which this app has, so it is no page here.
        self.assertEqual(tabs[0], "General")
        self.assertNotIn("About", tabs)
        self.assertIn("Energy", tabs)

    def test_a_check_box_is_named_without_its_mnemonic_marker(self):
        self.session.press("Tab")
        self.assertEqual(self.session.focus(), "[check box] 'Open Lumenna when you sign in, in the background'")

    def test_opening_at_sign_in_is_the_cores_setting_and_toggling_it_makes_the_entry_and_says_so(self):
        self.session.press("Tab")
        check = self.session.focused()
        self.assertEqual(check.get_name(), "Open Lumenna when you sign in, in the background")
        self.assertTrue(check.get_description().startswith("Lumenna keeps running after its window is closed"))
        autostart = Path(self.session.directory) / "config" / "autostart"
        self.session.press("space", wait=1)
        self.assertEqual(self.session.said(), ["Lumenna opens when you sign in"])
        (entry,) = autostart.glob("*.desktop")
        self.assertIn("--background", entry.read_text())
        self.assertIn("checked", self.session.focus())
        self.session.press("space", wait=1)
        self.assertEqual(self.session.said(), ["Lumenna no longer opens when you sign in"])
        self.assertEqual(list(autostart.glob("*.desktop")), [])
        self.assertNotIn("checked", self.session.focus())

    def test_opening_at_sign_in_that_cannot_be_made_says_why_and_stays_off(self):
        config = Path(self.session.directory) / "config"
        config.mkdir(exist_ok=True)
        (config / "autostart").write_text("a file where the folder would be")
        self.session.press("Tab")
        self.session.press("space", wait=1)
        (said,) = self.session.said()
        self.assertTrue(said.startswith("That could not be changed: "), said)
        self.assertNotIn("checked", self.session.focus())

    def test_a_check_box_applies_at_once_and_says_so(self):
        self.page(1)
        self.tab_to_check("Completing a task completes its subtasks")
        self.session.press("space")
        self.assertEqual(self.session.said(), ["Completing a task completes its subtasks: Off"])
        self.assertEqual(self.session.lum("config", "get", "cascade-complete-subtasks").strip(), "false")

    def test_showing_completed_subtasks_is_a_planning_setting(self):
        self.page(1)
        self.tab_to_check("Show completed subtasks")

    def test_a_text_setting_applies_when_it_is_left(self):
        self.page(1)
        self.session.press("Tab")
        self.assertEqual(self.session.focus(), "[text] 'Day starts'")
        self.session.type("7:30")
        self.assertEqual(self.session.said(within=0), [])
        self.session.press("Tab")
        self.assertEqual(self.session.said(), ["Day starts: 7:30"])
        self.assertEqual(self.session.lum("config", "get", "day-start").strip(), "07:30")

    def test_a_setting_that_does_not_read_is_put_back(self):
        self.page(1)
        self.session.press("Tab")
        self.session.type("whenever")
        self.session.press("Tab")
        self.session.wait_for_alert()
        self.session.press("Return")
        self.session.wait_for_window("Settings")
        self.assertEqual(self.session.lum("config", "get", "day-start").strip(), "08:00")

    def test_the_devices_page_says_the_sync_state_and_skips_an_empty_list(self):
        self.page(3)
        self.session.press("Tab")
        self.assertEqual(self.session.focus(), "[text] 'Sync status'")
        status = self.session.focused()
        self.assertIn("Not paired", Atspi.Text.get_text(status, 0, -1))
        self.session.press("Tab")
        self.assertEqual(self.session.focus(), "[button] 'Sync Now'")

    def pairing(self):
        """Opens pairing from its button on the Devices page."""
        self.page(3)
        self.session.tab_to("Pair a Device…")
        self.session.press("Return")
        self.session.wait_for_window("Pair a Device")

    def wait_with_a_code(self):
        """Has pairing wait, and leaves focus in the field for another device's code."""
        self.pairing()
        self.session.tab_to("Wait with a Code")
        self.session.press("Return", wait=4)
        self.assertEqual(self.session.focus(), "[text] \"This device's code\"")
        code = Atspi.Text.get_text(self.session.focused(), 0, -1)
        self.session.press("Tab")
        self.assertEqual(self.session.focus(), "[button] 'Copy Code'")
        self.session.press("Tab")
        self.assertEqual(self.session.focus(), "[text] 'Code from the other device'")
        return code

    def another_device(self, code):
        other = self.session.another_device(code)
        self.addCleanup(other.communicate)
        self.addCleanup(other.kill)
        return other

    def test_pairing_opens_on_finding_a_device_then_waiting_with_a_code(self):
        # Find is not pressed: it would look on the network itself, and meet whoever looks there.
        self.pairing()
        self.assertEqual(self.session.focus(), "[button] 'Find a Device on This Network'")
        self.session.press("Tab")
        self.assertEqual(self.session.focus(), "[button] 'Wait with a Code'")

    def test_a_code_entered_while_waiting_gives_up_the_wait_and_joins(self):
        self.wait_with_a_code()
        for way in ("Find a Device on This Network", "Wait with a Code", "Pair Using This Code"):
            self.assertTrue(self.session.find("button", way).get_state_set().contains(Atspi.StateType.SENSITIVE), way)
        self.session.said(within=0)
        self.assertFalse(self.session.focused().get_description(), "nothing is said of the clipboard")
        self.session.type("notacode")
        self.session.press("Return", wait=4)
        said = self.session.said()
        self.assertEqual(said[0], "Stopping that, then connecting with this code.")
        self.assertIn("'notacode' is not a pairing code", said[-1])

    def test_words_the_other_device_takes_back_close_their_question_and_answer_nothing(self):
        code = self.wait_with_a_code()
        self.session.type("abc")
        first = self.another_device(code)
        self.session.wait_for_window("Do These Words Match?", seconds=30)
        self.session.said(within=0)
        first.stdin.write("no\n")
        first.stdin.flush()
        self.session.wait_for_window("Pair a Device", seconds=20)
        self.assertEqual(self.session.focus(), "[text] 'Code from the other device'")
        said = self.session.said()
        self.assertEqual(len(said), 1, said)
        self.assertIn("The other device said the words did not match", said[0])
        self.assertIn("Still waiting, with the same code.", said[0])

        # The next device's words are asked about, and answered.
        second = self.another_device(code)
        self.session.wait_for_window("Do These Words Match?", seconds=60)
        self.assertEqual(self.session.focus(), "[button] 'No, They Differ'")
        self.session.tab_to("Yes, They Match")
        self.session.press("Return")
        self.session.wait_for_window("Pair a Device")
        self.assertEqual(self.session.said()[0], "The words match. Waiting for the same answer on the other device.")
        self.assertEqual(self.session.focus(), "[button] 'Cancel'", "nothing else to do but wait or give up")
        second.stdin.write("yes\n")
        second.stdin.flush()
        self.session.wait_for_window("Settings", seconds=30)
        self.assertEqual(second.wait(timeout=30), 0)

    def test_the_words_are_asked_about_on_the_no_which_enter_gives_and_goes_on_waiting_with_the_same_code(self):
        code = self.wait_with_a_code()
        other = self.another_device(code)
        self.session.wait_for_window("Do These Words Match?", seconds=30)
        self.session.said(within=0)
        self.assertEqual(self.session.focus(), "[button] 'No, They Differ'", "never on the yes")
        self.session.press("Return")
        self.session.wait_for_window("Pair a Device")
        self.assertNotEqual(other.wait(timeout=30), 0)
        self.assertEqual(self.session.focus(), "[text] 'Code from the other device'")
        self.assertEqual(self.session.said()[0], "The words differ, so the devices are not paired.")
        self.session.press("Shift+Tab", "Shift+Tab")
        self.assertEqual(Atspi.Text.get_text(self.session.focused(), 0, -1), code)

    def test_an_empty_code_says_to_type_or_paste_one_and_reads_no_clipboard(self):
        self.pairing()
        self.session.tab_to("Pair Using This Code")
        self.session.press("Return")
        self.session.wait_for_window("Type or paste the code the other device shows.")
        self.session.press("Return")
        self.session.wait_for_window("Pair a Device")
        self.assertEqual(self.session.focus(), "[text] 'Code from the other device'")

    def test_erase_everything_deleted_is_a_button_beside_import_that_asks_first_and_empties_the_trash(self):
        self.session.lum("task", "add", "Buy milk")
        task = json.loads(self.session.lum("task", "list", "--json"))["rows"][0]["id"]
        self.session.lum("task", "rm", task)
        self.page(5)
        self.session.tab_to("Import or Restore…")
        self.session.press("Tab")
        self.assertEqual(self.session.focus(), "[button] 'Erase Everything Deleted…'")
        # The core's caption is said with the button, and shown under it.
        caption = self.session.focused().get_description()
        self.assertTrue(caption.startswith("Takes what was deleted out of the history"), caption)
        self.assertIn(caption, [Atspi.Text.get_text(label, 0, -1) for label in self.session.find_all_in_front("label")])
        self.session.press("Return")
        # Over Settings, which is not the main window, so known by its heading.
        self.session.wait_for_window("Erase everything deleted permanently?")
        self.assertEqual(self.session.focus(), "[button] 'Cancel'", "Cancel is the default")
        self.session.tab_to("Erase Everything Deleted")
        self.session.press("Return", wait=2)
        self.session.wait_for_window("Settings")
        said = self.session.said()
        self.assertTrue(said and said[0].startswith("Erased 1 task and the history of everything deleted"), said)
        self.assertNotIn("Buy milk", self.session.lum("task", "list", "deleted"))

    def test_the_accounts_page_says_what_this_device_signs_in_with_and_asks_for_a_token_hidden_as_it_is_typed(self):
        tabs = [tab.get_name() for tab in self.session.find_all("page tab")]
        self.page(tabs.index("Accounts"))
        self.assertEqual(self.session.focus(), "[page tab] 'Accounts' selected")
        self.session.tab_to("Import from Todoist…")
        said = [Atspi.Text.get_text(label, 0, -1) for label in self.session.find_all_in_front("label")]
        self.assertIn("This device signs in with nothing.", said)
        self.session.press("Return")
        self.session.wait_for_window("Import from Todoist")
        self.assertEqual(self.session.focus(), "[password text] 'API token'")
        described = [
            Atspi.Text.get_text(relation.get_target(at), 0, -1)
            for relation in self.session.focused().get_relation_set()
            if relation.get_relation_type() == Atspi.RelationType.DESCRIBED_BY
            for at in range(relation.get_n_targets())
        ]
        self.assertTrue(described and "Integrations" in described[0], f"where to find one, as what describes it: {described}")
        self.session.press("Escape")
        self.session.wait_for_window("Settings")
        self.assertEqual(self.session.focus(), "[button] 'Import from Todoist…'")

    def test_escape_closes_settings(self):
        self.session.press("Escape")
        self.session.wait_for_window("Today – Lumenna")


if __name__ == "__main__":
    unittest.main()
