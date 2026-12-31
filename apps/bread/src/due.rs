//! Reminders: looked for every half minute, whether Lumenna is in front or not (the app runs as a
//! daemon, as the readers' own apps do), and shown over whatever the reader is doing, the phone's
//! braille terminal included, since a reminder is meant to interrupt.
//!
//! Each reminder due is the notification centre's question with its alert (a long beep and a long
//! vibration on the eReader): its first answer opens Lumenna on the reminders due, at it, for every
//! action; Exit (the E chord) or the second answer dismisses it. One dealt with elsewhere takes its
//! question off the display, or keeps it from staying there as its turn comes. A summary of what was missed (the
//! reader was asleep, which Lumenna never wakes it from) is a toast. Reminders due are also a list
//! of their own, each reminder's buttons its actions, handed back by their ids.

use std::time::Duration;

use bread_ui::{Ctx, Feedback, Item, Notice, Screen, SystemKey, View};
use lumenna_app::{ActingOn, DueEvent, Side};
use lumenna_ffi::ShellEvent;

use crate::menus;
use crate::state::{List, Lumenna};

/// How often to look for what came due.
const LOOK_EVERY: Duration = Duration::from_secs(30);

/// How many looks between asking whether an automatic backup is due: at the first, then hourly.
const BACKUP_EVERY: u32 = 120;

/// How many questions after one it can still be closed: the runtime forgets those older than its
/// last sixty-four, and refuses to close one it has forgotten.
const CLOSABLE: u32 = 60;

/// A reminder's question, until it is answered.
pub struct Question {
    /// Which it is, of all asked.
    number: u32,
    key: SystemKey,
    /// The reminder it asks about.
    id: String,
    /// The reminder was dealt with elsewhere: the answer is the question closing, not the person's.
    withdrawn: bool,
}

/// Starts looking, from the moment the screens are up: first back over the last day, for what came
/// due while the reader was off.
pub fn start(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    lumenna.send(ShellEvent::Due(DueEvent::LookBack));
    lumenna.looked = jiff::Timestamp::now();
    ui.after(LOOK_EVERY, look);
}

/// What changed elsewhere taken in, and what came due since the last look asked for.
fn look(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    lumenna.app.tick();
    close_withdrawn(lumenna, ui);
    if lumenna.looks.is_multiple_of(BACKUP_EVERY) {
        back_up_if_due(lumenna, ui);
    }
    lumenna.looks = lumenna.looks.wrapping_add(1);
    let since = lumenna.looked.to_string();
    lumenna.looked = jiff::Timestamp::now();
    lumenna.send(ShellEvent::Due(DueEvent::Look { since, now: None }));
    ui.after(LOOK_EVERY, look);
}

/// The automatic backup, if one is due, off the app's thread; said only if it failed.
fn back_up_if_due(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    let device = std::sync::Arc::clone(&lumenna.device);
    ui.spawn(move || device.back_up_if_due().err().map(|error| error.to_string()), |_, ui, failed| {
        if let Some(failed) = failed {
            ui.toast(Notice::new(lumenna_records::words::backup_failed(&failed)).log());
        }
    });
}

/// What came due and was not shown yet, shown: each reminder a question, a summary a toast.
pub fn notify(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    withdraw(lumenna, ui);
    let new: Vec<_> = lumenna.view.due.iter().filter(|due| !lumenna.notified.contains(&due.id)).cloned().collect();
    for due in new {
        lumenna.notified.push(due.id.clone());
        if !asked(&due) {
            ui.toast(Notice::new(due.text.clone()).sound(Feedback::Code(3)).log());
            continue;
        }
        let dismiss = due.buttons.iter().find(|button| button.id == "dismiss").map(|button| button.title.clone()).unwrap_or_default();
        let notice = Notice::new(due.text.clone()).answers(lumenna.words.braille.open_reminder.clone(), dismiss).sound(Feedback::Alert).log();
        let id = due.id.clone();
        lumenna.questions_asked = lumenna.questions_asked.wrapping_add(1);
        let number = lumenna.questions_asked;
        let key = ui.system_question(notice, move |lumenna: &mut Lumenna, ui, answer| {
            let withdrawn = lumenna.questions.iter().any(|asked| asked.number == number && asked.withdrawn);
            lumenna.questions.retain(|asked| asked.number != number);
            // The next one is on the display now: closed, if its reminder was dealt with meanwhile.
            close_withdrawn(lumenna, ui);
            match answer {
                Some(true) => {
                    ui.focus(lumenna.activity);
                    open_at(lumenna, ui, Some(id.clone()));
                    lumenna.send(ShellEvent::Hold(Side::Due, id.clone()));
                }
                Some(false) if !withdrawn => {
                    let dismiss = lumenna.view.due.iter().find(|due| due.id == id).and_then(|due| due.buttons.iter().find(|button| button.id == "dismiss"));
                    lumenna.dismissing = dismiss.map(|button| button.said.clone());
                    lumenna.send(ShellEvent::Due(DueEvent::Press { id: id.clone(), button: "dismiss".to_owned() }));
                }
                Some(false) | None => {}
            }
        });
        lumenna.questions.push(Question { number, key, id: due.id, withdrawn: false });
    }
    // Forget what is no longer due, so the list does not grow.
    let due: Vec<String> = lumenna.view.due.iter().map(|due| due.id.clone()).collect();
    lumenna.notified.retain(|id| due.contains(id));
}

/// Takes back the questions about reminders no longer due: dealt with on another device, or in
/// Lumenna's own list.
fn withdraw(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    let mut any = false;
    for asked in &mut lumenna.questions {
        if !asked.withdrawn && !lumenna.view.due.iter().any(|due| due.id == asked.id) {
            asked.withdrawn = true;
            any = true;
        }
    }
    if any {
        close_withdrawn(lumenna, ui);
    }
}

/// Closes the questions taken back. Only one on the display closes; one waiting behind another
/// shows in its turn, so they are closed again as each is answered, and at each look.
fn close_withdrawn(lumenna: &Lumenna, ui: &mut Ctx<Lumenna>) {
    for asked in lumenna.questions.iter().filter(|asked| asked.withdrawn && lumenna.questions_asked.wrapping_sub(asked.number) < CLOSABLE) {
        ui.close_system(asked.key);
    }
}

/// Whether a reminder due is the notification centre's question, rather than a toast: whatever
/// offers more than Dismiss (Snooze, Carry Forward, Replan, Stop Timer), each a button of the
/// core's. A summary of what was missed offers Dismiss alone, as does nothing else; a sitting's
/// planned length run out has no Snooze but its Stop Timer, so it is asked.
fn asked(due: &lumenna_app::Due) -> bool {
    due.buttons.iter().any(|button| button.id != "dismiss")
}

/// The reminders due, looked back for over the last day by the app's own clock as the list opens.
pub fn open(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    open_at(lumenna, ui, None);
}

/// The reminders due, on the reminder `at`.
fn open_at(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, at: Option<String>) {
    lumenna.send(ShellEvent::Due(DueEvent::LookBack));
    lumenna.push(ui, DueScreen { shown: false, at });
}

/// The choice that opens what a reminder is about, beside its buttons' ids.
const OPEN: &str = "open";

/// The reminder `id`'s `button`, handed back by its id, or what it is about shown over Home: every
/// screen over it closes first, since its place is what was asked for.
fn press(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, id: &str, button: &str) {
    let id = id.to_owned();
    if button != OPEN {
        return lumenna.send(ShellEvent::Due(DueEvent::Press { id, button: button.to_owned() }));
    }
    crate::home::go_home(lumenna, ui);
    // Once Home has asked for itself again, as it does coming to the top.
    ui.sender().send(move |lumenna: &mut Lumenna, _| lumenna.send(ShellEvent::Due(DueEvent::Open(id))));
}

struct DueScreen {
    /// Whether any has been shown, so that the last dealt with closes the list.
    shown: bool,
    /// The reminder to open on.
    at: Option<String>,
}

impl Screen<Lumenna> for DueScreen {
    fn view(&mut self, lumenna: &Lumenna) -> View<Lumenna> {
        if !lumenna.view.due.is_empty() {
            self.shown = true;
        }
        let items: Vec<_> = lumenna
            .view
            .due
            .iter()
            .map(|due| {
                let mut item = Item::new(due.id.clone(), due.text.clone());
                // What it is about first, where it is about one thing.
                let opens = due.opens.then(|| (OPEN.to_owned(), lumenna.words.open_about.clone()));
                let buttons: Vec<(String, String)> = opens.into_iter().chain(due.buttons.iter().map(|b| (b.id.clone(), b.title.clone()))).collect();
                let (id, choices) = (due.id.clone(), buttons.clone());
                item = item.open(move |_, ui| {
                    let (id, choices) = (id.clone(), choices.clone());
                    ui.choose(choices.iter().map(|(_, title)| title.clone()).collect(), 0, move |lumenna: &mut Lumenna, ui, at| {
                        if let Some((button, _)) = at.and_then(|at| choices.get(at)) {
                            press(lumenna, ui, &id, button);
                        }
                    });
                });
                for (button, title) in buttons {
                    let id = due.id.clone();
                    item = item.action(title, move |lumenna: &mut Lumenna, ui| press(lumenna, ui, &id, &button));
                }
                // Its buttons' letters, the core's; Space with D dismisses it, as it deletes a row.
                menus::with_letters(item, &ActingOn::Held(Side::Due, due.id.clone()), &[])
            })
            .collect();
        lumenna.drawing(&items);
        View::List { items, empty: lumenna.words.braille.nothing_due.clone() }
    }

    fn stands(&self, lumenna: &Lumenna) -> bool {
        !(self.shown && lumenna.view.due.is_empty())
    }

    fn on_top(&mut self, lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
        lumenna.show(ui, List::Side(Side::Due), self.at.take());
    }

    fn moved(&mut self, lumenna: &mut Lumenna, _ui: &mut Ctx<Lumenna>, key: Option<&str>) {
        lumenna.moved(List::Side(Side::Due), key);
    }

    fn closed(&mut self, lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
        lumenna.left(List::Side(Side::Due));
        lumenna.closed_screen(ui);
    }
}

#[cfg(test)]
mod tests {
    use lumenna_app::Due;
    use lumenna_app::due::DueButton;

    fn due(buttons: &[&str]) -> Due {
        Due {
            id: "reminder".to_owned(),
            title: String::new(),
            text: String::new(),
            block: None,
            firings: Vec::new(),
            opens: false,
            buttons: buttons.iter().map(|id| DueButton { id: (*id).to_owned(), title: String::new(), letter: String::new(), said: String::new() }).collect(),
        }
    }

    #[test]
    fn a_summary_of_what_was_missed_offering_dismiss_alone_is_a_toast() {
        assert!(!super::asked(&due(&["dismiss"])));
    }

    #[test]
    fn a_timer_run_out_with_no_snooze_is_still_asked_for_its_stop_timer() {
        assert!(super::asked(&due(&["stop", "dismiss"])));
        assert!(super::asked(&due(&["dismiss", "snooze"])));
    }

    #[test]
    fn the_energy_check_in_is_asked_for_its_low_today_answer() {
        assert!(super::asked(&due(&["low", "dismiss"])));
    }
}
