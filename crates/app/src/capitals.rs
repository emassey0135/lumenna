//! The fixed words of a view in the shell's capitals: Title Case on Apple, Windows, GTK and
//! Emacs, sentence case on Android, Wear OS, the web and BTSpeak, where every capital also costs
//! a braille cell. Names keep their capitals: the core marks what is a name, or words the
//! sentence-case title itself.

use lumenna_records::actions::{Action, Question};
use lumenna_records::sentence_case;
use lumenna_records::places::SidebarKind;
use serde::{Deserialize, Serialize};

use crate::ViewModel;

/// How a shell writes its buttons, headings and questions.
#[boltffi::data]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Capitals {
    /// "Mark Done", "Saved Filters": the core's own.
    #[default]
    Title,
    /// "Mark done", "Saved filters".
    Sentence,
}

/// `view` with its fixed words in sentence case.
pub(crate) fn in_sentence_case(view: &mut ViewModel) {
    // The time report, Weeks and Months and Looking Ahead are called by the core's words, not a name: "Time
    // report", its headings "By week".
    let worded = [lumenna_records::places::Place::Report, lumenna_records::places::Place::Weeks, lumenna_records::places::Place::Ahead];
    if view.place.as_ref().is_some_and(|place| worded.contains(place)) {
        view.title = sentence_case(std::mem::take(&mut view.title));
        if let Some(list) = &mut view.list {
            for item in list.items.iter_mut().filter(|item| ["report:", "ahead:"].iter().any(|its| item.row.id.starts_with(its))) {
                item.row.title = sentence_case(std::mem::take(&mut item.row.title));
            }
        }
    }
    for entry in &mut view.sidebar {
        if matches!(entry.kind, SidebarKind::Group(_)) || worded.iter().any(|place| entry.kind == SidebarKind::Place(place.clone())) {
            entry.title = sentence_case(std::mem::take(&mut entry.title));
            entry.text = sentence_case(std::mem::take(&mut entry.text));
        }
    }
    if let Some(asking) = &mut view.asking {
        asking.question = question(std::mem::replace(&mut asking.question, Question::Immediate), asking.action.as_ref());
        for choice in asking.choices.iter_mut().flat_map(|c| c.choices.iter_mut()) {
            // Fixed words among names: Another Day, No Section, New Field, Rename or Delete a
            // Template, Every Calendar.
            if [lumenna_records::custom::NEW_FIELD, crate::asking::ANOTHER_DAY, lumenna_records::choices::NO_SECTION, lumenna_records::templates::MANAGE, lumenna_records::calendars::EVERY]
                .contains(&choice.id.as_str())
            {
                choice.title = sentence_case(std::mem::take(&mut choice.title));
            }
        }
    }
    if let Some(devices) = &mut view.devices {
        let words = &mut devices.words;
        for word in [&mut words.title, &mut words.wait, &mut words.join, &mut words.match_title, &mut words.match_yes, &mut words.match_no, &mut words.copy_code].into_iter().chain(&mut words.find) {
            *word = sentence_case(std::mem::take(word));
        }
        words.heading = format!("{}. {}", words.title, words.intro_sentence);
        let words = devices.words.clone();
        if let Some(pairing) = &mut devices.pairing {
            pairing.compose(&words, &words.intro_sentence);
        }
        devices.pairing_status = devices.pairing.as_ref().map_or_else(|| words.intro_sentence.clone(), |pairing| pairing.status.clone());
    }
    if let Some(proposal) = &mut view.proposal {
        let words = &mut proposal.words;
        for word in [&mut words.title, &mut words.item, &mut words.apply, &mut words.cancel, &mut words.unfit, &mut words.others] {
            *word = sentence_case(std::mem::take(word));
        }
    }
    for due in &mut view.due {
        for button in &mut due.buttons {
            button.title = sentence_case(std::mem::take(&mut button.title));
        }
    }
    if let Some(settings) = &mut view.settings {
        for export in &mut settings.exports {
            export.label = sentence_case(std::mem::take(&mut export.label));
        }
        // The folder setting's button in the settings page's dialog (`dialog::settings_page`).
        settings.words.use_default_folder = sentence_case(std::mem::take(&mut settings.words.use_default_folder));
    }
    // A task form's choice of nothing (No Section, Not Rated) is the core's words, where every
    // other option is a name or a single word.
    if let Some(details) = &mut view.details {
        for option in details.form.iter_mut().flat_map(|field| field.options.iter_mut()).filter(|option| option.id.is_empty()) {
            option.title = sentence_case(std::mem::take(&mut option.title));
        }
    }
    // The block form comes worded in the shell's capitals already: its heading names the block,
    // whose capitals are its own.
}

/// A question's title as its action's sentence-case name where it is that name, and a text
/// question's the core's own; its buttons and answers in sentence case.
fn question(question: Question, action: Option<&Action>) -> Question {
    // A title naming something ("Move Write report to") keeps it; one that is the action's own
    // name takes the action's sentence, which knows which words are names.
    let asks = |title: String| match action {
        Some(action) if action.title == title && !action.sentence.is_empty() => action.sentence.clone(),
        _ => title,
    };
    match question {
        Question::Confirm { title, message, yes } => Question::Confirm { title: asks(title), message, yes: sentence_case(yes) },
        Question::Text { title, label, initial, hint, optional, yes, sentence } => Question::Text {
            title: if sentence.is_empty() { title.clone() } else { sentence.clone() },
            label,
            initial,
            hint,
            optional,
            yes: sentence_case(yes),
            sentence,
        },
        Question::Pick { title, length, yes } => Question::Pick { title: asks(title), length, yes: sentence_case(yes) },
        // A row's action's answers are fixed words; the app's own question (which occurrences)
        // comes in the shell's capitals already, naming a day whose capitals are its own.
        Question::Choose { title, message, answers } if action.is_some() => Question::Choose {
            title: asks(title),
            message,
            answers: answers.into_iter().map(|answer| lumenna_records::Choice { title: sentence_case(answer.title.clone()), ..answer }).collect(),
        },
        other => other,
    }
}
