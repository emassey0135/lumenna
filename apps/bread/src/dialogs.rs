//! A dialog the core describes (`DialogShown`: a question, the task form, the block form, quick
//! add), asked with the reader's own dialogs, as BTSpeak asks with its device's: a yes or no with
//! `confirm`, a line with `ask_line`, a pick with `choose`, and anything with more than one control
//! as the reader's form, worked live (bread-ui's `LiveForm`). What the person did goes through the
//! core's `control_event` as they do it, as Orbit's dialog sends it: a line as it is confirmed, a
//! choice as it is made, a check as it is flipped; the confirm row presses its default button. The
//! form shows the core's description as it changes, what it was sent held until the core has it,
//! so a refusal stays on the form among its lines. A refused save leaves the dialog open: it is
//! asked again, on what the core kept.

use std::collections::HashMap;

use bread_ui::{Action, Ctx, Field, FormChange, LiveForm};
use lumenna_app::dialog::{ControlMove, ControlSends, ControlShown, ControlType, DialogShown, control_event, holds, takes};
use lumenna_ffi::ShellEvent;

use crate::state::Lumenna;

/// Asks `dialog` with the reader's own dialogs; the answer is sent to the app.
pub fn ask(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, dialog: DialogShown) {
    let taking: Vec<&ControlShown> = dialog.controls.iter().filter(|c| c.kind != ControlType::Text).collect();
    let buttons: Vec<&ControlShown> = taking.iter().copied().filter(|c| c.kind == ControlType::Button).collect();
    let inputs: Vec<&ControlShown> = taking.iter().copied().filter(|c| c.kind != ControlType::Button).collect();
    // Its title and the lines before its first control, which the reader's dialogs have no
    // place for but the prompt.
    let prompt = dialog.prompt.clone();
    // A live form still up asking an earlier dialog goes first: closed over what follows, it would
    // take that with it.
    if let Some(form) = lumenna.live.take() {
        ui.close_form(form);
    }
    lumenna.asking = Some(dialog.id.clone());
    crate::log::log(format!("ask {} inputs={} answers={} kinds={:?}", dialog.id, inputs.len(), answers(&buttons).len(), dialog.controls.iter().map(|c| format!("{:?}", c.kind)).collect::<Vec<_>>()));

    match (inputs.as_slice(), answers(&buttons).as_slice()) {
        // Only buttons, one of them the answer and the other Cancel: the reader's yes or no.
        ([], [yes]) => {
            let (yes, dialog) = ((*yes).clone(), dialog.clone());
            ui.confirm(prompt, move |lumenna: &mut Lumenna, ui, answered| {
                if answered { press(lumenna, ui, &dialog, &yes) } else { cancel(lumenna, &dialog) }
            });
        }
        // Only buttons, several answers: chosen from a list, after the question is said.
        ([], answers) => {
            let titles = answers.iter().map(|b| b.label.clone()).collect();
            let (answers, dialog): (Vec<ControlShown>, _) = (answers.iter().map(|b| (*b).clone()).collect(), dialog.clone());
            ui.say(prompt);
            ui.choose(titles, 0, move |lumenna: &mut Lumenna, ui, chosen| match chosen.and_then(|at| answers.get(at)) {
                Some(button) => press(lumenna, ui, &dialog, button),
                None => cancel(lumenna, &dialog),
            });
        }
        // One line, answered by its button: the reader's line, labelled by the question.
        ([line], _) if matches!(line.kind, ControlType::Line | ControlType::Lines) => {
            // Quick add's hint names a key no reader has (Down arrow).
            let hint = if line.sends == ControlSends::QuickAdd { "" } else { line.hint.as_str() };
            // Why a line to add was refused comes after it, where a question's reason is in its prompt.
            let refused = lumenna.view.add_refused.as_deref().filter(|_| line.sends == ControlSends::QuickAdd).unwrap_or_default();
            let label = lumenna_app::screen::prompt(&[refused, prompt.as_str(), hint, line.label.as_str()]);
            let (line, dialog) = ((*line).clone(), dialog.clone());
            ui.ask_line(label, line.value.clone(), line.kind == ControlType::Lines, move |lumenna: &mut Lumenna, ui, text| match text {
                // A line written in the quick-add or filter language is offered what would finish its
                // last word first, since the reader's line cannot complete as it is typed.
                Some(text) => {
                    let syntax = line.syntax;
                    crate::complete::finished(lumenna, ui, text, syntax, move |lumenna: &mut Lumenna, ui, text| submit(lumenna, ui, &dialog, &line, &text));
                }
                None => cancel(lumenna, &dialog),
            });
        }
        // One list to pick from: the reader's choice, after the question is said, each choice with
        // why it is offered.
        ([list], _) if list.kind == ControlType::List => {
            let titles = list.option_lines.clone();
            let selected = list.selected.map_or(0, |at| at as usize);
            let (list, dialog) = ((*list).clone(), dialog.clone());
            ui.say(prompt);
            ui.choose(titles, selected, move |lumenna: &mut Lumenna, ui, chosen| match chosen.and_then(|at| list.options.get(at)) {
                Some(option) => submit(lumenna, ui, &dialog, &list, &option.id.clone()),
                None => cancel(lumenna, &dialog),
            });
        }
        // Anything else is a form, worked live.
        _ => form(lumenna, ui, dialog),
    }
}

/// The buttons that answer: every one but Cancel.
fn answers<'a>(buttons: &[&'a ControlShown]) -> Vec<&'a ControlShown> {
    buttons.iter().copied().filter(|button| !button.cancel).collect()
}

/// The dialog `id` as the core describes it now, while it does.
fn shown<'a>(lumenna: &'a Lumenna, id: &str) -> Option<&'a DialogShown> {
    lumenna.described.dialog.as_ref().filter(|dialog| dialog.id == id)
}

/// `dialog` as the reader's form, worked live: its lines to read, lines, choices and checks, its
/// default button the confirm row and its Cancel the cancel row, on the control it opens on.
fn form(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, dialog: DialogShown) {
    lumenna.held.clear();
    let id = dialog.id.clone();
    let button = |which: fn(&ControlShown) -> bool| dialog.controls.iter().find(|c| c.kind == ControlType::Button && which(c)).map(|c| c.label.clone());
    let mut form = LiveForm::new(dialog.prompt.clone(), {
        let id = id.clone();
        move |lumenna: &Lumenna| shown(lumenna, &id).map(|dialog| fields(dialog, &lumenna.held)).unwrap_or_default()
    })
    .stands({
        let id = id.clone();
        move |lumenna: &Lumenna| shown(lumenna, &id).is_some()
    })
    .on_change({
        let id = id.clone();
        move |lumenna: &mut Lumenna, ui, change| match change {
            FormChange::Pressed { key } => pressed(lumenna, ui, &id, &key),
            // What would finish a line's last word first, as for a line asked alone.
            FormChange::Line { key, value } => {
                let syntax = shown(lumenna, &id).and_then(|dialog| dialog.controls.iter().find(|c| c.key == key)).and_then(|c| c.syntax);
                let id = id.clone();
                crate::complete::finished(lumenna, ui, value, syntax, move |lumenna: &mut Lumenna, _, value| changed(lumenna, &id, FormChange::Line { key, value }));
            }
            change => changed(lumenna, &id, change),
        }
    })
    // The reader's form has nowhere for a hint but the menu key on its field.
    .actions({
        let id = id.clone();
        move |lumenna: &Lumenna, key| {
            let control = shown(lumenna, &id).and_then(|dialog| dialog.controls.iter().find(|c| c.key == key && !c.hint.is_empty()));
            control.map(|control| Action::new(control.hint.clone(), |_: &mut Lumenna, _| {})).into_iter().collect()
        }
    })
    .on_confirm({
        let id = id.clone();
        move |lumenna: &mut Lumenna, ui| {
            let Some(dialog) = shown(lumenna, &id).cloned() else { return };
            match dialog.controls.iter().find(|control| control.default) {
                Some(default) => press(lumenna, ui, &dialog, default),
                None => lumenna.answered(&dialog),
            }
        }
    })
    .on_cancel(move |lumenna: &mut Lumenna, _| match shown(lumenna, &id).cloned() {
        Some(dialog) => cancel(lumenna, &dialog),
        None => lumenna.live = None,
    });
    if let (Some(confirm), Some(cancel)) = (button(|c| c.default), button(|c| c.cancel)) {
        form = form.buttons(confirm, cancel);
    }
    if let Some(focus) = dialog.controls.get(dialog.focus as usize) {
        form = form.focus(focus.key.clone());
    }
    lumenna.live = Some(ui.live_form(form));
}

/// The form's fields: each control as the reader's form holds it, with what it was sent and the
/// core has not described yet. Buttons are its rows; an empty line to read is left out.
fn fields(dialog: &DialogShown, held: &HashMap<String, (String, String)>) -> Vec<Field> {
    dialog.controls.iter().filter_map(|control| {
        // Held until the core has it; a value the core changed underneath wins.
        let now = held.get(&control.key).filter(|(from, _)| *from == holds(control)).map(|(_, now)| now.as_str());
        field(control, now)
    }).collect()
}

/// A control as the reader's form holds it, holding `now` (as `control_event` is sent it) when
/// given: a line, a choice or a check; text to read.
fn field(control: &ControlShown, now: Option<&str>) -> Option<Field> {
    let key = control.key.as_str();
    Some(match control.kind {
        ControlType::Line => Field::line(key, &control.label, now.unwrap_or(&control.value)),
        // The form's own line keeps one line: lines (a task's notes) are a row that reads them, and
        // Enter on it writes them in the firmware's editor over the form (`pressed`).
        ControlType::Lines => Field::button(key, &lines_row(&control.label, now.unwrap_or(&control.value))),
        ControlType::Choice | ControlType::List => {
            let titles: Vec<String> = control.options.iter().map(|option| option.title.clone()).collect();
            let held = now.and_then(|id| control.options.iter().position(|option| option.id == id));
            let selected = held.or(control.selected.map(|at| at as usize)).unwrap_or(0);
            Field::Choice { key: key.to_owned(), label: control.label.clone(), options: titles, selected }
        }
        ControlType::Check => Field::check(key, &control.label, now.map_or(control.checked, |on| on == "true")),
        ControlType::Text if control.value.is_empty() => return None,
        ControlType::Text => Field::text(key, &control.value),
        // The default and cancel buttons are the confirm and cancel rows; any other is a row.
        ControlType::Button if control.default || control.cancel => return None,
        ControlType::Button => Field::button(key, &control.label),
    })
}

/// A lines control as its row reads: the label, then the text with its line breaks read as
/// slashes.
fn lines_row(label: &str, text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    if lines.is_empty() { label.to_owned() } else { format!("{label}: {}", lines.join(" / ")) }
}

/// Enter on a form's row: a button is pressed; lines (a task's notes) are edited in the firmware's
/// editor, which keeps their line breaks. Exit there finishes, and what it holds is sent as a line
/// confirmed on the form is; the form stays as the person left it.
fn pressed(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, id: &str, key: &str) {
    let Some(dialog) = shown(lumenna, id).cloned() else { return };
    let Some(control) = dialog.controls.iter().find(|c| c.key == key) else { return };
    match control.kind {
        ControlType::Button => press(lumenna, ui, &dialog, control),
        ControlType::Lines => {
            let text = lumenna.held.get(key).map_or_else(|| control.value.clone(), |(_, now)| now.clone());
            let (id, key) = (id.to_owned(), key.to_owned());
            ui.ask_line(control.label.clone(), text, true, move |lumenna: &mut Lumenna, _, text| {
                if let Some(value) = text { changed(lumenna, &id, FormChange::Line { key, value }); }
            });
        }
        _ => {}
    }
}

/// What the person did on the form, sent as they did it: a line confirmed, an option chosen, a
/// check flipped. It is held until the core describes it.
fn changed(lumenna: &mut Lumenna, id: &str, change: FormChange) {
    let Some(dialog) = shown(lumenna, id) else { return };
    let (key, now) = match change {
        FormChange::Line { key, value } => (key, value),
        FormChange::Choice { key, index } => {
            let option = dialog.controls.iter().find(|c| c.key == key).and_then(|c| c.options.get(index));
            let Some(option) = option else { return };
            let id = option.id.clone();
            (key, id)
        }
        FormChange::Check { key, checked } => (key, checked.to_string()),
        FormChange::Focus { .. } | FormChange::Pressed { .. } => return,
    };
    let Some(control) = dialog.controls.iter().find(|c| c.key == key) else { return };
    let from = lumenna.held.get(&key).map_or_else(|| holds(control), |(from, _)| from.clone());
    let events = control_event(&control.sends, &now, ControlMove::Set);
    lumenna.held.insert(key, (from, now));
    send_all(lumenna, events);
}

/// A line or a list answered: the button that sends what it holds pressed with it, else the
/// default. Refused, the dialog is asked again.
fn submit(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, dialog: &DialogShown, source: &ControlShown, value: &str) {
    let button = dialog
        .controls
        .iter()
        .find(|c| takes(dialog, &c.key).as_ref() == Some(&source.key))
        .or_else(|| dialog.controls.iter().find(|c| c.default));
    lumenna.answered(dialog);
    match button {
        Some(button) if takes(dialog, &button.key).is_some() => {
            if button.sends == ControlSends::QuickAdd {
                // The app's line is what was typed, for asking again on it.
                send_all(lumenna, control_event(&source.sends, value, ControlMove::Set));
            }
            send_all(lumenna, control_event(&button.sends, value, ControlMove::Pressed));
        }
        Some(button) => {
            send_all(lumenna, control_event(&source.sends, value, ControlMove::Set));
            press(lumenna, ui, dialog, button);
        }
        None => send_all(lumenna, control_event(&source.sends, value, ControlMove::Pressed)),
    }
}

/// A button pressed: the dialog answered.
fn press(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, dialog: &DialogShown, button: &ControlShown) {
    lumenna.answered(dialog);
    if let ControlSends::Shell(id) = &button.sends {
        crate::settings::shell_button(lumenna, ui, id);
        return;
    }
    send_all(lumenna, control_event(&button.sends, "", ControlMove::Pressed));
}

/// Exit: what closing the dialog unanswered sends.
fn cancel(lumenna: &mut Lumenna, dialog: &DialogShown) {
    lumenna.answered(dialog);
    send_all(lumenna, dialog.cancel.clone());
}

fn send_all(lumenna: &Lumenna, events: Vec<ShellEvent>) {
    for event in events {
        lumenna.send(event);
    }
}
