//! Completion.
//!
//! One function, affordance-agnostic. Triggering and presentation differ wildly per platform
//! — a real combobox on desktop, a custom accessibility action opening a modal list on
//! mobile, Ctrl-L on BTSpeak, Tab in a shell — but every one of them calls this and gets the
//! same answer.
//!
//! **The trigger never needs to know what is expected.** It calls [`complete`] with the text
//! and the cursor, and the parser decides whether a project, a label, a date, or a keyword
//! belongs there. `#`, `@`, and anything added later are covered by the same binding, which
//! is what makes one key enough on a device with no room for more.
//!
//! # `kind` is not decoration
//!
//! *"project Work"* tells you what you are inserting where a bare *"Work"* does not. On a
//! screen reader you cannot tell two kinds of candidate apart by styling — only by what is
//! said — so [`Candidate::label`] carries the noun and every affordance announces it.

use lumenna_core::energy::Energy;
use lumenna_core::model::Priority;
use lumenna_core::state::State;

use crate::filter::{Expected, parse_filter};
use crate::quickadd::Known;
use crate::words::{field_at, field_written, rest_written, word_at, words};

/// Which language the field is in.
///
/// The trigger does not know this; the field does, because it was built as one or the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syntax {
    /// A quick-add line.
    QuickAdd,
    /// A filter query.
    Filter,
    /// The line of a form that gives a field of the person's own: its name, an `=`, and the rest of
    /// the line what it says, quoted nowhere.
    Field,
}

/// What sort of thing a candidate is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CandidateKind {
    /// A project name.
    Project,
    /// A label name.
    Label,
    /// A section name.
    Section,
    /// A priority.
    Priority,
    /// A computed state or other bare keyword.
    Keyword,
    /// A date phrase.
    Date,
    /// A boolean operator.
    Operator,
    /// A field of the person's own, or what one says.
    Field,
}

impl CandidateKind {
    /// The noun to announce before the candidate.
    #[must_use]
    pub const fn noun(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Label => "label",
            Self::Section => "section",
            Self::Priority => "priority",
            Self::Keyword => "keyword",
            Self::Date => "date",
            Self::Operator => "operator",
            Self::Field => "field",
        }
    }
}

/// One thing that could be inserted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The text to put in, sigil included where one applies.
    pub text: String,
    /// What sort of thing it is.
    pub kind: CandidateKind,
    /// What to announce: *"project Work"*.
    pub label: String,
}

impl Candidate {
    fn new(kind: CandidateKind, text: impl Into<String>, name: &str) -> Self {
        Self { text: text.into(), kind, label: format!("{} {name}", kind.noun()) }
    }
}

/// Candidates for a position, and the span they replace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completions {
    /// Byte offsets of the text to replace.
    pub replace_span: (usize, usize),
    /// What could go there.
    pub candidates: Vec<Candidate>,
    /// The count, phrased for speech, announced before the list.
    pub announcement: String,
}

/// What could be inserted at `cursor`.
#[must_use]
pub fn complete(text: &str, cursor: usize, syntax: Syntax, known: &Known) -> Completions {
    let cursor = cursor.min(text.len());
    if syntax == Syntax::Field {
        return field_line(text, cursor, known);
    }
    let tokens = words(text);
    let current = word_at(&tokens, cursor);
    // The notes are read for nothing, so nothing is offered in them.
    if syntax == Syntax::QuickAdd && tokens.iter().skip(1).any(|word| crate::quickadd::begins_notes(word) && word.end < cursor) {
        return Completions { replace_span: (cursor, cursor), announcement: announce(&[]), candidates: Vec::new() };
    }
    if let Some(completions) = field_texts(text, cursor, &tokens, syntax, known) {
        return completions;
    }

    let (span, prefix) = match current {
        Some((_, word)) => {
            let typed = text.get(word.start..cursor).unwrap_or_default();
            ((word.start, word.end), typed.to_lowercase())
        }
        None => ((cursor, cursor), String::new()),
    };

    let candidates = match prefix.strip_prefix("##") {
        Some(rest) => projects(known, rest, "##"),
        None => match prefix.strip_prefix('#') {
            Some(rest) => projects(known, rest, "#"),
            None => match prefix.strip_prefix('@') {
                Some(rest) => labels(known, rest),
                None => match prefix.strip_prefix('/') {
                    Some(rest) => sections(known, rest),
                    None => bare(text, cursor, &prefix, syntax, known, current.map(|(i, _)| i)),
                },
            },
        },
    };

    Completions { replace_span: span, announcement: announce(&candidates), candidates }
}

/// In a form's line that gives a field: the names in use, then past the `=` what that one has said.
fn field_line(text: &str, cursor: usize, known: &Known) -> Completions {
    let folded = lumenna_core::custom::folded;
    let (span, candidates) = match text.find('=').filter(|at| *at < cursor) {
        Some(at) => {
            let typed = text[at + 1..cursor].trim_start().to_lowercase();
            let named = known.fields.iter().find(|(name, _)| folded(name) == folded(&text[..at]));
            let said = named.into_iter().flat_map(|(name, texts)| texts.iter().map(move |said| (name, said)));
            let fits = said.filter(|(_, said)| said.to_lowercase().starts_with(&typed));
            let candidates = fits.map(|(name, said)| Candidate { text: rest_written(said), kind: CandidateKind::Field, label: format!("{name} {said}") }).collect();
            ((at + 1, text.len()), candidates)
        }
        None => {
            let typed = text[..cursor].trim_start().to_lowercase();
            let fits = known.fields.iter().filter(|(name, _)| name.to_lowercase().starts_with(&typed));
            let candidates: Vec<Candidate> = fits.map(|(name, _)| Candidate::new(CandidateKind::Field, format!("{name}="), name)).collect();
            ((0, text.find('=').map_or(text.len(), |at| at + 1)), candidates)
        }
    };
    Completions { replace_span: span, announcement: announce(&candidates), candidates }
}

/// Past the `=` of a field the cursor is in, what that field has said, on anything, replacing it
/// whole.
fn field_texts(text: &str, cursor: usize, tokens: &[crate::words::Word], syntax: Syntax, known: &Known) -> Option<Completions> {
    let (start, field) = tokens
        .iter()
        .take_while(|word| word.start < cursor)
        .filter_map(|word| Some((word.start, field_at(text, word.start, &known.fields, syntax == Syntax::Filter)?)))
        .find(|(_, field)| field.known && cursor <= field.end)?;
    let typed = text.get(start..cursor)?.split_once('=')?.1.trim_start_matches('"').to_lowercase();
    let (name, texts) = known.fields.iter().find(|(name, _)| lumenna_core::custom::folded(name) == lumenna_core::custom::folded(&field.name))?;
    let candidates: Vec<Candidate> = texts
        .iter()
        .filter(|said| said.to_lowercase().starts_with(&typed))
        .map(|said| Candidate { text: field_written(name, said), kind: CandidateKind::Field, label: format!("{name} {said}") })
        .collect();
    Some(Completions { replace_span: (start, field.end), announcement: announce(&candidates), candidates })
}

fn projects(known: &Known, prefix: &str, sigil: &str) -> Vec<Candidate> {
    known
        .projects
        .iter()
        .filter(|name| name.to_lowercase().starts_with(prefix))
        .map(|name| Candidate::new(CandidateKind::Project, quoted(sigil, name), name))
        .collect()
}

fn sections(known: &Known, prefix: &str) -> Vec<Candidate> {
    let mut names: Vec<&String> = known.sections.iter().filter(|name| name.to_lowercase().starts_with(prefix)).collect();
    // Two projects may each have an Errands: one candidate for the name.
    names.sort();
    names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    names.into_iter().map(|name| Candidate::new(CandidateKind::Section, quoted("/", name), name)).collect()
}

fn labels(known: &Known, prefix: &str) -> Vec<Candidate> {
    known
        .labels
        .iter()
        .filter(|name| name.to_lowercase().starts_with(prefix))
        .map(|name| Candidate::new(CandidateKind::Label, quoted("@", name), name))
        .collect()
}

/// A name as the grammar takes it after a sigil: `#Work`, or `#"Home Office"` when it has a
/// space in it, or punctuation that ends a word (`@"R&D"`) — the escape hatch the grammar offers. Completion inserts names this
/// way, since an unquoted one would re-open the ambiguity completion just resolved, and every
/// client building a query or a quick-add prefix from a name does the same.
#[must_use]
pub fn quoted(sigil: &str, name: &str) -> String {
    if name.contains(|c: char| c.is_whitespace() || crate::words::SEPARATORS.contains(&c)) {
        format!("{sigil}\"{name}\"")
    } else {
        format!("{sigil}{name}")
    }
}

/// Candidates where no sigil has been typed yet.
///
/// For a filter this is where the parser earns its keep: parse everything before the cursor,
/// and whatever it says it [`Expected`] is what belongs here. For quick add there is no
/// grammar to consult — any word may be a title word — so the offer is the vocabulary that
/// would otherwise be undiscoverable.
fn bare(
    text: &str,
    cursor: usize,
    prefix: &str,
    syntax: Syntax,
    known: &Known,
    word_index: Option<usize>,
) -> Vec<Candidate> {
    let mut out = Vec::new();
    let expected = match syntax {
        Syntax::QuickAdd => vec![Expected::Priority, Expected::Date, Expected::Project],
        Syntax::Filter => expected_at(text, cursor, known, word_index),
        Syntax::Field => Vec::new(),
    };

    for kind in &expected {
        match kind {
            Expected::Priority => {
                for p in [Priority::P1, Priority::P2, Priority::P3, Priority::P4] {
                    let text = format!("p{}", p.as_u8());
                    out.push(Candidate::new(CandidateKind::Priority, text.clone(), &text));
                }
            }
            Expected::Keyword => {
                for state in State::ALL {
                    out.push(Candidate::new(
                        CandidateKind::Keyword,
                        state.keyword(),
                        state.keyword(),
                    ));
                }
                for word in ["today", "due before:", "due after:", "starts:", "starts before:", "deadline:", "deadline before:", "assigned:", "energy: low", "energy: medium", "energy: high", "no energy", "search:"] {
                    out.push(Candidate::new(CandidateKind::Keyword, word, word));
                }
            }
            Expected::Date => {
                for word in DATE_WORDS {
                    out.push(Candidate::new(CandidateKind::Date, *word, word));
                }
            }
            Expected::Energy => {
                for energy in Energy::ALL {
                    out.push(Candidate::new(CandidateKind::Keyword, energy.as_str(), energy.as_str()));
                }
            }
            Expected::Operator => {
                for word in ["&", "|", "!"] {
                    out.push(Candidate::new(CandidateKind::Operator, word, word));
                }
                // After a whole filter, a list's query may end in its order.
                for order in ["sort: urgency", "sort: added"] {
                    out.push(Candidate::new(CandidateKind::Keyword, order, order));
                }
            }
            Expected::Project => {
                out.push(Candidate::new(CandidateKind::Project, "#", "#"));
                out.push(Candidate::new(CandidateKind::Label, "@", "@"));
                if !known.sections.is_empty() {
                    out.push(Candidate::new(CandidateKind::Section, "/", "/"));
                }
                for (name, _) in &known.fields {
                    let begun = field_written(name, "x");
                    out.push(Candidate::new(CandidateKind::Field, begun.trim_end_matches('x'), name));
                }
            }
            Expected::Label | Expected::Section | Expected::Text | Expected::CloseParen => {}
        }
    }

    out.retain(|c| c.text.trim_start_matches('"').to_lowercase().starts_with(prefix.trim_start_matches('"')));
    out.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.text.cmp(&b.text)));
    // Once each, under its first kind: "today" is a keyword and a date both, and sorted by
    // kind the two are not side by side for `dedup` to find.
    let mut seen = std::collections::HashSet::new();
    out.retain(|c| seen.insert(c.text.clone()));
    out
}

/// The date words worth offering. Not the whole grammar — the phrases someone would not
/// guess were available.
const DATE_WORDS: &[&str] = &[
    "today",
    "tomorrow",
    "next monday",
    "next week",
    "end of the week",
    "in 3 days",
    "every day",
    "every weekday",
    "every monday",
];

/// Runs the parser over everything before the cursor and reports what it wanted next.
fn expected_at(
    text: &str,
    cursor: usize,
    known: &Known,
    word_index: Option<usize>,
) -> Vec<Expected> {
    // Cut at the start of the word being typed, so a half-finished token does not become
    // the error the parser reports.
    let tokens = words(text);
    let cut = match word_index.and_then(|i| tokens.get(i)) {
        Some(word) => word.start,
        None => cursor,
    };
    let before = text.get(..cut).unwrap_or_default();

    match parse_filter(before, known) {
        // A complete expression: what follows is an operator, or the query simply ends.
        Ok(_) if !before.trim().is_empty() => vec![Expected::Operator],
        Ok(_) => vec![Expected::Project, Expected::Priority, Expected::Keyword, Expected::Date],
        Err(error) => error.expected,
    }
}

fn announce(candidates: &[Candidate]) -> String {
    match candidates.len() {
        0 => "no completions".to_owned(),
        1 => format!("1 completion, {}", candidates[0].label),
        n => format!("{n} completions"),
    }
}
