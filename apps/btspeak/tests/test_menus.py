"""The menus, driven as a person would drive them, against the real app over a real store.

Each test is a script: open this, choose that, type this — and then the store is asked, over
`lum rpc`, whether it happened. That checks what a mock could not: that every flow sends the
app an event it answers, and that what it wrote is what another process on the device reads.
"""

from __future__ import annotations

import datetime

import errno
import locale
import os
import shutil
import sys
import tempfile
import threading
import types
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
sys.path.insert(0, str(Path(__file__).resolve().parent))

import btspeak_stub  # noqa: E402

btspeak_stub.install()

from harness import LUM, Store, connect  # noqa: E402
import actions  # noqa: E402
from actions import L  # noqa: E402
import core  # noqa: E402
import day  # noqa: E402
import menus  # noqa: E402
import options  # noqa: E402
import preferences  # noqa: E402
import rows  # noqa: E402
import tasks  # noqa: E402

play = btspeak_stub.play


@unittest.skipIf(LUM is None, "`lum` has not been built")
class Menus(unittest.TestCase):
    def setUp(self):
        self.store = Store()
        self.profile = self.store.profile
        self.client = self.store.client
        self.session = self.store.session

    def tearDown(self):
        self.store.close()

    def call(self, method, **params):
        return self.client.call(method, **params)

    def titles(self, query=""):
        rows = self.call("task.list", query=query) if query else self.call("task.list")
        return [row["title"] for row in rows["rows"]]

    def task(self, title, query=""):
        rows = self.call("task.list", query=query) if query else self.call("task.list")
        row = next(row for row in rows["rows"] if row["title"] == title)
        return self.call("task.show", id=row["id"])

    def run_script(self, steps, start):
        script = play(steps)
        self.store.caught_up()
        start()
        self.assertTrue(script.finished(), f"steps left over: {script.steps}")
        return script

    # -- tasks ------------------------------------------------------------------------

    def test_a_days_block_is_shown_short_in_braille_its_length_as_hours_and_minutes(self):
        self.call("block.add", title="Deep work", at="11pm", minutes=45, date="today")
        self.store.caught_up()
        self.session.show(L.PlaceToday())
        made = [item for item in rows.items(day.day_rows(self.session)) if "Deep work" in item.get_title()]
        self.assertEqual(len(made), 1, [item.get_title() for item in rows.items(day.day_rows(self.session))])
        block = made[0]
        self.assertIn("45 minutes, work block", block.get_title())
        self.assertIn("0:45, wrk", block.get_braille_title())
        self.assertIn("0 tsk", block.get_braille_title())

    def test_the_days_heading_is_said_whole_and_shown_short_on_t_chord(self):
        self.call("block.add", title="Deep work", at="11pm", minutes=45, date="today")
        btspeak_stub.given.clear()
        self.run_script([("title",), ("back",)], lambda: day.day_plan(self.session))
        said = [what for kind, what in btspeak_stub.given if kind == "say"]
        shown = [what for kind, what in btspeak_stub.given if kind == "braille"]
        self.assertTrue(any("1 block, 45 minutes of work" in line for line in said), said)
        self.assertTrue(any("1 blk, 0:45 wrk, 0 tsk" in line for line in shown), shown)

    def test_a_rows_states_are_said_whole_and_shown_short_in_braille(self):
        self.call("task.add", text="pay the rent yesterday")
        self.call("task.add", text="water the plants")
        self.store.caught_up()
        self.session.show(L.PlaceTasks())
        made = {item.row.title: item for item in rows.items(tasks.list_rows(self.session))}
        self.assertIn("pay the rent", made, list(made))
        rent = made["pay the rent"]
        self.assertIn("overdue", rent.get_title())
        self.assertIn("ovd", rent.get_braille_title())
        self.assertNotIn("overdue", rent.get_braille_title())
        plants = made["water the plants"]
        self.assertEqual(plants.get_braille_title(), plants.get_title(), "nothing to shorten")

    def test_a_task_added_and_completed_comes_back_with_undo(self):
        script = self.run_script(
            [
                ("app", "New task"),
                ("input", "buy milk tomorrow"),
                ("menu", "Tasks"),
                ("key", "buy milk", "c"),
                ("back",),
                ("app", "Undo"),
                ("back",),
            ],
            lambda: menus.home(self.session),
        )
        self.assertTrue(any("buy milk" in said for said in script.said), script.said)
        self.assertTrue(any(said.startswith("Undid") for said in script.said), script.said)
        self.assertIn("buy milk", self.titles())

    def test_the_edit_form_sends_only_what_changed_and_keeps_a_repetition(self):
        self.call("project.add", name="Home")
        self.call("task.add", text="water plants every monday")
        self.run_script(
            [
                ("context", "water plants", "Edit"),
                ("form", {"field:due": "2026-12-10", "field:priority": "1", "field:project": "Home", "field:labels": "garden"}),
                ("back",),
            ],
            lambda: tasks.task_list(self.session),
        )
        shown = self.task("water plants")
        self.assertEqual(shown["due"], "2026-12-10")
        self.assertEqual(shown["repetition"], "every monday")
        self.assertEqual((shown["priority"], shown["project"], shown["labels"]), (1, "Home", ["garden"]))

    def test_the_edit_form_offers_the_projects_with_their_level_and_a_one_line_title(self):
        self.call("project.add", name="Work")
        self.call("project.add", name="Reports", parent="Work")
        self.call("task.add", text="file the summary")
        script = self.run_script(
            [("context", "file the summary", "Edit"), ("form", {"field:project": "Reports"}), ("back",)],
            lambda: tasks.task_list(self.session),
        )
        fields = {f.key.removeprefix("field:"): f for f in script.forms[0]}
        self.assertEqual(fields["project"].field_type, "choice")
        self.assertEqual(list(fields["project"].choices.values()), ["Inbox", "Work", "Reports, level 2"])
        self.assertEqual(fields["title"].field_type, "text")
        self.assertEqual(self.task("file the summary")["project"], "Reports")

    def test_a_task_in_an_archived_project_keeps_it_on_the_project_list(self):
        self.call("project.add", name="Old")
        self.call("task.add", text="dusty #Old")
        self.call("project.archive", name="Old")
        script = self.run_script(
            [("context", "dusty", "Edit"), ("form", {"field:priority": "1"}), ("back",)],
            lambda: tasks.task_list(self.session),
        )
        fields = {f.key.removeprefix("field:"): f for f in script.forms[0]}
        self.assertEqual(list(fields["project"].choices), ["Inbox", "Old"])
        self.assertEqual(self.task("dusty")["project"], "Old")

    def test_the_edit_form_offers_a_section_after_the_project_only_where_the_project_has_sections(self):
        self.call("project.add", name="Writing")
        self.call("section.add", project="Writing", name="Drafts")
        self.call("task.add", text="outline the essay #Writing")
        self.call("task.add", text="file taxes")
        script = self.run_script(
            [
                ("context", "file taxes", "Edit"), ("form", {"field:priority": "1"}),
                ("context", "outline the essay", "Edit"), ("form", {"field:section": "Drafts"}),
                ("back",),
            ],
            lambda: tasks.task_list(self.session),
        )
        inbox = [f.key.removeprefix("field:") for f in script.forms[0]]
        self.assertNotIn("section", inbox, "the Inbox has no sections")
        keys = [f.key.removeprefix("field:") for f in script.forms[1]]
        self.assertEqual(keys[keys.index("project") + 1], "section", keys)
        fields = {f.key.removeprefix("field:"): f for f in script.forms[1]}
        self.assertEqual(fields["section"].field_type, "choice")
        # No section first, held as empty, then the project's own.
        self.assertEqual(list(fields["section"].choices), ["", "Drafts"])
        self.assertEqual(self.task("outline the essay")["section"], "Drafts")

    def test_the_menu_bars_task_menu_moves_a_task_to_a_section_after_move_to_project(self):
        self.call("project.add", name="Writing")
        self.call("section.add", project="Writing", name="Drafts")
        self.call("task.add", text="outline the essay #Writing")
        script = self.run_script(
            # The bar opens on the list's own menu; Shift-Tab goes round to Help, then Task.
            [("bar",), ("shift-tab",), ("shift-tab",), ("menu", "Move to section"), ("choose", "Drafts"), ("back",)],
            lambda: tasks.task_list(self.session),
        )
        self.assertEqual(script.titles[3], "Task menu")
        task_menu = script.menus[3]["rows"]
        self.assertEqual(task_menu.index("Move to section"), task_menu.index("Move to project") + 1, task_menu)
        self.assertEqual(self.task("outline the essay")["section"], "Drafts")

    def test_a_task_can_wait_for_another_and_become_a_subtask(self):
        self.call("task.add", text="paint")
        self.call("task.add", text="buy paint")
        self.run_script(
            [
                ("context", "paint", "Wait for"),
                ("choose", "buy paint"),
                ("key", "buy paint", "s"),
                ("choose", "paint, Inbox"),
                ("back",),
            ],
            lambda: tasks.task_list(self.session),
        )
        self.assertEqual([d["title"] for d in self.task("paint")["depends"]], ["buy paint"])
        self.assertIsNotNone(self.task("buy paint")["parent"])

    def test_the_delete_key_trashes_and_the_trash_restores_or_erases(self):
        self.call("task.add", text="keep me")
        self.call("task.add", text="lose me")
        self.run_script(
            [
                ("menu", "keep me", "delete"),
                ("menu", "lose me", "delete"),
                ("back",),
            ],
            lambda: tasks.task_list(self.session),
        )
        self.assertEqual(self.titles(), [])
        self.run_script(
            [
                ("menu", "keep me"),
                ("menu", "lose me", "delete"),
                ("confirm", True),
                ("back",),
            ],
            lambda: tasks.trash(self.session),
        )
        self.assertEqual(self.titles(), ["keep me"])
        self.assertEqual(self.titles("deleted"), [])

    def test_a_trashed_task_offers_erase_permanently_last_which_no_key_runs_and_which_asks_first(self):
        for title in ("keep me", "lose me"):
            self.call("task.rm", id=self.call("task.add", text=title)["task"]["id"])
        script = self.run_script(
            [
                # Turned down, then asked for again and answered yes.
                ("context", "lose me", "Erase permanently"),
                ("confirm", False),
                ("context", "lose me", "Erase permanently"),
                ("confirm", True),
                ("back",),
            ],
            lambda: tasks.trash(self.session),
        )
        self.assertEqual(self.titles("deleted"), ["keep me"])
        self.assertIn("Erased lose me permanently", script.said)
        # The app's Confirm question, its safe answer what Enter gives.
        question, default = script.confirmations[0]
        self.assertTrue(
            question.startswith("Erase lose me permanently? Permanently erase — rebuilds your database"), question,
        )
        self.assertFalse(default)
        menu = btspeak_stub._Menu([])
        menu.menu = [type("Row", (), {"row": tasks.list_rows(self.session)[0]})()]
        offered = [command for command in script.menus[-1]["context"] if command.applies(menu)]
        self.assertEqual(
            [command.get_label(menu) for command in offered],
            ["Restore, r", "Delete from trash", "Erase permanently", "Task details"],
        )
        # Nothing is a key for erasing: no letter, and the delete keys are the app's (below).
        self.assertEqual([c.get_label(menu) for c in offered if c.on_delete_key], [])
        erasing = next(c for c in offered if c.get_label(menu) == "Erase permanently")
        self.assertEqual(erasing.key, "")

    def test_the_delete_keys_do_what_the_app_says_delete_does_delete_from_trash_on_a_trashed_task(self):
        self.call("task.add", text="open one")
        self.call("task.rm", id=self.call("task.add", text="lose me")["task"]["id"])
        script = self.run_script([("menu", "open one", "delete"), ("back",)], lambda: tasks.task_list(self.session))
        self.assertEqual(script.confirmations, [], "an open task goes to the trash, asking nothing")
        self.assertEqual(self.titles(), [])
        script = self.run_script(
            [("menu", "lose me", "delete"), ("confirm", True), ("back",)],
            lambda: tasks.trash(self.session),
        )
        question, _ = script.confirmations[0]
        self.assertTrue(question.startswith("Delete lose me from the trash? Undo can bring it back"), question)
        self.assertEqual(self.titles("deleted"), ["open one"])

    def test_the_export_and_import_page_offers_erase_everything_deleted_after_its_buttons_and_it_asks_first(self):
        self.call("task.add", text="still here")
        self.call("task.rm", id=self.call("task.add", text="gone for good")["task"]["id"])
        script = self.run_script(
            [
                ("menu", "Export and import"),
                ("menu", "Erase everything deleted"),
                ("confirm", False),
                ("menu", "Erase everything deleted"),
                ("confirm", True),
                ("back",),
                ("back",),
            ],
            lambda: preferences.settings(self.session),
        )
        rows = script.menus[1]["rows"]
        self.assertEqual(rows.index("Erase everything deleted"), rows.index("Import or restore") + 1, rows)
        # The core's caption is said and brailled after the row, as the device gives a row's hint.
        self.assertEqual(
            script.menus[1]["hints"]["Erase everything deleted"],
            "Takes what was deleted out of the history every device keeps, so nothing can bring it back.",
        )
        self.assertEqual(self.titles(), ["still here"])
        self.assertEqual(self.titles("deleted"), [])
        question, default = script.confirmations[0]
        self.assertTrue(
            question.startswith("Erase everything deleted permanently? Permanently erase — rebuilds"), question,
        )
        self.assertFalse(default)
        # Turned down the first time: nothing was erased until it was answered yes.
        self.assertEqual(len(script.confirmations), 2)

    # -- the day ----------------------------------------------------------------------

    def test_a_new_block_starts_when_the_core_says_and_again_for_a_day_changed_to(self):
        self.call("config.set", key="day-start", value="07:30")
        offered = self.session.device.new_block_start("today")
        script = self.run_script(
            [("app", "New block"), ("form", {"field:title": "Run", "field:date": "tomorrow"}), ("back",)],
            lambda: day.day_plan(self.session),
        )
        fields = {f.key.removeprefix("field:"): f for f in script.forms[0]}
        self.assertEqual(fields["start"].default_text, offered)
        # The day changed and the start was left as offered: tomorrow's, when the day starts.
        self.assertEqual(self.call("block.list")["rows"][0]["due_time"], "07:30")
        # A start typed is kept. Not on the hour: an offer always is, and one typed the same as
        # the offer counts as left as offered (between 17:00 and 18:00 the offer is 18:00).
        script = self.run_script(
            [("app", "New block"), ("form", {"field:title": "Swim", "field:date": "tomorrow", "field:start": "18:15"}), ("back",)],
            lambda: day.day_plan(self.session),
        )
        times = sorted(row["due_time"] for row in self.call("block.list")["rows"])
        self.assertEqual(times, ["07:30", "18:15"])

    def test_a_day_adds_a_block_assigns_a_task_and_times_it(self):
        self.call("task.add", text="write the chapter")
        script = self.run_script(
            [
                ("app", "New block"),
                # Ending at midnight, so it is never over while the test runs.
                ("form", {"field:title": "Deep work", "field:start": "11pm", "field:minutes": "60"}),
                ("key", "Deep work", "i"),
                ("choose", "write the chapter"),
                ("input", ""),
                ("key", "write the chapter", "s"),
                ("context", "write the chapter", "Log minutes"),
                ("input", "25"),
                ("back",),
            ],
            lambda: day.day_plan(self.session),
        )
        plan = self.call("plan")
        sitting = plan["blocks"][0]["assignments"][0]
        self.assertEqual((sitting["title"], sitting["minutes"]), ("write the chapter", 25))
        self.assertIn("1 task assigned", script.titles[-1])

    def test_a_sitting_is_given_a_length_when_assigned_and_can_change_it(self):
        self.call("task.add", text="draft")
        # Ending at midnight, so it is never over yet today, whenever the test runs: a block
        # already over is not offered to put a task in.
        self.call("block.add", title="Focus", at="11pm", minutes=60, date="today")
        script = self.run_script(
            [
                ("key", "draft", "b"),
                ("choose", "Focus"),
                ("input", "45"),
                ("back",),
            ],
            lambda: tasks.task_list(self.session),
        )
        self.assertEqual(self.call("plan")["blocks"][0]["assignments"][0]["planned_mins"], 45)
        script = self.run_script(
            [
                ("key", "planned for 45 minutes", "l"),
                ("input", ""),
                ("back",),
            ],
            lambda: day.day_plan(self.session),
        )
        self.assertIsNone(self.call("plan")["blocks"][0]["assignments"][0].get("planned_mins"))
        self.assertTrue(any("Cleared" in said for said in script.said), script.said)

    def test_a_task_goes_in_a_block_of_the_week_or_of_a_day_named(self):
        self.call("task.add", text="draft")
        self.call("task.add", text="review")
        self.call("block.add", title="Focus", at="9am", minutes=90, date="tomorrow")
        self.call("block.add", title="Lunch", at="noon", minutes=30, kind="break", date="tomorrow")
        self.call("block.add", title="Retreat", at="10am", minutes=60, date="in 10 days")
        script = self.run_script(
            [
                ("key", "draft", "b"),
                ("choose", "Focus"),
                ("input", ""),
                ("key", "review", "b"),
                ("choose", "Another day"),
                ("input", "in 10 days"),
                ("choose", "Retreat"),
                ("input", ""),
                ("back",),
            ],
            lambda: tasks.task_list(self.session),
        )
        offered = script.offered[0]
        self.assertEqual(len(offered), 2, offered)
        self.assertIn("09:00 to 10:30, Focus", offered[0])
        self.assertEqual(offered[1], "Another day")
        self.assertEqual(self.call("plan", date="tomorrow")["blocks"][0]["assignments"][0]["title"], "draft")
        self.assertEqual(self.call("plan", date="in 10 days")["blocks"][0]["assignments"][0]["title"], "review")

    def test_a_sitting_pauses_resumes_and_stops(self):
        self.call("task.add", text="draft")
        self.call("block.add", title="Focus", at="00:00", minutes=1440, date="today")
        self.run_script(
            [
                ("key", "Focus", "i"),
                ("choose", "draft"),
                ("input", ""),
                ("key", "draft", "s"),
                ("context", "draft", "Pause timer"),
                ("context", "draft", "Resume timer"),
                ("context", "draft", "Pause timer"),
                ("context", "draft", "Stop timer"),
                ("back",),
            ],
            lambda: day.day_plan(self.session),
        )
        sitting = self.call("plan")["blocks"][0]["assignments"][0]
        self.assertEqual(sitting["status"], "worked")

    def test_a_break_let_take_tasks_is_offered_for_them(self):
        self.call("task.add", text="read")
        self.call("block.add", title="Train", at="00:00", minutes=1440, date="today", kind="break")
        self.run_script(
            [
                ("context", "Train", "Edit block"),
                ("form", {"field:accepts_tasks": "yes"}),
                ("key", "Train", "i"),
                ("choose", "read"),
                ("input", ""),
                ("back",),
            ],
            lambda: day.day_plan(self.session),
        )
        block = self.call("plan")["blocks"][0]
        self.assertTrue(block["accepts_tasks"])
        self.assertIn("takes tasks", block["details"])
        self.assertEqual(block["assignments"][0]["title"], "read")

    # -- the planner ------------------------------------------------------------------

    def proposing(self, now):
        import proposals
        proposals.NOW = lambda: now
        self.addCleanup(setattr, proposals, "NOW", None)
        return proposals

    def open_proposal(self, kind, date=None):
        """Opens Replan from now, or Plan the day for `date`, as the day's own action does, and
        runs its screen; what it said after."""
        import proposals
        self.store.caught_up()
        proposals.pin(self.session)
        if kind == "replan":
            self.session.send(L.ShellEventProposal(L.ProposalEventReplan()))
        else:
            self.session.show(L.PlaceToday())
            self.session.send(L.ShellEventDay(L.DayMove.ASK))
            self.session.send(L.ShellEventAnswer(L.AnswerText(date)))
            action = next(a for a in self.session.view().day.offered if a.kind == L.ActionKind.PLAN_DAY)
            self.session.send(L.ShellEventActOn(L.ActingOnDay(), action))
        return proposals.proposal_screen(self.session)

    def test_the_menu_bars_day_menu_offers_the_days_own_actions_and_what_to_work_on_says_why(self):
        self.call("task.add", text="review p1")
        self.call("task.add", text="draft")
        self.call("block.add", title="Focus", at="00:00", minutes=1440, date="today")
        script = self.run_script(
            # The bar opens on Today's own menu; Shift-Tab goes round to Help, then Day.
            [("bar",), ("shift-tab",), ("shift-tab",), ("menu", "What should"), ("menu", "review"), ("back",)],
            lambda: day.day_plan(self.session),
        )
        self.assertEqual(script.titles[1:4], ["Today menu", "Help menu", "Day menu"])
        day_menu = [row.lower() for row in script.menus[3]["rows"]]
        for action in ("plan the day", "replan from now", "what should i work on?", "end the day"):
            self.assertIn(action, day_menu)
        # Why a task is suggested is the row's hint, never its name.
        self.assertEqual(script.menus[4]["hints"], {"review, Inbox": "Suggested because priority 1."})
        self.assertEqual(script.titles[4], "What should I work on?")
        sitting = self.call("plan")["blocks"][0]["assignments"][0]
        self.assertEqual((sitting["title"], sitting["status"]), ("review", "in progress"))

    def test_a_pick_without_reasons_stays_a_choice(self):
        self.call("task.add", text="draft")
        self.call("block.add", title="Focus", at="00:00", minutes=1440, date="today")
        script = self.run_script(
            [("key", "Focus", "i"), ("choose", "draft"), ("input", ""), ("back",)],
            lambda: day.day_plan(self.session),
        )
        self.assertEqual(self.call("plan")["blocks"][0]["assignments"][0]["title"], "draft")
        self.assertTrue(script.finished())

    def test_replan_says_its_proposal_and_shows_the_next_after_a_partial_apply(self):
        proposals = self.proposing("2030-01-15T10:40")
        for title, kind, at, minutes in [("Deep work", "work", "09:00", 120), ("Lunch", "break", "10:30", 30),
                                         ("Review", "work", "11:00", 60)]:
            self.call("block.add", title=title, kind=kind, at=at, minutes=minutes, date="2030-01-15")
        script = play([
            ("menu", "shortens from 1 hour to 30 minutes, checked"),
            ("menu", "Make the changes checked"),
            ("menu", "Make the changes checked"),
        ])
        said = self.open_proposal("replan")
        self.assertTrue(script.finished(), script.steps)
        self.assertEqual(script.titles, [
            "Replan from now. Lunch moves from 10:30 to 11:00; Review moves from 11:00 to 11:30 and shortens from 1 hour to 30 minutes.",
            "Replan from now. Lunch moves from 11:00 to 12:00.",
        ])
        self.assertEqual([m["announced"] for m in script.menus], [True, False])
        self.assertEqual(script.menus[0]["hints"]["Make the changes checked"],
                         "A change left unchecked is not made: what it would move stays where it is, and the rest of the day is proposed again around it.")
        self.assertEqual(script.said, [
            "Make this change, not checked",
            "Replanned: Lunch moves from 10:30 to 11:00. Lunch moves from 11:00 to 12:00.",
        ])
        self.assertTrue(said.startswith("Replanned: Lunch moves from 11:00 to 12:00"), said)
        starts = [(b["title"], b["start"]) for b in self.call("plan", date="2030-01-15")["blocks"]]
        self.assertEqual(starts, [("Deep work", "09:00"), ("Review", "11:00"), ("Lunch", "12:00")])

    def test_replan_offers_other_options_each_proposed_in_place_when_taken(self):
        proposals = self.proposing("2030-01-15T10:40")
        for title, kind, at, minutes in [("Deep work", "work", "09:00", 120), ("Lunch", "break", "10:30", 30),
                                         ("Review", "work", "11:00", 60)]:
            self.call("block.add", title=title, kind=kind, at=at, minutes=minutes, date="2030-01-15")
        script = play([("menu", "Skip Lunch today"), ("menu", "Cancel")])
        real = btspeak_stub.dynamic_menu
        rows = []

        def recording(menu, **kwargs):
            rows.append([item.get_title() for item in menu])
            return real(menu, **kwargs)

        proposals.dialogs.dynamic_menu = recording
        self.addCleanup(setattr, proposals.dialogs, "dynamic_menu", real)
        self.open_proposal("replan")
        self.assertTrue(script.finished(), script.steps)
        self.assertEqual(rows[0][rows[0].index("Other options"):], [
            "Other options",
            "Let Lunch shorten from 30 minutes to 15 minutes: 15 minutes less break. "
            "Then Review moves from 11:00 to 11:15 and shortens from 1 hour to 45 minutes.",
            "Skip Lunch today, your only break left today. Then nothing else needs to change.",
            "Skip Review today. Then Lunch moves from 10:30 to 11:00.",
            "Cancel",
        ])
        self.assertEqual(script.said, ["Lunch is skipped today."])
        self.assertEqual(script.titles[1], "Replan from now. Lunch is skipped today.")
        self.assertNotIn("Other options", rows[1])

    def test_a_stale_replan_is_refused_in_the_cores_words_over_a_new_proposal(self):
        proposals = self.proposing("2030-01-15T10:40")
        self.call("block.add", title="Deep work", at="09:00", minutes=120, date="2030-01-15")
        self.call("block.add", title="Lunch", kind="break", at="10:30", minutes=30, date="2030-01-15")
        # The screen opens on a proposal, and then the day moves under it.
        script = play([("menu", "Make the changes checked"), ("menu", "Cancel")])
        self.store.caught_up()
        proposals.pin(self.session)
        self.session.send(L.ShellEventProposal(L.ProposalEventReplan()))
        stale = self.call("replan", clock="24-hour", now="2030-01-15T10:40")
        self.call("replan.apply", proposal=stale, accepted=stale["changes"], now="2030-01-15T10:40")
        self.store.caught_up()
        proposals.proposal_screen(self.session)
        self.assertTrue(script.finished(), script.steps)
        self.assertTrue(script.said[0].startswith("the day has changed since this was proposed"), script.said)
        self.assertTrue(script.said[0].endswith("Nothing needs to change: the rest of the day still fits."), script.said)
        self.assertEqual(script.titles[1], "Replan from now. Nothing needs to change: the rest of the day still fits.")
        self.assertNotIn("Make the changes checked", script.menus[1]["hints"])

    def test_plan_the_day_gives_each_sitting_its_reason_and_plans_again_around_what_was_turned_down(self):
        proposals = self.proposing("2030-01-15T08:00")
        self.call("block.add", title="Deep work", at="09:00", minutes=60, date="2030-01-15")
        self.call("block.add", title="Admin", at="14:00", minutes=60, date="2030-01-15")
        self.call("task.add", text="write report p1 15m")
        self.call("task.add", text="email bob 30m")
        script = play([
            ("menu", "email bob goes in Deep work"),
            ("app", "Plan the ones checked"),
            ("menu", "Plan the ones checked"),
        ])
        said = self.open_proposal("plan_day", "2030-01-15")
        self.assertTrue(script.finished(), script.steps)
        self.assertEqual(script.titles[0], "Plan the day. Plans 2 tasks: write report and email bob in Deep work.")
        self.assertEqual(
            script.menus[0]["hints"]["write report goes in Deep work at 09:00, for 15 minutes, checked"],
            "Suggested because priority 1 and its estimate of 15 minutes fits the 1 hour left.",
        )
        self.assertIn("Planned 1 task. Now: Plans 1 task: email bob in Admin.", script.said)
        self.assertEqual(script.titles[1], "Plan the day. Plans 1 task: email bob in Admin.")
        self.assertEqual(said, "Planned 1 task.")
        blocks = self.call("plan", date="2030-01-15")["blocks"]
        self.assertEqual([[a["title"] for a in b["assignments"]] for b in blocks], [["write report"], ["email bob"]])

    def test_plan_the_day_opens_from_the_day_menu_and_cancel_makes_nothing(self):
        self.call("task.add", text="write report 15m")
        self.call("block.add", title="Deep", at="9:00", minutes=60, date="tomorrow")
        script = self.run_script(
            [("app", "Next day"), ("bar",), ("shift-tab",), ("shift-tab",), ("menu", "Plan the day"), ("menu", "Cancel"), ("back",)],
            lambda: day.day_plan(self.session),
        )
        self.assertTrue(any(title.startswith("Plan the day. Plans 1 task") for title in script.titles), script.titles)
        self.assertEqual(self.call("plan", date="tomorrow")["blocks"][0]["assignments"], [])

    def test_a_task_put_off_five_times_is_asked_about_in_the_review_and_answered_there(self):
        self.call("task.add", text="call the dentist tomorrow")
        task = self.call("task.list")["rows"][0]["id"]
        for days in range(2, 7):
            self.call("task.edit", id=task, due=f"in {days} days")
        self.run_script(
            [("context", "call the dentist", "Reconsider"), ("choose", "Take its date away"), ("back",)],
            lambda: tasks.task_list(self.session, L.PlaceReview()),
        )
        self.assertIsNone(self.task("call the dentist").get("due"))

    def test_a_tasks_details_end_with_its_history(self):
        self.call("task.add", text="write the chapter")
        script = self.run_script(
            [("context", "write the chapter", "Task details"), ("back",)],
            lambda: tasks.task_list(self.session),
        )
        self.assertEqual(script.shown[-1][-1], "History, made today")

    def test_enter_on_a_task_opens_its_form_and_saves_what_changed(self):
        self.call("task.add", text="write the chapter")
        self.run_script(
            [("menu", "write the chapter"), ("form", {"field:priority": "1"}), ("back",)],
            lambda: tasks.task_list(self.session),
        )
        self.assertEqual(self.task("write the chapter")["priority"], 1)

    def test_a_task_is_read_back_before_it_is_added_when_asked_for(self):
        import options
        options.put(options.READ_BACK, True)
        script = self.run_script(
            [
                ("app", "New task"),
                ("input", "call mum tomorrow"),
                ("choose", "Change it"),
                ("input", "call mum tomorrow p1"),
                ("choose", "Add it"),
                ("back",),
            ],
            lambda: tasks.task_list(self.session),
        )
        self.assertTrue(any("priority 1" in asked for asked in script.prompts), script.prompts)
        self.assertEqual(self.titles(), ["call mum"])

    def test_a_refused_task_is_asked_again_as_typed_with_the_apps_reason(self):
        script = self.run_script(
            [
                ("app", "New task"),
                ("input", "call mum #Nowhere"),
                ("input", "call mum"),
                ("back",),
            ],
            lambda: tasks.task_list(self.session),
        )
        self.assertIn("Nowhere", script.prompts[1])
        self.assertEqual(script.defaults[1], "call mum #Nowhere")
        self.assertEqual(self.titles(), ["call mum"])

    def test_one_day_of_a_repeating_block_is_changed_cancelled_and_put_back(self):
        self.call("block.add", title="Run", at="7am", minutes=30, repeat="every day", date="today")
        self.run_script(
            [
                ("menu", "Run"),
                ("choose", "only"),
                ("form", {"field:minutes": "45"}),
                ("key", "Run", "x"),
                ("menu", "cancelled for this day"),
                ("back",),
            ],
            lambda: day.day_plan(self.session),
        )
        today = self.call("plan")
        self.assertEqual(today["blocks"][0]["title"], "Run")
        self.assertEqual(today.get("cancelled", []), [])

    def test_the_planner_turns_to_another_day(self):
        self.call("block.add", title="Dentist", at="2pm", minutes=60, kind="event", date="tomorrow")
        script = self.run_script(
            [("key", "Now", "n"), ("back",)],
            lambda: day.day_plan(self.session),
        )
        self.assertTrue(any("1 block" in title for title in script.titles[1:]), script.titles)

    def test_a_block_series_is_edited_for_every_occurrence_and_deleted_with_a_question(self):
        self.call("block.add", title="Standup", at="9am", minutes=15, repeat="every weekday", date="today")
        self.run_script(
            [
                ("menu", "Standup"),
                ("form", {"field:repeat": "every monday"}),
                ("menu", "every monday", "delete"),
                ("confirm", True),
                ("back",),
            ],
            lambda: day.blocks(self.session),
        )
        self.assertEqual(self.call("block.list")["rows"], [])

    def test_the_day_says_free_time_now_and_a_cancelled_day_in_the_cores_order(self):
        # Two hours from now, so the present is never inside it: inside a block, the block is
        # where now is, and there is no Now row.
        at = (datetime.datetime.now() + datetime.timedelta(hours=2)).strftime("%H:%M")
        added = self.call("block.add", title="Run", at=at, minutes=30, repeat="every day", date="today")
        series = self.call("block.list")["rows"][0]["id"].split("@")[0]
        self.call("block.cancel", id=series, date="tomorrow")
        self.store.caught_up()
        self.session.show(L.PlaceToday())
        now = next(row for row in day.day_rows(self.session) if row.record.kind == L.DayKind.NOW)
        self.assertRegex(now.line, r"^Now, \d\d:\d\d$")
        self.session.send(L.ShellEventDay(L.DayMove.NEXT))
        tomorrow = day.day_rows(self.session)
        cancelled = next(row for row in tomorrow if row.record.kind == L.DayKind.CANCELLED)
        self.assertEqual(cancelled.line, f"{at}, Run, cancelled for this day")
        free = next(row for row in tomorrow if row.record.kind == L.DayKind.FREE)
        self.assertRegex(free.line, r"^Free, \d+ hours?( \d+ minutes?)?, \d\d:\d\d to \d\d:\d\d$")
        self.assertTrue(added)

    def test_the_block_form_names_its_fields_and_kinds_as_the_core_does(self):
        script = self.run_script(
            [("app", "New block"), ("form", None), ("back",)],
            lambda: day.day_plan(self.session),
        )
        fields = {f.key.removeprefix("field:"): f for f in script.forms[0]}
        self.assertEqual(list(fields)[:6], ["title", "date", "all_day", "start", "minutes", "kind"])
        self.assertEqual(fields["minutes"].prompt, "Lasts, in minutes")
        self.assertEqual(fields["kind"].choices, {"work": "Work", "break": "Break", "event": "Event"})
        self.assertEqual(fields["repeat"].format_hint, "Such as every weekday. Empty for once.")

    def test_a_block_form_for_one_day_asks_only_what_one_day_can_change(self):
        self.call("block.add", title="Run", at="7am", minutes=30, repeat="every day", date="today")
        script = self.run_script(
            [("menu", "Run"), ("choose", "only"), ("form", None), ("back",)],
            lambda: day.day_plan(self.session),
        )
        self.assertEqual(
            [f.prompt for f in script.forms[0]],
            ["Name", "Starts at", "Lasts, in minutes", "Kind", "Takes tasks", "Counts toward hours for work",
             "Anchored, never moved when the day slips", "Place", "Time to get there, in minutes", "Link to join"],
        )

    def test_what_an_answer_brings_with_it_is_asked_for_before_the_block_is_made(self):
        script = self.run_script(
            [
                ("app", "New block"),
                ("form", {"field:title": "Conference", "field:all_day": "yes"}),
                ("form", {"field:days": "3"}),
                ("back",),
            ],
            lambda: day.day_plan(self.session),
        )
        self.assertEqual([f.key for f in script.forms[1]], ["field:days", "field:day_minutes"], "and nothing asked already")
        block = self.call("plan")["blocks"][0]
        self.assertEqual((block["title"], block["days"]), ("Conference", 3))
        self.assertTrue(any("All day, Conference, day 1 of 3" in row for row in script.menus[-1]["rows"]), script.menus[-1])
        # Left there, the whole form is asked again as it was answered; left again, nothing is made.
        script = self.run_script(
            [("app", "New block"), ("form", {"field:title": "Trip", "field:all_day": "yes"}), ("form", None), ("form", None), ("back",)],
            lambda: day.day_plan(self.session),
        )
        self.assertEqual(next(f for f in script.forms[2] if f.key == "field:title").default_text, "Trip")
        self.assertEqual(len(self.call("plan")["blocks"]), 1)

    def test_a_blocks_meeting_and_place_open_as_the_device_opens_links_and_a_number_is_said(self):
        now = {"at": "00:00", "minutes": 1440, "date": "today"}
        self.call("block.add", title="Standup", link="meet.example.com/abc", location="Smith Hall", **now)
        self.call("block.add", title="Call", link="tel:+15551234567", **now)
        btspeak_stub.given.clear()
        script = self.run_script(
            [("key", "Standup", "j"), ("context", "Standup", "Open in maps"), ("key", "Call", "j"), ("back",)],
            lambda: day.day_plan(self.session),
        )
        opened = [what for kind, what in btspeak_stub.given if kind == "opened"]
        self.assertEqual(opened[0], "https://meet.example.com/abc")
        self.assertEqual(len(opened), 2)
        self.assertTrue(opened[1].startswith("https://www.google.com/maps/") and opened[1].endswith("Smith%20Hall"), opened)
        self.assertTrue(any("can open tel:+15551234567" in said for said in script.said), script.said)

    def test_sharing_an_event_asks_about_its_notes_and_where_its_file_goes(self):
        now = {"at": "00:00", "minutes": 1440, "date": "today", "kind": "event"}
        self.call("block.add", title="Dinner", notes="A surprise", **now)
        with tempfile.TemporaryDirectory() as folder:
            script = self.run_script(
                [("key", "Dinner", "s"), ("choose", "Share without its notes"), ("directory", folder), ("back",)],
                lambda: day.day_plan(self.session),
            )
            made = Path(folder) / "Dinner.ics"
            self.assertIn("SUMMARY:Dinner", made.read_text())
            self.assertNotIn("surprise", made.read_text())
            self.assertIn(L.saved(str(made)), script.said)
            self.assertEqual(self.session.files, [])

    def test_an_empty_list_leaves_its_count_out_of_its_heading(self):
        script = self.run_script([("back",)], lambda: preferences.devices(self.session))
        self.assertEqual(script.menus[0]["empty"], "Press p to pair one.")
        self.assertTrue(script.titles[0].startswith("Not paired"), script.titles)

    def test_an_empty_task_list_says_the_cores_words_then_the_key_that_adds(self):
        script = self.run_script([("back",)], lambda: tasks.task_list(self.session))
        # Joined as the core joins parts of a prompt (`prompt_of`).
        self.assertEqual(script.menus[0]["empty"], "No open tasks. Press a to add one")
        self.assertEqual(script.titles[0], "Tasks", "the count is left to the empty list")

    def test_a_lists_heading_is_the_cores_its_name_then_what_it_says_of_itself(self):
        self.call("task.add", text="write the chapter")
        script = self.run_script([("back",)], lambda: tasks.task_list(self.session))
        self.session.show(L.PlaceTasks())
        listed = self.session.described().shown
        self.assertIsInstance(listed, L.ShownList)
        self.assertEqual(script.titles[0], listed.field_0.heading)
        self.assertTrue(script.titles[0].startswith("Tasks, "), script.titles)

    def test_a_filter_typed_over_the_tasks_is_headed_by_its_own_name_then_what_it_found(self):
        self.call("task.add", text="write the chapter p1")
        self.call("task.add", text="water the plants")
        script = self.run_script([("input", "p1"), ("back",)], lambda: tasks.query_tasks(self.session))
        name = core.words().query
        self.assertTrue(script.titles[0].startswith(f"{name}, "), script.titles)
        self.assertIn("1 ", script.titles[0])

    def test_going_to_a_day_and_a_new_filter_ask_in_the_cores_words(self):
        script = self.run_script(
            [("app", "Go to day"), ("input", "tomorrow"), ("back",)],
            lambda: day.day_plan(self.session),
        )
        self.assertIn("Go to day. A date, such as Friday, or 12 October. Day", script.prompts)
        self.assertTrue(script.titles[-1].startswith("Tomorrow. "), script.titles)
        script = self.run_script(
            [("context", "Saved filters", "New saved filter"), ("input", "Urgent"), ("input", "p1"), ("back",)],
            lambda: menus.home(self.session),
        )
        self.assertEqual([f["name"] for f in self.call("filter.list")["filters"]], ["Urgent"])
        self.assertEqual(script.prompts[:2], ["New saved filter. Name", "New saved filter. A filter, such as p1 & due before: friday. Query"])

    # -- organising -------------------------------------------------------------------

    def test_a_project_is_made_renamed_archived_and_unarchived(self):
        self.run_script(
            [
                ("context", "Projects", "New project"),
                ("input", "Wrok"),
                ("key", "Wrok", "r"),
                ("input", "Work"),
                ("context", "Work", "Archive"),
                ("context", "archived", "Unarchive"),
                ("back",),
            ],
            lambda: menus.home(self.session),
        )
        work = next(r for r in self.call("project.list")["rows"] if r["title"] == "Work")
        self.assertNotIn("archived", work["state"])

    def test_a_projects_own_task_list_adds_a_project_inside_it(self):
        self.call("project.add", name="Work")
        self.run_script(
            [
                ("menu", "Work"),
                ("app", "New project inside"),
                ("input", "Errands"),
                ("back",),
                ("back",),
            ],
            lambda: menus.home(self.session),
        )
        rows = [(r["title"], r["depth"]) for r in self.call("project.list")["rows"]]
        self.assertIn(("Errands", 1), rows)
        self.assertEqual(rows.index(("Errands", 1)), rows.index(("Work", 0)) + 1, "listed under Work")

    def test_a_label_takes_a_colour_and_merges_into_another(self):
        self.call("task.add", text="ring the bank @calls")
        self.call("label.add", name="cals")
        self.run_script(
            [
                ("key", "calls", "c"),
                ("choose", "teal"),
                ("key", "cals", "m"),
                ("choose", "calls"),
                ("back",),
            ],
            lambda: menus.home(self.session),
        )
        rows = self.call("label.list")["rows"]
        self.assertEqual([(r["title"], r["value"]) for r in rows], [("calls", "1 open task, teal")])

    def test_a_filter_is_saved_requeried_and_deleted(self):
        self.call("task.add", text="urgent thing p1")
        self.run_script(
            [
                ("context", "Saved filters", "New saved filter"),
                ("input", "Urgent"),
                ("input", "p1"),
                ("key", "Urgent", "q"),
                ("input", "p1 | p2"),
                ("menu", "Urgent", "delete"),
                ("confirm", True),
                ("back",),
            ],
            lambda: menus.home(self.session),
        )
        self.assertEqual(self.call("filter.list")["filters"], [])

    # -- the device's conventions -------------------------------------------------------

    def test_every_list_has_undo_on_u_and_redo_on_y_in_its_main_menu(self):
        self.call("task.add", text="something")
        screens = [
            lambda: tasks.task_list(self.session), lambda: tasks.trash(self.session),
            lambda: day.day_plan(self.session), lambda: day.blocks(self.session),
            lambda: menus.home(self.session),
        ]
        for open_screen in screens:
            # M-Chord opens the menu bar on the screen's own menu, which has them.
            script = self.run_script([("bar",), ("back",), ("back",)], open_screen)
            first = script.menus[1]["rows"]
            self.assertIn("Undo", first, script.titles[1])
            self.assertIn("Redo", first, script.titles[1])
            self.assertTrue({"u", "y"} <= set(script.menus[0]["keys"]), script.titles[0])

    def test_control_l_in_the_dialog_completes_at_the_cursor_from_a_menu(self):
        self.call("label.add", name="calls")
        got = []
        self.run_script(
            [
                # Typed "@ca", then dots 7-8 with L: the menu offers what fits, chosen, it is put in.
                ("key", tasks.COMPLETE_KEY, "@ca"),
                ("choose", "calls"),
                ("input", ...),
            ],
            lambda: got.append(tasks.assisted_input(self.session, "Filter", L.Syntax.FILTER)),
        )
        self.assertEqual(got[0].strip(), "@calls")

    def test_a_line_entered_ending_in_a_name_begun_offers_what_would_finish_it_after_an_accented_letter(self):
        self.call("project.add", name="Work")
        self.call("project.add", name="Workshop")
        got = []
        self.run_script(
            [("input", "café #wo"), ("choose", "Workshop")],
            lambda: got.append(tasks.assisted_input(self.session, "Add", L.Syntax.QUICK_ADD)),
        )
        # The core says where the name begun is in bytes, and puts the choice in there.
        self.assertEqual(got[0].strip(), "café #Workshop")
        # A name already whole is left as typed, nothing offered.
        self.run_script(
            [("input", "café #Work")],
            lambda: got.append(tasks.assisted_input(self.session, "Add", L.Syntax.QUICK_ADD)),
        )
        self.assertEqual(got[1], "café #Work")

    def test_a_tasks_context_menu_says_each_entrys_key(self):
        self.call("task.add", text="labelled")
        script = self.run_script([("back",)], lambda: tasks.task_list(self.session))
        menu = btspeak_stub._Menu([])
        row = tasks.list_rows(self.session)[0]
        menu.menu = [type("Row", (), {"row": row})()]
        labels = [command.get_label(menu) for command in script.menus[-1]["context"] if command.applies(menu)]
        # The core's actions, in its order and under its names, then the details, under the core's name.
        self.assertEqual(
            labels,
            ["Mark done, c", "Edit details, e", "Put in a block, b", "Move to project, m",
             "Make subtask of, s", "Wait for, w", "Energy, g", "Reminders, r", "Duplicate, k", "Save as template, l", "Move to trash", "Task details"],
        )
        self.assertNotIn("Move to top level, t", labels, "only for a subtask")

    def test_a_heading_on_home_adds_a_place_of_its_kind_from_its_context_menu(self):
        self.run_script(
            [("context", "Labels", "New label"), ("input", "calls"), ("back",)],
            lambda: menus.home(self.session),
        )
        self.assertEqual([r["title"] for r in self.call("label.list")["rows"]], ["calls"])

    def test_a_weight_typed_wrong_is_refused_in_the_cores_words(self):
        self.call("project.add", name="Work")
        script = self.run_script(
            [("context", "Work", "Weight"), ("input", "1,5"), ("input", "1.5"), ("back",)],
            lambda: menus.home(self.session),
        )
        # Refused, the question stays open, the core's sentence first.
        self.assertTrue(script.prompts[1].startswith("'1,5' is not a weight"), script.prompts)
        work = next(r for r in self.call("project.list")["rows"] if r["title"] == "Work")
        self.assertIn("1.5", work["value"])

    def test_the_inbox_offers_only_what_the_core_gives_it_its_letter_left_off_where_home_takes_it(self):
        script = self.run_script([("back",)], lambda: menus.home(self.session))
        menu = btspeak_stub._Menu([])
        inbox = next(row for row in menus.home_rows(self.session) if row.title == "Inbox")
        menu.menu = [type("Row", (), {"row": inbox})()]
        labels = [c.get_label(menu) for c in script.menus[-1]["context"] if c.applies(menu)]
        # w is What should I work on? on Home, which comes first there.
        self.assertEqual(labels, ["Add a task to it", "Weight", "New section"])

    def test_collapsing_a_project_hides_what_is_under_it_and_keeps_it(self):
        self.call("project.add", name="Work")
        self.call("project.add", name="Reports", parent="Work")
        self.run_script([("menu", "Work", "left"), ("back",)], lambda: menus.home(self.session))
        titles = [row.title for row in menus.home_rows(self.session)]
        self.assertIn("Work", titles)
        self.assertNotIn("Reports", titles)
        work = next(row for row in menus.home_rows(self.session) if row.title == "Work")
        # Folding after the line, then the level where it changes (`line_with_state`).
        self.assertIn(", collapsed", work.said())

    def test_a_subproject_on_home_says_its_level_where_it_changes(self):
        self.call("project.add", name="Work")
        self.call("project.add", name="Reports", parent="Work")
        self.call("project.add", name="Home")
        self.store.caught_up()
        self.session.send(L.ShellEventHome())
        said = {row.title: row.said() for row in menus.home_rows(self.session)}
        # The level after the line, so a row is still found by its first letter (`line_with_state`).
        self.assertTrue(said["Inbox"].startswith("Inbox") and said["Inbox"].endswith(", level 2"), said)
        self.assertTrue(said["Reports"].startswith("Reports") and said["Reports"].endswith(", level 3"), said)
        self.assertTrue(said["Home"].startswith("Home") and said["Home"].endswith(", level 2"), said)
        self.assertTrue(said["Today"].startswith("Today"), said)
        self.assertNotIn("level", said["Today"], said)
        self.assertTrue(said["Work"].endswith("expanded"), said)

    def test_enter_on_a_sitting_edits_its_task_as_every_apps_open_does(self):
        self.call("task.add", text="write the chapter")
        script = self.run_script(
            [
                ("app", "New block"),
                # Ending at midnight, so it is never over while the test runs.
                ("form", {"field:title": "Deep work", "field:start": "11pm", "field:minutes": "60"}),
                ("key", "Deep work", "i"),
                ("choose", "write the chapter"),
                ("input", ""),
                ("menu", "write the chapter"),
                ("form", {"field:title": "write the last chapter"}),
                ("back",),
            ],
            lambda: day.day_plan(self.session),
        )
        self.assertEqual(self.titles(), ["write the last chapter"])

    def test_a_letter_a_row_does_not_offer_says_why_in_the_cores_words(self):
        self.call("project.add", name="Work")
        script = self.run_script([("key", "Inbox", "r"), ("back",)], lambda: menus.home(self.session))
        self.assertIn("The Inbox keeps its name and its place; only its order and weight change.", script.said)

    def test_a_project_with_a_space_opens_its_tasks_by_the_cores_reference(self):
        self.call("project.add", name="Home Office")
        self.call("task.add", text='file receipts #"Home Office"')
        script = self.run_script([("menu", "Home Office"), ("back",), ("back",)], lambda: menus.home(self.session))
        self.assertTrue(any("1 task" in title for title in script.titles[1:]), script.titles)

    def test_a_pick_with_nothing_to_offer_says_why(self):
        self.call("task.add", text="alone")
        script = self.run_script([("key", "alone", "w"), ("back",)], lambda: tasks.task_list(self.session))
        self.assertIn("There is no task it could wait for.", script.said)

    def test_home_lists_the_cores_places_with_their_letters_and_a_letter_opens_one(self):
        script = self.run_script([("key", "Today", "k"), ("back",), ("back",)], lambda: menus.home(self.session))
        self.assertEqual(script.titles[0], "Home")
        self.assertTrue(script.titles[1].startswith("Tasks"), script.titles)
        self.session.send(L.ShellEventHome())
        lettered = {row.title: row.letter for row in menus.home_rows(self.session)}
        self.assertEqual(
            {title: lettered.get(title) for title in (
                "Today", "Upcoming", "Weeks and months", "Tasks", "Projects", "Labels", "Saved filters", "Blocks", "Review", "History",
                "Time report", "Trash",
            )},
            {"Today": "t", "Upcoming": "j", "Weeks and months": "i", "Tasks": "k", "Projects": "p", "Labels": "l", "Saved filters": "f", "Blocks": "b",
             "Review": "v", "History": "h", "Time report": "g", "Trash": "x"},
        )

    def test_upcoming_lists_the_days_ahead_and_enter_on_a_day_shows_it_in_today(self):
        self.call("block.add", title="Deep work", at="9am", minutes=60, date="tomorrow")
        script = self.run_script(
            [("key", "Today", "j"), ("menu", "Tomorrow"), ("back",), ("back",)], lambda: menus.home(self.session),
        )
        self.assertTrue(script.titles[1].startswith("Upcoming"), script.titles)
        upcoming = script.menus[1]["rows"]
        self.assertTrue(upcoming[0].startswith("Today"), upcoming)
        self.assertTrue(any(row.startswith("Tomorrow") for row in upcoming), upcoming)
        self.assertTrue(any("Deep work" in row for row in upcoming), upcoming)
        # Enter on the day went on to Today, on that day, and leaving it is Home again.
        self.assertTrue(script.titles[2].startswith("Tomorrow"), script.titles)
        self.assertTrue(any("Deep work" in row for row in script.menus[2]["rows"]), script.menus[2]["rows"])
        self.assertEqual(script.titles[3], "Home")

    def test_weeks_and_months_move_by_letter_and_enter_goes_down_to_a_day(self):
        script = self.run_script(
            [("key", "Today", "i"), ("key", "Today", "e"), ("key", "", "n"), ("key", "", "n"), ("menu", "January"), ("menu", "January 1,"), ("back",), ("back",)],
            lambda: menus.home(self.session),
        )
        year = datetime.date.today().year
        shown = [title for title in script.titles if title != "Home"]
        self.assertTrue(any(f"{year}, nothing planned" in title for title in shown), shown)
        self.assertTrue(any(f"{year + 2}, nothing planned" in title for title in shown), shown)
        self.assertTrue(any(f"January {year + 2}, nothing planned" in title for title in shown), shown)
        self.assertIn("January 1,", shown[-1])

    def test_enter_on_a_block_of_upcoming_shows_its_day_with_the_block_in_hand_and_today_keeps_it(self):
        import actions

        self.call("block.add", title="Deep work", at="9am", minutes=60, date="tomorrow")
        self.store.caught_up()
        self.session.show(L.PlaceUpcoming())
        block = next(row for row in tasks.list_rows(self.session) if row.title == "Deep work")
        actions.press(self.session, "open", block)
        view = self.session.view()
        self.assertIsInstance(view.place, L.PlaceToday)
        held, shown = view.focus, view.day.date
        self.assertTrue(held.startswith("block:"), held)
        self.session.went_on()
        # The screen then shown for Today takes the day as the app has it, not opened afresh on today.
        self.session.show(L.PlaceToday())
        self.assertEqual((self.session.view().focus, self.session.view().day.date), (held, shown))

    def test_a_task_on_two_days_of_upcoming_is_two_rows_each_taken_in_hand(self):
        self.call("task.add", text="essay in 3 days")
        task = self.task("essay")["id"]
        self.call("task.edit", id=task, start="tomorrow")
        self.store.caught_up()
        self.session.show(L.PlaceUpcoming())
        listed = [(at, row) for at, row in enumerate(tasks.list_rows(self.session)) if row.title == "essay"]
        self.assertEqual(len(listed), 2, "a row under each day")
        (_, first), (at, second) = listed
        self.assertNotEqual(first.key, second.key, "each row is its own")
        # What is done to the second is done to the task, and the menu opens again on that row.
        script = self.run_script(
            [("context", at, "Energy"), ("choose", "High"), ("back",)],
            lambda: tasks.upcoming(self.session),
        )
        self.assertEqual(self.session.view().focus, second.key)
        self.assertEqual(script.menus[-1]["at"], at)
        # Its details are the task's from either row.
        shown = play([])
        for row in (first, second):
            tasks.show(self.session, row)
        self.assertEqual([lines[0] for lines in shown.shown], ["essay", "essay"])

    def elsewhere(self, method, **params):
        """What another process does while the app is up, its turn left waiting to be drawn."""
        self.call(method, **params)
        self.session.app.tick()
        self.session.core.still()

    def test_a_row_says_the_task_it_is_though_a_turn_comes_as_the_list_is_read(self):
        self.call("task.add", text="buy milk")
        self.store.caught_up()
        self.session.show(L.PlaceTasks())
        view, arrived = self.session.view, []

        def then_a_turn():
            shown = view()
            if not arrived:
                arrived.append(True)
                self.elsewhere("task.add", text="answer the letter p1")
            return shown

        with mock.patch.object(self.session, "view", then_a_turn):
            read = tasks.list_rows(self.session)
        self.assertEqual([row.title for row in tasks.list_rows(self.session)], ["answer the letter", "buy milk"])
        for row in read:
            self.assertTrue(row.line.startswith(row.title), f"{row.title!r} says {row.line!r}")

    def test_a_turn_that_comes_as_a_menu_is_built_draws_it_again(self):
        self.call("task.add", text="buy milk")
        list_rows, arrived = tasks.list_rows, []

        def then_a_turn(session):
            read = list_rows(session)
            if not arrived:
                arrived.append(True)
                self.elsewhere("task.add", text="answer the letter p1")
            return read

        with mock.patch.object(tasks, "list_rows", then_a_turn):
            self.run_script([("key", "answer the letter", "c"), ("back",)], lambda: tasks.task_list(self.session))
        self.assertEqual(self.titles(), ["buy milk"])

    def test_a_list_drawn_again_leaves_the_cursor_on_the_row_the_person_moved_to(self):
        for text in ("buy milk", "call the bank", "dust"):
            self.call("task.add", text=text)
        script = self.run_script(
            [
                ("move", "call the bank"),
                ("do", lambda: self.elsewhere("task.add", text="answer the letter p1")),
                # Gone elsewhere, what took its place.
                ("do", lambda: self.elsewhere("task.rm", id=self.task("call the bank")["id"])),
                # What is done to a row lands where the app has it.
                ("key", "buy milk", "c"),
                ("back",),
            ],
            lambda: tasks.task_list(self.session),
        )
        on = [menu["rows"][menu["at"]].split(",")[0] for menu in script.menus]
        self.assertEqual(on[1], "call the bank", on)
        self.assertEqual(on[2], "dust", on)
        held = self.session.view().focus
        self.assertEqual(script.menus[-1]["items"][script.menus[-1]["at"]].row.key, held)

    def test_add_task_to_it_starts_with_the_place_though_it_was_shown_last(self):
        self.call("project.add", name="Work")
        self.call("label.add", name="phone")
        script = self.run_script(
            [
                ("menu", "Work"),
                ("back",),
                ("context", "Work", "Add a task to it"),
                ("input", "#Work call the bank"),
                ("context", "Work", "Add a task to it"),
                ("input", None),
                ("context", "phone", "Add a task wearing it"),
                ("input", None),
                ("context", "phone", "Add a task wearing it"),
                ("input", None),
                ("back",),
            ],
            lambda: menus.home(self.session),
        )
        self.assertEqual([line.strip() for line in script.defaults], ["#Work", "#Work", "@phone", "@phone"])

    def test_a_task_form_has_its_start_and_deadline_after_its_due_date_and_saves_them(self):
        self.call("task.add", text="draft the essay")
        made = self.task("draft the essay")["id"]
        script = self.run_script(
            [("context", "draft the essay", "Edit"), ("form", {"field:start": "2030-03-01", "field:deadline": "2030-03-08"}),
             ("back",)],
            lambda: tasks.task_list(self.session),
        )
        keys = [f.key.removeprefix("field:") for f in script.forms[0]]
        self.assertEqual(keys[keys.index("due") + 1:keys.index("due") + 3], ["start", "deadline"], keys)
        # Starting later, it is out of Tasks: asked for by its identifier.
        shown = self.call("task.show", id=made)
        self.assertEqual((shown["start"], shown["deadline"]), ("2030-03-01", "2030-03-08"))

    def test_a_task_form_has_its_emoji_after_its_labels_and_no_line_says_or_brailles_it(self):
        seedling = "\U0001F331"
        self.call("task.add", text="plant beans")
        made = self.task("plant beans")["id"]
        script = self.run_script(
            [("context", "plant beans", "Edit"), ("form", {"field:emoji": seedling}), ("back",)],
            lambda: tasks.task_list(self.session),
        )
        keys = [f.key.removeprefix("field:") for f in script.forms[0]]
        self.assertEqual(keys[keys.index("labels") + 1], "emoji", keys)
        self.assertEqual(self.call("task.show", id=made)["emoji"], seedling)
        # Drawn beside the name where pictures are shown: here it is neither said nor brailled.
        self.store.caught_up()
        self.session.show(L.PlaceTasks())
        beans = next(item for item in rows.items(tasks.list_rows(self.session)) if item.row.title == "plant beans")
        self.assertNotIn(seedling, beans.get_title())
        self.assertNotIn(seedling, beans.get_braille_title())

    def test_a_new_blocks_form_has_its_emoji_after_its_colour_and_saves_it(self):
        runner = "\U0001F3C3"
        script = self.run_script(
            [("app", "New block"), ("form", {"field:title": "Run", "field:date": "tomorrow", "field:emoji": runner}), ("back",)],
            lambda: day.day_plan(self.session),
        )
        keys = [f.key.removeprefix("field:") for f in script.forms[0]]
        self.assertEqual(keys[keys.index("colour") + 1], "emoji", keys)
        self.assertEqual(self.call("plan", date="tomorrow")["blocks"][0]["emoji"], runner)

    def test_a_field_of_ones_own_given_in_a_form_is_a_line_of_it_next_time(self):
        self.call("task.add", text="send the bill")
        made = self.task("send the bill")["id"]
        self.run_script(
            [("context", "send the bill", "Edit"), ("form", {"field:another_field": "Client=Acme"}), ("back",)],
            lambda: tasks.task_list(self.session),
        )
        self.assertEqual(self.call("task.show", id=made)["fields"], [{"name": "Client", "text": "Acme"}])
        self.run_script(
            [("context", "send the bill", "Edit"), ("form", {"field:field:client": "Acme Corp"}), ("back",)],
            lambda: tasks.task_list(self.session),
        )
        self.assertEqual(self.call("task.show", id=made)["fields"], [{"name": "Client", "text": "Acme Corp"}])

    def sitting_today(self, title: str, minutes: int) -> str:
        """A sitting of a task `title`, planned for `minutes` in a block all of today: its id."""
        self.call("block.add", title="Deep work", at="00:00", minutes=1439, date="today")
        block = self.call("plan", date="today")["blocks"][0]["id"]
        task = self.call("task.add", text=title)["task"]["id"]
        self.call("assign", task=task, block=block, date="today", minutes=minutes)
        return self.call("plan", date="today")["blocks"][0]["assignments"][0]["id"]

    def test_the_time_report_is_a_place_of_headings_over_totals_opened_from_home_by_its_letter(self):
        self.call("stop", assignment=self.sitting_today("Essay", 25), minutes=40)
        script = self.run_script([("key", "Today", "g"), ("back",), ("back",)], lambda: menus.home(self.session))
        report = next(menu for menu in script.menus if any(row.startswith("By week") for row in menu["rows"]))
        self.assertTrue(any("This week, 40 minutes logged" in row for row in report["rows"]), report["rows"])
        self.assertTrue(any(title.startswith("Time report") for title in script.titles), script.titles)

    def test_an_empty_time_report_says_nothing_was_logged_and_offers_nothing_to_add(self):
        script = self.run_script([("back",)], lambda: tasks.report(self.session))
        self.assertEqual(script.titles[0], "Time report")
        empty = script.menus[0]["empty"]
        self.assertEqual(empty() if callable(empty) else empty, "Nothing logged in the last 4 weeks")

    def test_time_left_on_homes_menu_says_the_timer_as_the_core_has_it(self):
        self.call("start", assignment=self.sitting_today("Essay", 25))
        script = self.run_script([("app", "Time left"), ("back",)], lambda: menus.home(self.session))
        said = [line for line in script.said if line.startswith("The timer is running on Essay")]
        self.assertTrue(said, script.said)
        self.assertIn("25 minutes left of 25 minutes", said[0])

    def test_m_chord_on_home_opens_the_cores_menu_bar_on_homes_own_menu_and_tab_goes_round(self):
        script = self.run_script(
            [("bar",), ("tab",), ("tab",), ("shift-tab",), ("tab",), ("menu", "Undo"), ("back",)],
            lambda: menus.home(self.session),
        )
        # As it is offered now: What should I work on? is not in the last minutes of the day.
        bar = self.session.app.braille_menu_bar_on(0, True)
        self.assertEqual(script.titles[1:6], ["Home menu", "File menu", "Edit menu", "File menu", "Edit menu"])
        self.assertEqual(script.menus[1]["rows"], [item.title for item in bar[0].items], "the core's, in its order")
        self.assertIn("New task", script.menus[1]["rows"])
        self.assertIn("nothing to undo", [said.lower() for said in script.said], "Undo ran")

    def test_key_help_is_the_cores_for_a_btspeak_over_the_screen_in_front_and_about_this_apps_own(self):
        script = self.run_script([("app", "Keyboard"), ("app", "About"), ("back",)], lambda: menus.home(self.session))
        shown = self.session.app.key_help_on(0, L.KeyDevice.BT_SPEAK, True)
        self.assertEqual(script.shown[0], list(shown.lines), "a line each, the core's, in its order")
        # This device's own keys, then Home's places by their letters alone.
        self.assertIn("Enter: Open the row, or press the button", script.shown[0])
        self.assertIn("t: Today", script.shown[0])
        self.assertEqual(script.shown[1][0], "Lumenna")

    def test_key_help_on_a_place_names_its_commands_and_its_rows_actions_by_their_letters(self):
        self.call("task.add", text="write the chapter")
        # The bar opens on the list's own menu; Shift-Tab goes round to Help.
        script = self.run_script(
            [("bar",), ("shift-tab",), ("menu", "Keyboard"), ("back",)], lambda: tasks.task_list(self.session),
        )
        self.assertIn("u: Undo", script.shown[0])
        # A row's action by its letter, in the sentence case this device asks for.
        self.assertIn("c: Mark done", script.shown[0])
        self.assertFalse(any(line.startswith("t: Today") for line in script.shown[0]), "Home's places are Home's")

    def test_a_menu_bar_command_that_goes_to_a_place_shows_it_and_leaving_it_is_home(self):
        self.call("task.add", text="write the chapter")
        script = self.run_script(
            [("bar",), ("tab",), ("tab",), ("tab",), ("menu", "Tasks"), ("back",), ("back",)],
            lambda: menus.home(self.session),
        )
        self.assertEqual(script.titles[4], "View menu")
        self.assertTrue(script.titles[5].startswith("Tasks"), script.titles)
        self.assertEqual(script.titles[6], "Home")

    def test_quit_from_the_menu_bar_leaves_the_app(self):
        script = self.run_script(
            [("menu", "Tasks"), ("bar",), ("tab",), ("menu", "Quit")],
            lambda: menus.home(self.session),
        )
        self.assertEqual(script.titles[-1], "File menu")

    def test_a_priority_is_chosen_by_the_cores_words(self):
        self.call("task.add", text="file taxes")
        self.run_script(
            [("context", "file taxes", "Edit details"), ("form", {"field:priority": "1"}), ("back",)],
            lambda: tasks.task_list(self.session),
        )
        self.assertEqual(self.task("file taxes")["priority"], 1)

    def test_a_backup_setting_offers_the_cores_options(self):
        script = self.run_script(
            [("menu", "Automatic backups, Every day"), ("choose", "Every week"), ("back",)],
            lambda: preferences.setting_page(self.session, "backups"),
        )
        self.assertEqual(script.offered[0], ["Every 12 hours", "Every day", "Every week", "Off"])
        self.assertEqual(self.call("config.get", key="backup-every")["settings"][0]["value"], "7d")

    # -- what the review of this app found ------------------------------------------------

    def test_back_up_now_on_the_menu_bar_writes_a_backup(self):
        script = self.run_script(
            [("bar",), ("tab",), ("menu", "Back up now"), ("back",)], lambda: menus.home(self.session),
        )
        self.assertEqual(script.titles[2], "File menu")
        # `lum rpc` beside this app may take one of its own: the one said is the one looked for.
        said = next((said for said in script.said if said.startswith("Backed up to ")), "")
        self.assertTrue(Path(said.removeprefix("Backed up to ")).is_file(), script.said)
        self.assertEqual(self.session.files, [], "nothing left unsaved")

    def test_a_filter_typed_over_the_tasks_is_gone_from_tasks_once_left(self):
        self.call("task.add", text="write the chapter p1")
        self.call("task.add", text="buy milk")
        script = self.run_script([("input", "p1"), ("back",)], lambda: tasks.query_tasks(self.session))
        self.assertEqual(len(script.menus[0]["rows"]), 1)
        script = self.run_script([("back",)], lambda: tasks.task_list(self.session))
        self.assertEqual(len(script.menus[0]["rows"]), 2, script.menus[0]["rows"])
        # A saved filter's place keeps the filter it is.
        self.call("filter.add", name="Urgent", query="p1")
        self.store.caught_up()
        script = self.run_script(
            [("back",)], lambda: tasks.task_list(self.session, self.place("Urgent")),
        )
        self.assertEqual(len(script.menus[0]["rows"]), 1, script.menus[0]["rows"])

    # -- places by identifier, blocks where they are lived --------------------------------

    def place(self, title, at=0):
        """The place on Home called `title`, the second of its name where `at` is 1."""
        entries = [entry for entry in self.session.view().sidebar if entry.title == title]
        return entries[at].kind.field_0

    def twins(self):
        """Two projects called Work, as two devices each making one leave them: this one's holds
        one task, the other's two."""
        self.call("project.add", name="Work")
        self.call("task.add", text="mine #Work")
        elsewhere = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, elsewhere, ignore_errors=True)
        other = connect(elsewhere / "profile")
        try:
            other.call("project.add", name="Work")
            other.call("task.add", text="theirs #Work")
            other.call("task.add", text="theirs too #Work")
            other.call("export", format="json", output=str(elsewhere / "theirs.json"))
        finally:
            other.close()
        self.call("import", file=str(elsewhere / "theirs.json"))
        self.store.caught_up()

    def test_two_projects_of_one_name_each_show_and_act_on_their_own(self):
        self.twins()
        shown = {}
        for at in (0, 1):
            script = self.run_script([("back",)], lambda: tasks.task_list(self.session, self.place("Work", at)))
            shown[at] = script.menus[0]["rows"]
        self.assertEqual(sorted(len(rows) for rows in shown.values()), [1, 2], shown)
        two = next(at for at, rows in shown.items() if len(rows) == 2)
        # A task added in it lands there, though the other of its name was made first.
        self.run_script(
            [("app", "New task"), ("input", "#Work a third"), ("back",)],
            lambda: tasks.task_list(self.session, self.place("Work", two)),
        )
        script = self.run_script([("back",)], lambda: tasks.task_list(self.session, self.place("Work", two)))
        self.assertEqual(len(script.menus[0]["rows"]), 3, script.menus[0]["rows"])
        # From Home, Enter opens the one it is on.
        script = self.run_script([("menu", "Work, 3"), ("back",), ("back",)], lambda: menus.home(self.session))
        self.assertEqual(len(script.menus[1]["rows"]), 3, script.menus[1]["rows"])

    def test_m_on_a_project_that_can_be_merged_asks_whether_to_move_or_merge_it(self):
        self.twins()
        script = self.run_script(
            [("key", "Work, 2", "m"), ("choose", "Merge into"), ("choose", "Work"), ("back",)],
            lambda: menus.home(self.session),
        )
        self.assertEqual(len(script.offered[0]), 2, script.offered)
        self.assertEqual([entry.title for entry in self.session.view().sidebar].count("Work"), 1, script.said)
        self.assertEqual(len(self.titles("#Work")), 3)

    def test_a_project_renamed_elsewhere_while_shown_is_shown_under_its_new_name(self):
        self.call("project.add", name="Garden")
        self.call("task.add", text="weed #Garden")
        self.store.caught_up()

        def renamed():
            self.call("project.rename", name="Garden", to="Allotment")
            self.session.app.tick()

        script = self.run_script(
            [
                ("do", renamed), ("wait", lambda: any(entry.title == "Allotment" for entry in self.session.view().sidebar)),
                ("menu", "weed"), ("form", {"field:title": "weed twice"}), ("back",),
            ],
            lambda: tasks.task_list(self.session, self.place("Garden")),
        )
        self.assertFalse(self.session.moved_on, "Enter on a task stays in its list")
        self.assertTrue(script.titles[-1].startswith("Allotment"), script.titles)
        self.assertEqual(self.titles(), ["weed twice"])

    def test_a_project_deleted_elsewhere_while_shown_closes_its_list(self):
        self.call("project.add", name="Garden")
        self.call("task.add", text="weed #Garden")
        self.call("task.add", text="buy milk")
        self.store.caught_up()

        def deleted():
            self.call("project.rm", name="Garden")
            self.session.app.tick()

        script = self.run_script(
            [("menu", "Garden"), ("do", btspeak_stub.given.clear), ("do", deleted), ("wait",), ("back",), ("back",)], lambda: menus.home(self.session),
        )
        # Home, the project, then the tasks, where the app goes on to: never the tasks under its name.
        self.assertTrue(script.titles[2].startswith("Tasks"), script.titles)
        self.assertEqual(len(script.menus[2]["rows"]), 1, script.menus[2]["rows"])
        self.assertEqual([text for how, text in btspeak_stub.given if how == "say"], ["That is no longer here."])

    def test_a_block_over_a_day_long_is_refused_and_asked_again(self):
        script = self.run_script(
            [
                ("app", "New block"),
                ("form", {"field:title": "Retreat", "field:date": "tomorrow", "field:minutes": "2160"}),
                ("form", {"field:minutes": "480"}),
                ("back",),
            ],
            lambda: day.day_plan(self.session),
        )
        self.assertTrue(any("24 hours" in what for what in [*script.said, *map(str, script.shown), *script.prompts]),
                        (script.said, script.shown, script.prompts))
        self.assertEqual(self.call("block.list")["rows"][0]["title"], "Retreat")

    def test_last_nights_block_is_on_today_and_enter_edits_it(self):
        yesterday = datetime.date.today() - datetime.timedelta(days=1)
        self.call("block.add", title="Night shift", at="11:59pm", minutes=24 * 60, date=yesterday.isoformat())
        script = self.run_script(
            [("menu", "Night shift"), ("form", {"field:title": "Nights"}), ("back",)],
            lambda: day.day_plan(self.session),
        )
        self.assertTrue(any("Nights" in row for row in script.menus[-1]["rows"]), script.menus[-1]["rows"])
        self.assertEqual(self.call("block.list")["rows"][0]["title"], "Nights")

    def test_a_sittings_letter_and_menu_reach_its_task(self):
        self.call("task.add", text="draft")
        self.call("block.add", title="Focus", at="11pm", minutes=60, date="today")
        self.run_script(
            [("key", "Focus", "i"), ("choose", "draft"), ("input", ""), ("back",)], lambda: day.day_plan(self.session),
        )
        script = self.run_script(
            [
                ("move", "draft"), ("bar",), ("tab",), ("tab",), ("tab",), ("tab",), ("back",),
                ("key", "draft", "c"), ("back",),
            ],
            lambda: day.day_plan(self.session),
        )
        rows = [menu["rows"] for menu in script.menus]
        self.assertTrue(any("Mark done" in row for menu in rows for row in menu), rows)
        self.assertEqual(self.titles(), [], "done")

    def test_a_command_with_no_row_in_hand_does_nothing_to_a_task_shown_nowhere(self):
        self.call("project.add", name="Garden")
        self.call("project.add", name="Work")
        self.call("task.add", text="weed #Garden")
        script = self.run_script(
            [
                ("menu", "weed"), ("form", {"field:project": "Work"}),
                ("bar",), ("tab",), ("tab",), ("tab",), ("tab",), ("back",),
                ("back",),
            ],
            lambda: tasks.task_list(self.session, self.place("Garden")),
        )
        offered = [row for menu in script.menus if str(menu.get("rows")) for row in menu["rows"]]
        self.assertFalse(any("Mark done" in row or "Move to trash" in row for row in offered), offered)

    def test_a_key_or_a_letter_on_a_task_gone_since_it_was_drawn_leaves_the_next_alone(self):
        self.call("task.add", text="buy milk")
        self.call("task.add", text="call the bank")
        self.store.caught_up()
        self.session.show(L.PlaceTasks())
        drawn = next(row for row in tasks.list_rows(self.session) if row.title == "buy milk")
        self.call("task.rm", id=drawn.key)
        self.store.caught_up()
        for pressed in (lambda: actions.press(self.session, "delete", drawn), lambda: actions.letter(self.session, "c", drawn)):
            said = pressed()
            self.assertEqual(self.titles(), ["call the bank"], said)
            self.assertTrue(said, "why nothing was done is said")

    def test_sync_now_with_nothing_paired_answers_at_once(self):
        # The network answers on a thread of its own: before `send` has done waiting, or after.
        said = preferences.sync_now(self.session)
        self.assertNotIn(said, ("", core.words().syncing))
        with mock.patch.object(self.session, "send", return_value=said), \
                mock.patch.object(self.session, "wait_said", side_effect=AssertionError("it has answered")):
            self.assertEqual(preferences.sync_now(self.session), said)

    def test_an_app_that_stops_responding_ends_in_a_message(self):
        script = play([])
        said = "Lumenna stopped responding."
        with mock.patch.object(menus, "home", side_effect=core.LumennaError(said)), \
                mock.patch.object(self.store.core, "back_up_while_running"):
            self.assertEqual(menus.run(self.store.core), 1)
        self.assertIn(said, script.said + [str(shown) for shown in script.shown])

    def test_about_is_the_cores_lines(self):
        script = play([])
        menus.about(self.session)
        self.assertEqual(script.shown[0], list(core.words().about_lines))

    def test_an_export_is_written_whole_or_not_at_all_and_says_why_not(self):
        self.call("task.add", text="exported")
        folder = self.profile / "out"
        folder.mkdir()
        self.run_script(
            [("menu", "JSON"), ("directory", str(folder)), ("back",)],
            lambda: preferences.setting_page(self.session, "export"),
        )
        [written] = folder.iterdir()
        before = written.read_bytes()
        self.call("task.add", text="another")
        # The core's `save_file` writes beside the file and moves it into place; refused, the disk
        # being full, it leaves the file as it was.
        why = L.could_not_save(written.name, "No space left on device.")
        with mock.patch.object(L, "save_file", side_effect=core.LumennaError(why)):
            script = self.run_script(
                [("menu", "JSON"), ("directory", str(folder)), ("confirm", True), ("back",)],
                lambda: preferences.setting_page(self.session, "export"),
            )
        self.assertEqual(written.read_bytes(), before)
        self.assertIn(why, script.said)

    def test_a_preference_that_cannot_be_kept_says_so_and_loses_nothing(self):
        options.put("something-else", 1)
        full = OSError(errno.ENOSPC, "No space left on device")
        with mock.patch("os.replace", side_effect=full):
            said = preferences.toggle_read_back()
        self.assertEqual(options.load(), {"something-else": 1})
        self.assertIn("btspeak.json", said)
        self.assertNotEqual(preferences.toggle_read_back(), "")
        self.assertTrue(options.get(options.READ_BACK))

    def test_times_and_dates_follow_the_devices_locale(self):
        with mock.patch("locale.setlocale") as chosen:
            core.follow_locale()
        chosen.assert_called_once_with(locale.LC_TIME, "")
        with mock.patch("locale.setlocale", side_effect=locale.Error("unsupported")):
            core.follow_locale()

    def test_the_menu_bar_holds_what_applies_to_the_row_under_the_cursor(self):
        self.run_script([("bar",), ("back",), ("back",)], lambda: tasks.task_list(self.session))
        script = self.run_script(
            [("bar",), ("shift-tab",), ("shift-tab",), ("back",), ("back",)], lambda: tasks.task_list(self.session),
        )
        self.assertNotIn("Task menu", script.titles, "no task, no Task menu's row commands")
        self.call("task.add", text="write the chapter")
        self.call("task.done", id=self.task("write the chapter")["id"])
        script = self.run_script(
            [("bar",), ("shift-tab",), ("shift-tab",), ("back",), ("back",)], lambda: tasks.history(self.session),
        )
        task_menu = script.menus[script.titles.index("Task menu")]["rows"]
        self.assertIn("Mark not done", task_menu)
        self.assertNotIn("Mark done", task_menu)

    def test_only_a_place_that_takes_a_task_says_how_to_add_one(self):
        def empty(start):
            shown = self.run_script([("back",)], start).menus[0]["empty"]
            return shown() if callable(shown) else shown

        self.assertIn("Press a to add one", empty(lambda: tasks.task_list(self.session)))
        for start in (tasks.history, tasks.trash):
            self.assertNotIn("Press a", empty(lambda start=start: start(self.session)))
        self.assertNotIn("Press a", empty(lambda: tasks.task_list(self.session, L.PlaceReview())))

    def test_projects_on_the_menu_bar_opens_home_on_them_unfolded(self):
        self.call("project.add", name="Work")
        self.call("task.add", text="something")
        for _ in range(2):
            # Twice: it never folds what it finds open.
            self.run_script(
                [("menu", "Tasks"), ("bar",), ("tab",), ("tab",), ("tab",), ("menu", "Projects"), ("back",)],
                lambda: menus.home(self.session),
            )
            held = self.session.view().sidebar_held.focus
            entry = next(entry for entry in self.session.view().sidebar if entry.key == held)
            self.assertEqual((entry.title, entry.expanded), ("Projects", True))

    def test_a_blocks_filter_ending_in_a_name_begun_is_offered_what_would_finish_it(self):
        self.call("project.add", name="Work")
        self.call("project.add", name="Workshop")
        self.store.caught_up()
        self.session.show(L.PlaceToday())
        script = play([("form", {"field:title": "Making", "field:start": "11pm", "field:task_filter": "#Wo"}), ("choose", "Workshop")])
        actions.key(self.session, "new-block")
        self.assertTrue(script.finished(), script.steps)
        self.assertEqual(script.offered[-1], ["Work, project", "Workshop, project"])

    # -- settings and data --------------------------------------------------------------

    def test_a_setting_with_few_values_is_a_choice(self):
        script = self.run_script(
            [("menu", "Announcements"), ("choose", "Terse"), ("back",)],
            lambda: preferences.setting_page(self.session, "planning"),
        )
        self.assertEqual(self.call("config.get", key="verbosity")["settings"][0]["value"], "terse")
        # The page's heading is the core's: its title, then its caption.
        planning = next(page for page in L.settings_pages(False, True) if page.id == "planning")
        self.assertEqual(script.titles[0], planning.heading)
        self.assertTrue(script.titles[0].startswith("Planning. "), script.titles)
        # A setting's row is the core's line: its name, then what it holds.
        self.assertIn("Announcements, Full sentences", script.menus[0]["rows"])

    def test_a_time_setting_shows_and_takes_hours_and_minutes(self):
        self.run_script(
            [("menu", "Day starts, 08:00"), ("input", "9:30am"), ("back",)],
            lambda: preferences.setting_page(self.session, "planning"),
        )
        self.assertEqual(self.call("config.get", key="day-start")["settings"][0]["value"], "09:30")

    def test_an_export_goes_to_the_chosen_folder_and_imports_back(self):
        self.call("task.add", text="exported")
        folder = self.profile / "out"
        folder.mkdir()
        self.run_script(
            [("menu", "JSON"), ("directory", str(folder)), ("back",)],
            lambda: preferences.setting_page(self.session, "export"),
        )
        written = list(folder.iterdir())
        self.assertEqual(len(written), 1, written)
        said = play([("file", str(written[0]))])
        self.assertTrue(preferences.import_file(self.session))
        self.assertTrue(said.finished())

    def test_a_csv_of_an_unknown_column_is_asked_about_as_it_is_imported(self):
        file = self.profile / "Work.csv"
        file.write_text("Task,Client\nCall the bank,Acme\n")
        script = self.run_script(
            [("file", str(file)), ("choose", "A field of its own, called Client")], lambda: preferences.import_file(self.session)
        )
        rows = self.call("task.list", query="Client=Acme")["rows"]
        self.assertEqual([row["title"] for row in rows], ["Call the bank"], script)

    def test_the_pairing_code_is_copied_only_when_asked(self):
        btspeak_stub._clipboard[0] = "the person's own"
        # Waiting shows the code, and leaves the clipboard alone.
        script = play([("choose", "Wait with a code"), ("wait",), ("back",)])
        preferences.pair(self.session)
        self.assertTrue(script.finished(), script.steps)
        self.assertEqual(btspeak_stub._clipboard[0], "the person's own")
        self.assertFalse(any("copied" in said for said in script.said), script.said)
        # Copy code puts it there.
        script = play([("choose", "Wait with a code"), ("wait",), ("menu", "Copy code"), ("back",)])
        preferences.pair(self.session)
        self.assertTrue(script.finished(), script.steps)
        self.assertIn("The code is copied, so it can be pasted on the other device.", script.said)
        self.assertNotEqual(btspeak_stub._clipboard[0], "the person's own")

    def pairing(self):
        return preferences.pairing_view(self.session)

    def test_a_pairing_whose_end_is_said_a_turn_after_it_closes_still_says_with_which_device(self):
        # A turn draws the app as it is when it is handed on, which may be ahead of what it says.
        self.session.send(L.ShellEventDevices(L.DevicesEventShow()))
        self.assertIsNone(self.pairing())
        later = types.SimpleNamespace(
            view=self.session.view(), lines=self.session.lines(), described=self.session.described(),
            files=[], said=["Paired with laptop"], background=None, opening=[],
        )
        timer = threading.Timer(0.3, lambda: self.store.core.turns.put(later))
        timer.start()
        self.addCleanup(timer.join)
        self.assertEqual(preferences.pairing_screen(self.session), "Paired with laptop")

    def pairing_as(self, *shown):
        """The pairing the app shows, made up, `shown` one after another as each is answered or
        begun, then none: no test looks on the network, where it could meet a person's own. Gives
        what is sent, and what is still to be shown."""
        words = self.session.view().devices.words
        sent, left = [], list(shown)

        def view(_session):
            if not left:
                return None
            made = dict(name="this", theirs="", mine=None, running=True, waiting=True, finding=False, words=None,
                        problem=None, going_on=None, mine_line=None, matching=None, question=None, status=words.looking, number=0)
            return types.SimpleNamespace(**{**made, **left[0]})

        def send(event, *_):
            event = event.field_0.field_0
            answer = (event.number, event.matched) if hasattr(event, "matched") else ()
            sent.append((type(event).__name__, *answer) if answer else type(event).__name__)
            if left:
                left.pop(0)
            return ""

        for patched in (mock.patch.object(preferences, "pairing_view", view),
                        mock.patch.object(self.session, "send", send),
                        mock.patch.object(self.session, "wait_said", lambda _for: "Paired with laptop")):
            patched.start()
            self.addCleanup(patched.stop)
        return sent, left

    def test_a_device_is_found_on_this_network_first_of_the_ways(self):
        self.session.send(L.ShellEventDevices(L.DevicesEventShow()))
        words = self.session.view().devices.words
        # Opened, then looking, then gone over to waiting (the row under where it stands), then paired.
        sent, _ = self.pairing_as({}, {}, {"finding": True})
        script = play([("choose", "Find a device on this network"), ("menu", 1)])
        preferences.pair(self.session)
        self.assertEqual(script.offered[0], [words.find, words.wait, words.join])
        self.assertEqual(sent, ["PairEventOpen", "PairEventFind", "PairEventWait"])
        rows = script.menus[0]["rows"]
        self.assertEqual(rows[1], words.wait, "the other way, while it looks")
        self.assertNotIn(words.find, rows)

    def words_asked(self, number, *words):
        return {"finding": True, "waiting": False, "number": number, "words": list(words), "question": ", ".join(words)}

    def test_each_question_about_the_words_is_answered_by_the_number_it_was_shown_with(self):
        self.session.send(L.ShellEventDevices(L.DevicesEventShow()))
        words = self.session.view().devices.words
        # The same words again are another question.
        first, again = (self.words_asked(number, "apple", "river", "stone") for number in (4, 5))
        sent, _ = self.pairing_as(first, again)
        script = play([("menu", words.match_no), ("menu", words.match_yes)])
        self.assertEqual(preferences.pairing_screen(self.session), "Paired with laptop")
        self.assertEqual(script.titles, ["apple, river, stone"] * 2)
        self.assertEqual([menu["rows"] for menu in script.menus], [[words.match_yes, words.match_no]] * 2)
        self.assertEqual(sent, [("PairEventAnswer", 4, False), ("PairEventAnswer", 5, True)])

    def test_leaving_the_question_about_the_words_says_they_differ(self):
        self.session.send(L.ShellEventDevices(L.DevicesEventShow()))
        sent, _ = self.pairing_as(self.words_asked(4, "apple", "river", "stone"))
        play([("back",)])
        preferences.pairing_screen(self.session)
        self.assertEqual(sent, [("PairEventAnswer", 4, False)])

    def test_words_taken_back_close_their_question_which_answers_nothing(self):
        self.session.send(L.ShellEventDevices(L.DevicesEventShow()))
        looking = {"finding": True, "number": 4}
        ended = {"running": False, "waiting": False, "problem": "Pairing was given up."}
        sent, left = self.pairing_as(self.words_asked(4, "apple", "river", "stone"), looking, ended)
        # The other person says no while the question is up, then this one leaves.
        script = play([("do", lambda: left.pop(0)), ("back",)])
        preferences.pairing_screen(self.session)
        self.assertTrue(script.finished(), script.steps)
        self.assertEqual(script.titles[0], "apple, river, stone")
        self.assertNotEqual(script.titles[-1], "apple, river, stone")
        self.assertEqual(sent, ["PairEventCancel", "PairEventCancel"], "neither yes nor no")

    def test_a_pairing_screen_left_any_way_leaves_no_pairing_running(self):
        self.session.send(L.ShellEventDevices(L.DevicesEventShow()))
        sent, _ = self.pairing_as({"finding": True}, {"running": False, "problem": "Pairing was given up."})
        play([("back",)])
        preferences.pairing_screen(self.session)
        self.assertEqual(sent, ["PairEventCancel", "PairEventCancel"], "given up, then put away")
        # A dialog of the device's failing under it.
        sent.clear()
        sent, _ = self.pairing_as({"finding": True})
        with mock.patch.object(preferences.dialogs, "dynamic_menu", side_effect=OSError("no keyboard")):
            with self.assertRaises(OSError):
                preferences.pairing_screen(self.session)
        self.assertEqual(sent, ["PairEventCancel"])

    # The two find each other by DNS-SD. On a Mac that needs the Local Network permission for the
    # Python running it: without it the system answers nothing, and they never meet.
    def test_pairing_by_a_typed_code_compares_the_words_and_syncs(self):
        other_profile = Path(tempfile.mkdtemp())
        other = connect(other_profile)
        try:
            other.call("task.add", text="from the other device")
            waiting = other.begin("pair", local_only=True, name="laptop")
            code = other.pairing.get(timeout=30)["code"]

            def confirm_there():
                event = other.pairing.get(timeout=60)
                other.call("pair.confirm", match=bool(event.get("words")), number=event.get("number"))

            threading.Thread(target=confirm_there, daemon=True).start()
            # Something else on the clipboard is never taken for the code.
            btspeak_stub._clipboard[0] = "not the code"
            script = play([
                ("choose", "Pair using this code"),
                # Typed back without its hyphens, in capitals.
                ("input", code.replace("-", "").upper()),
                # However long the two take to meet: the page is drawn again at each tick meanwhile.
                ("wait", lambda: self.pairing() is None or bool(self.pairing().words)),
                ("menu", "Yes, they match"),
                ("wait", lambda: self.pairing() is None),
            ])
            said = preferences.pair(self.session)
            self.assertTrue(script.finished(), script.steps)
            self.assertIn("Paired with laptop", said)
            # That it is finishing is said as it is, not with how it ended.
            self.assertIn(("say", "The words match. Waiting for the same answer on the other device."), btspeak_stub.given)
            self.assertTrue(any(asked.startswith("Pair a device.") for asked in script.prompts), script.prompts)
            self.assertEqual(script.offered[0], ["Find a device on this network", "Wait with a code", "Pair using this code"])
            self.assertEqual(waiting.result(timeout=60)["result"], "paired")
            self.assertIn("from the other device", self.titles())
        finally:
            other.close()
            shutil.rmtree(other_profile, ignore_errors=True)


if __name__ == "__main__":
    unittest.main()
