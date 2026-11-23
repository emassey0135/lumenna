//! A dialog the core describes (`DialogShown`: a question, the task form, the block form, quick
//! add), asked with the reader's own modal dialogs, as BTSpeak asks with its device's: a yes or no
//! with `confirm`, a line with `ask_line`, a pick with `choose`, and anything with more than one
//! control as a `form`. What the person did goes through the core's `control_event`, and a form
//! sends only the fields that changed, then presses its default button. A refusal is the dialog's
//! own line, and the app keeps the dialog open: it is asked again with the refusal first.

use bread_ui::{Ctx, Field, FormValues};
use lumenna_app::dialog::{ControlMove, ControlSends, ControlShown, ControlType, DialogShown, control_event};
use lumenna_ffi::ShellEvent;

use crate::state::Lumenna;

/// Asks `dialog` with the reader's own dialogs; the answer is sent to the app.
pub fn ask(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, dialog: DialogShown) {
    let texts: Vec<&str> = dialog.controls.iter().filter(|c| c.kind == ControlType::Text && !c.value.is_empty()).map(|c| c.value.as_str()).collect();
    let taking: Vec<&ControlShown> = dialog.controls.iter().filter(|c| c.kind != ControlType::Text).collect();
    let buttons: Vec<&ControlShown> = taking.iter().copied().filter(|c| c.kind == ControlType::Button).collect();
    let inputs: Vec<&ControlShown> = taking.iter().copied().filter(|c| c.kind != ControlType::Button).collect();
    let prompt = join([dialog.title.as_str()].into_iter().chain(texts.iter().copied()));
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
            let label = if line.label.is_empty() { prompt } else { join([prompt.as_str(), line.label.as_str()]) };
            let (line, dialog) = ((*line).clone(), dialog.clone());
            ui.ask_line(label, line.value.clone(), line.kind == ControlType::Lines, move |lumenna: &mut Lumenna, ui, text| match text {
                Some(text) => submit(lumenna, ui, &dialog, &line, &text),
                None => cancel(lumenna, &dialog),
            });
        }
        // One list to pick from: the reader's choice, after the question is said.
        ([list], _) if list.kind == ControlType::List => {
            let titles = list.options.iter().map(choice_title).collect();
            let selected = list.selected.map_or(0, |at| at as usize);
            let (list, dialog) = ((*list).clone(), dialog.clone());
            ui.say(prompt);
            ui.choose(titles, selected, move |lumenna: &mut Lumenna, ui, chosen| match chosen.and_then(|at| list.options.get(at)) {
                Some(option) => submit(lumenna, ui, &dialog, &list, &option.id.clone()),
                None => cancel(lumenna, &dialog),
            });
        }
        // Anything else is a form: its lines, choices and checks, then its default button.
        _ => {
            let fields = dialog.controls.iter().filter_map(field).collect();
            let dialog = dialog.clone();
            ui.form(prompt, fields, move |lumenna: &mut Lumenna, ui, values| match values {
                Some(values) => save(lumenna, ui, &dialog, &values),
                None => cancel(lumenna, &dialog),
            });
        }
    }
}

/// The buttons that answer: every one but Cancel.
fn answers<'a>(buttons: &[&'a ControlShown]) -> Vec<&'a ControlShown> {
    buttons.iter().copied().filter(|button| !button.cancel).collect()
}

/// A control of a form, as the reader's form holds it: a line, a choice or a check; text to read.
fn field(control: &ControlShown) -> Option<Field> {
    let key = control.key.as_str();
    Some(match control.kind {
        ControlType::Line | ControlType::Lines => Field::line(key, &control.label, &control.value),
        ControlType::Choice | ControlType::List => {
            let titles: Vec<String> = control.options.iter().map(choice_title).collect();
            Field::Choice { key: key.to_owned(), label: control.label.clone(), options: titles, selected: control.selected.map_or(0, |at| at as usize) }
        }
        ControlType::Check => Field::check(key, &control.label, control.checked),
        ControlType::Text => Field::text(key, &control.value),
        ControlType::Button => return None,
    })
}

/// A choice as a row says it: its title, and what else tells it apart.
fn choice_title(choice: &lumenna_records::actions::Choice) -> String {
    match &choice.detail {
        Some(detail) if !detail.is_empty() => format!("{}, {detail}", choice.title),
        _ => choice.title.clone(),
    }
}

/// A form confirmed: each control the person changed, then its default button.
fn save(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, dialog: &DialogShown, values: &FormValues) {
    for control in &dialog.controls {
        let changed = match control.kind {
            ControlType::Line | ControlType::Lines => Some(values.text(&control.key).to_owned()).filter(|text| *text != control.value),
            ControlType::Choice | ControlType::List => {
                let at = values.choice(&control.key);
                (Some(at as u32) != control.selected).then(|| control.options.get(at).map(|option| option.id.clone())).flatten()
            }
            ControlType::Check => {
                let on = values.checked(&control.key);
                (on != control.checked).then(|| on.to_string())
            }
            ControlType::Text | ControlType::Button => None,
        };
        if let Some(value) = changed {
            send_all(lumenna, control_event(&control.sends, &value, ControlMove::Set));
        }
    }
    if let Some(default) = dialog.controls.iter().find(|control| control.default) {
        press(lumenna, ui, dialog, default);
    }
}

/// A line or a list answered: the button that sends what it holds pressed with it, else the
/// default.
fn submit(lumenna: &mut Lumenna, ui: &mut Ctx<Lumenna>, dialog: &DialogShown, source: &ControlShown, value: &str) {
    let button = dialog
        .controls
        .iter()
        .find(|c| c.kind == ControlType::Button && same_sends(&c.sends, &source.sends))
        .or_else(|| dialog.controls.iter().find(|c| c.default));
    match button {
        Some(button) if same_sends(&button.sends, &source.sends) => send_all(lumenna, control_event(&button.sends, value, ControlMove::Pressed)),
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

fn same_sends(a: &ControlSends, b: &ControlSends) -> bool {
    std::mem::discriminant(a) == std::mem::discriminant(b) && matches!(a, ControlSends::Answer | ControlSends::Pick | ControlSends::QuickAdd)
}

fn join<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(". ")
}
