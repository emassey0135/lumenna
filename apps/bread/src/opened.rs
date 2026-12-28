//! What the app opens of its own over the places, shown while the app has it open: a proposal
//! (Replan from Now, Plan the Day) and a task's or block's reminders. Exit asks the app to close it.

use bread_ui::{Ctx, Item, Screen, View};
use lumenna_app::{ActingOn, ProposalEvent, Side};
use lumenna_ffi::ShellEvent;

use crate::{menus, rows};
use crate::state::{List, Lumenna};

/// What the app has open now, shown over the screens if it is not already.
pub fn follow(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
    if lumenna.view.proposal.is_some() && !lumenna.proposal_shown {
        lumenna.proposal_shown = true;
        lumenna.push(ui, ProposalScreen);
    }
    if lumenna.view.reminders.is_some() && !lumenna.reminders_shown {
        lumenna.reminders_shown = true;
        lumenna.push(ui, RemindersScreen);
    }
}

/// Replan from Now or Plan the Day: each change checked by Enter and reworded in place, the
/// changes the app would not fit, its other options, then Apply and Cancel.
struct ProposalScreen;

impl Screen<Lumenna> for ProposalScreen {
    fn view(&mut self, lumenna: &Lumenna) -> View<Lumenna> {
        let Some(proposal) = &lumenna.view.proposal else { return View::List { items: Vec::new(), empty: String::new() } };
        let words = &proposal.words;
        let mut items = Vec::new();
        items.push(Item::new("heading", proposal.heading.clone()));
        if let Some(refusal) = &proposal.refusal {
            items.push(Item::new("refusal", refusal.clone()));
        }
        if proposal.ready && proposal.changes.is_empty() {
            items.push(Item::new("nothing", words.nothing.clone()));
        }
        for (index, change) in proposal.changes.iter().enumerate() {
            let at = u32::try_from(index).unwrap_or(u32::MAX);
            items.push(Item::new(format!("change{index}"), change.read.clone()).check(change.checked, move |lumenna: &mut Lumenna, _, on| {
                lumenna.send(ShellEvent::Proposal(ProposalEvent::Check { index: at, on }));
            }));
        }
        for (index, line) in proposal.unfit_lines.iter().enumerate() {
            items.push(Item::new(format!("unfit{index}"), line.clone()));
        }
        if !proposal.others.is_empty() {
            items.push(Item::new("others", words.others.clone()));
        }
        for (index, other) in proposal.others.iter().enumerate() {
            let at = u32::try_from(index).unwrap_or(u32::MAX);
            items.push(Item::new(format!("other{index}"), other.clone()).open(move |lumenna: &mut Lumenna, _| lumenna.send(ShellEvent::Proposal(ProposalEvent::Take(at)))));
        }
        if !proposal.changes.is_empty() {
            items.push(Item::new("apply", proposal.apply_line.clone()).open(|lumenna: &mut Lumenna, _| lumenna.send(ShellEvent::Proposal(ProposalEvent::Apply))));
        }
        items.push(Item::new("close", words.cancel.clone()).open(|lumenna: &mut Lumenna, _| lumenna.send(ShellEvent::Proposal(ProposalEvent::Close))));
        View::List { items, empty: String::new() }
    }

    fn loaded(&self, lumenna: &Lumenna) -> bool {
        lumenna.view.proposal.as_ref().is_some_and(|p| p.ready)
    }

    fn stands(&self, lumenna: &Lumenna) -> bool {
        lumenna.view.proposal.is_some()
    }

    fn back(&mut self, lumenna: &mut Lumenna, _ui: &mut Ctx<Lumenna>) -> bool {
        lumenna.send(ShellEvent::Proposal(ProposalEvent::Close));
        true
    }

    fn closed(&mut self, lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
        lumenna.proposal_shown = false;
        lumenna.closed_screen(ui);
    }
}

/// A task's or block's reminders, each with its actions, then the list's own (Add Reminder).
struct RemindersScreen;

impl Screen<Lumenna> for RemindersScreen {
    fn view(&mut self, lumenna: &Lumenna) -> View<Lumenna> {
        let Some(list) = &lumenna.view.reminders else { return View::List { items: Vec::new(), empty: String::new() } };
        let mut items = Vec::new();
        for (index, reminder) in list.reminders.iter().enumerate() {
            let words = lumenna.lines.reminders.get(index).map_or_else(|| reminder.words.clone(), |line| line.text.clone());
            let on = ActingOn::Held(Side::Reminders, reminder.id.clone());
            let opening = on.clone();
            let item = Item::new(reminder.id.clone(), words).open(move |lumenna: &mut Lumenna, _| {
                rows::open(lumenna, &opening);
            });
            items.push(menus::with_letters(rows::with_actions(item, &on, &reminder.offered), Some(&on), &reminder.offered));
        }
        for offered in &list.offered {
            let action = offered.clone();
            let item = Item::new(format!("add:{:?}", offered.kind), offered.sentence.clone()).open(move |lumenna: &mut Lumenna, _| {
                lumenna.send(ShellEvent::ActOn(ActingOn::Reminders, action.clone()));
            });
            items.push(menus::with_letters(item, Some(&ActingOn::Reminders), &list.offered));
        }
        lumenna.drawing(&items);
        View::List { items, empty: String::new() }
    }

    fn stands(&self, lumenna: &Lumenna) -> bool {
        lumenna.view.reminders.is_some()
    }

    fn on_top(&mut self, lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
        lumenna.show(ui, List::Side(Side::Reminders), None);
    }

    fn moved(&mut self, lumenna: &mut Lumenna, _ui: &mut Ctx<Lumenna>, key: Option<&str>) {
        lumenna.moved(List::Side(Side::Reminders), key.filter(|key| !key.starts_with("add:")));
    }

    fn back(&mut self, lumenna: &mut Lumenna, _ui: &mut Ctx<Lumenna>) -> bool {
        lumenna.send(ShellEvent::CloseReminders);
        true
    }

    fn closed(&mut self, lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>) {
        lumenna.reminders_shown = false;
        lumenna.left(List::Side(Side::Reminders));
        lumenna.closed_screen(ui);
    }
}
