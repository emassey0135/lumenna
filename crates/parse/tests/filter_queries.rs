//! The filter query language, read from text.

use jiff::civil::Weekday;
use lumenna_core::energy::Energy;
use lumenna_core::filter::{DueFilter, Expr, Predicate};
use lumenna_core::model::{Label, Priority, Project};
use lumenna_core::order::OrderKey;
use lumenna_core::snapshot::Snapshot;
use lumenna_core::state::State;
use lumenna_core::time::{DateSpec, Which};
use lumenna_parse::filter::Expected;
use lumenna_parse::quickadd::Known;
use lumenna_parse::{parse_filter, parse_query};

fn store() -> Snapshot {
    let mut snapshot = Snapshot::default();
    for name in ["Work", "My Big Project"] {
        let project = Project::new(name, OrderKey::middle());
        snapshot.projects.insert(project.id, project);
    }
    for name in ["laptop", "waiting"] {
        let label = Label::new(name, OrderKey::middle());
        snapshot.labels.insert(label.id, label);
    }
    snapshot
}

fn parse(input: &str) -> Expr {
    let snapshot = store();
    parse_filter(input, &Known::from_snapshot(&snapshot)).expect(input)
}

fn fails(input: &str) -> lumenna_parse::ParseError {
    let snapshot = store();
    parse_filter(input, &Known::from_snapshot(&snapshot)).unwrap_err()
}

fn project(name: &str, descendants: bool) -> Expr {
    Expr::Predicate(Predicate::Project {
        name: name.to_owned(),
        include_descendants: descendants,
    })
}

#[test]
fn an_empty_query_is_everything() {
    assert_eq!(parse(""), Expr::All);
    assert_eq!(parse("   "), Expr::All);
}

#[test]
fn the_canonical_query_parses_with_the_right_shape() {
    // #work & (p1 | overdue) & !@waiting
    assert_eq!(
        parse("#work & (p1 | overdue) & !@waiting"),
        Expr::And(vec![
            project("work", false),
            Expr::Or(vec![
                Expr::Predicate(Predicate::Priority(Priority::P1)),
                Expr::Predicate(Predicate::State(State::Overdue)),
            ]),
            Expr::Not(Box::new(Expr::Predicate(Predicate::Label("waiting".to_owned())))),
        ])
    );
}

#[test]
fn or_binds_looser_than_and() {
    // a & b | c parses as (a & b) | c, which is what every language this borrows from does.
    let parsed = parse("p1 & overdue | p2");
    assert!(matches!(parsed, Expr::Or(ref parts) if parts.len() == 2), "{parsed:?}");
    let Expr::Or(parts) = parsed else { unreachable!() };
    assert!(matches!(parts[0], Expr::And(_)));
    assert!(matches!(parts[1], Expr::Predicate(Predicate::Priority(Priority::P2))));
}

#[test]
fn parentheses_override_precedence() {
    let parsed = parse("p1 & (overdue | p2)");
    let Expr::And(parts) = parsed else { panic!("expected a conjunction") };
    assert!(matches!(parts[1], Expr::Or(_)));
}

#[test]
fn word_forms_of_the_operators_work_too() {
    assert_eq!(parse("p1 and overdue"), parse("p1 & overdue"));
    assert_eq!(parse("p1 or overdue"), parse("p1 | overdue"));
    assert_eq!(parse("not overdue"), parse("!overdue"));
}

#[test]
fn a_double_hash_asks_for_the_whole_subtree() {
    assert_eq!(parse("#work"), project("work", false));
    assert_eq!(parse("##work"), project("work", true));
}

#[test]
fn multi_word_names_match_greedily_or_by_quoting() {
    assert_eq!(parse("#My Big Project"), project("My Big Project", false));
    assert_eq!(parse(r#"#"My Big Project""#), project("My Big Project", false));
    // The greedy match stops at the longest known name, leaving the operator alone.
    let parsed = parse("#My Big Project & p1");
    let Expr::And(parts) = parsed else { panic!("expected a conjunction") };
    assert_eq!(parts[0], project("My Big Project", false));
}

#[test]
fn every_computed_state_is_a_bare_word() {
    for state in State::ALL {
        let parsed = parse(state.keyword());
        assert_eq!(parsed, Expr::Predicate(Predicate::State(*state)), "{}", state.keyword());
    }
}

#[test]
fn the_two_word_states_parse_as_one_predicate() {
    assert_eq!(parse("no date"), Expr::Predicate(Predicate::State(State::NoDate)));
    assert_eq!(parse("no estimate"), Expr::Predicate(Predicate::State(State::NoEstimate)));
    assert_eq!(
        parse("no label & no project"),
        Expr::And(vec![
            Expr::Predicate(Predicate::State(State::NoLabel)),
            Expr::Predicate(Predicate::State(State::NoProject)),
        ])
    );
}

#[test]
fn date_predicates_parse_in_the_forms_the_plan_names() {
    assert_eq!(parse("today"), Expr::Predicate(Predicate::Due(DueFilter::Today)));
    assert_eq!(
        parse("7 days"),
        Expr::Predicate(Predicate::Due(DueFilter::Within { days: 7 }))
    );
    assert_eq!(
        parse("due before: friday"),
        Expr::Predicate(Predicate::Due(DueFilter::Before(DateSpec::Weekday {
            day: Weekday::Friday,
            which: Which::This,
        })))
    );
    assert_eq!(
        parse("due after: next friday"),
        Expr::Predicate(Predicate::Due(DueFilter::After(DateSpec::Weekday {
            day: Weekday::Friday,
            which: Which::Next,
        })))
    );
    assert_eq!(parse("due: today"), Expr::Predicate(Predicate::Due(DueFilter::Today)));
    assert_eq!(
        parse("due tomorrow"),
        Expr::Predicate(Predicate::Due(DueFilter::On(DateSpec::Tomorrow)))
    );
}

#[test]
fn the_planner_predicates_parse() {
    // "Work tasks not already assigned today" is the canonical block filter.
    assert_eq!(
        parse("assigned: today"),
        Expr::Predicate(Predicate::Assigned(DateSpec::Today))
    );
    let parsed = parse("#work & !assigned: today");
    let Expr::And(parts) = parsed else { panic!("expected a conjunction") };
    assert_eq!(parts.len(), 2);
    assert!(matches!(parts[1], Expr::Not(_)));
}

#[test]
fn search_takes_one_word_or_a_quoted_phrase() {
    assert_eq!(
        parse("search: invoice"),
        Expr::Predicate(Predicate::Search("invoice".to_owned()))
    );
    assert_eq!(
        parse(r#"search: "unpaid invoice""#),
        Expr::Predicate(Predicate::Search("unpaid invoice".to_owned()))
    );
}

#[test]
fn a_saved_query_round_trips_through_its_own_readback() {
    // Not a formal guarantee, but the readback is only trustworthy if it describes the
    // thing that was actually parsed.
    let query = "#work & (p1 | overdue) & !@waiting";
    assert_eq!(
        parse(query).describe(),
        "tasks in work, and either priority 1 or overdue, and not labelled waiting"
    );
}

// ---------------------------------------------------------------------------------------
// Errors, which have to be speakable
// ---------------------------------------------------------------------------------------

#[test]
fn an_unknown_word_says_where_it_is_and_what_was_meant() {
    let error = fails("#work & blokced");
    assert!(error.message.contains("'blokced'"), "{}", error.message);
    assert!(error.message.contains("position 9"), "counted from one: {}", error.message);
    assert!(error.message.contains("did you mean 'blocked'?"), "{}", error.message);
    assert_eq!(error.start, 8);
}

#[test]
fn a_position_counts_characters_not_bytes() {
    let error = fails("#école & blokced");
    assert!(error.message.contains("position 10"), "{}", error.message);
    assert_eq!(error.start, 10, "the span stays bytes, for slicing");
}

#[test]
fn an_unclosed_parenthesis_is_reported_at_the_end() {
    let error = fails("#work & (p1 | overdue");
    assert!(error.message.contains("ends too early"), "{}", error.message);
    assert!(error.expected.contains(&Expected::CloseParen));
}

#[test]
fn a_dangling_operator_says_what_belongs_next() {
    let error = fails("#work &");
    assert!(error.expected.contains(&Expected::Keyword), "{:?}", error.expected);
    assert!(error.message.contains("ends too early"), "{}", error.message);
}

#[test]
fn a_missing_date_after_due_is_reported_as_such() {
    let error = fails("due before: blah");
    assert!(error.message.contains("expected a date"), "{}", error.message);
    assert_eq!(error.expected, vec![Expected::Date]);
}

#[test]
fn trailing_junk_does_not_pass_silently() {
    let error = fails("p1 p2");
    assert!(error.message.contains("unexpected 'p2'"), "{}", error.message);
    assert!(error.expected.contains(&Expected::Operator));
}

#[test]
fn a_list_query_may_end_in_its_order_and_nowhere_else() {
    let snapshot = lumenna_core::snapshot::Snapshot::default();
    let known = Known::from_snapshot(&snapshot);
    use lumenna_core::filter::Sort;
    assert_eq!(parse_query("p1 sort: urgency", &known).unwrap().1, Some(Sort::Urgency));
    assert_eq!(parse_query("p1 sort:urgency", &known).unwrap().1, Some(Sort::Urgency));
    assert_eq!(parse_query("p1 sort: added", &known).unwrap().1, Some(Sort::Added));
    assert_eq!(parse_query("sort: urgency", &known).unwrap(), (lumenna_core::filter::Expr::All, Some(Sort::Urgency)));
    assert_eq!(parse_query("p1", &known).unwrap().1, None, "the list takes the setting");
    assert!(parse_query("p1 sort: urgency & p2", &known).unwrap_err().message.contains("at the end"));
    assert!(parse_query("p1 sort: due", &known).unwrap_err().message.contains("not an order"));
    assert!(parse_query("p1 sort:", &known).unwrap_err().message.contains("needs an order"));
    // A block's filter selects and does not order, so it says so rather than search for "sort:".
    assert!(parse_filter("p1 sort: urgency", &known).unwrap_err().message.contains("orders a list"));
}

#[test]
fn a_quoted_search_or_name_keeps_its_punctuation_as_it_was_typed() {
    let search = |text: &str| Expr::Predicate(Predicate::Search(text.to_owned()));
    assert_eq!(parse(r#"search:"R&D""#), search("R&D"));
    assert_eq!(parse(r#"search: "eggs, milk  (2)""#), search("eggs, milk  (2)"));
    assert_eq!(parse(r#"(search:"a|b") & @"R&D""#), Expr::And(vec![search("a|b"), Expr::Predicate(Predicate::Label("R&D".to_owned()))]));
}

#[test]
fn a_quoted_search_glued_to_its_key_runs_to_its_closing_quote() {
    assert_eq!(parse(r#"search:"buy milk""#), Expr::Predicate(Predicate::Search("buy milk".to_owned())));
    assert_eq!(parse(r#"search:"buy milk" & p1"#), Expr::And(vec![Expr::Predicate(Predicate::Search("buy milk".to_owned())), Expr::Predicate(Predicate::Priority(Priority::P1))]));
}

#[test]
fn a_key_is_its_whole_word() {
    let error = fails("searching");
    assert!(error.message.contains("'searching'"), "{}", error.message);
}

#[test]
fn an_offset_no_calendar_reaches_is_refused_naming_it() {
    for (input, named) in [("due before: in 99999999 days", "in 99999999 days"), ("99999999999 days", "99999999999 days"), ("in 99999999 years", "in 99999999 years")] {
        let error = fails(input);
        assert!(error.message.contains(named), "{input}: {}", error.message);
    }
}

#[test]
fn a_sigil_naming_nothing_is_refused() {
    assert!(fails("#").message.contains("names nothing"));
    assert!(fails(r#"@"" & p1"#).message.contains("names nothing"));
}

#[test]
fn a_start_and_a_deadline_are_filtered_on_as_a_due_date_is() {
    assert_eq!(parse("starts: monday").describe(), "tasks starting Monday");
    assert_eq!(parse("deadline before: friday").describe(), "tasks with a deadline before Friday");
    assert_eq!(parse("someday | later").describe(), "tasks either someday or later");
}

#[test]
fn a_slash_names_a_section_in_a_filter() {
    let known = lumenna_parse::quickadd::Known { sections: vec!["Errands".to_owned()], ..Default::default() };
    let expr = lumenna_parse::filter::parse_filter("#work & /errands", &known).unwrap();
    assert_eq!(expr.describe(), "tasks in work, and in section errands");
}

#[test]
fn a_date_glued_to_its_key_goes_on_into_the_words_after_it() {
    assert_eq!(parse("due:next friday"), parse("due next friday"));
    assert_eq!(parse("due:in 3 days & p1"), parse("due in 3 days & p1"));
    assert_eq!(parse("deadline:sep 1"), parse("deadline sep 1"));
    assert_eq!(parse("due:friday & p1"), parse("due friday & p1"));
    assert!(fails("due:in 99999999999 days").message.contains("further off than any date"));
    // What could not be read is named, never the word after it.
    assert!(fails("due:purple friday").message.contains("found 'purple'"));
}

#[test]
fn a_tasks_energy_is_filtered_on_by_its_level_or_by_having_none() {
    let energy = |level| Expr::Predicate(Predicate::Energy(level));
    for input in ["energy: high", "energy:high", "Energy: HIGH", "energy high"] {
        assert_eq!(parse(input), energy(Some(Energy::High)), "{input}");
    }
    assert_eq!(parse("energy: low"), energy(Some(Energy::Low)));
    assert_eq!(parse("energy: medium"), energy(Some(Energy::Medium)));
    for input in ["no energy", "energy: none"] {
        assert_eq!(parse(input), energy(None), "{input}");
    }
    assert_eq!(parse("#work & !energy: high").describe(), "tasks in work, and not taking high energy");
    assert_eq!(parse("energy: low | no energy").describe(), "tasks either taking low energy or with no energy rated");
}

#[test]
fn an_energy_that_is_no_level_is_refused_naming_the_three() {
    let error = fails("#work & energy: huge");
    assert_eq!(error.message, "expected an energy (low, medium or high) after 'energy' at position 17, found 'huge'");
    assert_eq!((error.start, error.expected), (16, vec![Expected::Energy]));
    let error = fails("energy:huge");
    assert_eq!(error.message, "expected an energy (low, medium or high) after 'energy' at position 1, found 'huge'");
    assert_eq!(fails("energy:").message, "the query ends too early; expected an energy: low, medium or high");
    assert!(fails("enrgy: low").message.contains("did you mean 'energy:'?"), "{}", fails("enrgy: low").message);
}
