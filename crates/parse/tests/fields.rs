//! Fields of the person's own, `client=Acme`: in quick add, in filters and completed.

use jiff::civil::date;
use jiff::ZonedDateTime;
use lumenna_core::filter::{Context, NameKind};
use lumenna_core::model::{Project, Task};
use lumenna_core::order::OrderKey;
use lumenna_core::snapshot::Snapshot;
use lumenna_parse::complete::{Syntax, complete};
use lumenna_parse::parse_filter;
use lumenna_parse::quickadd::{Known, Preview, parse_quick_add};
use lumenna_parse::words::{field_written, rest_read, rest_written};
use proptest::prelude::*;

fn now() -> ZonedDateTime {
    date(2026, 5, 6).at(9, 0, 0, 0).in_tz("America/Chicago").unwrap()
}

/// Three tasks: one of Acme's with an invoice, one of Beta Corp's, one with neither.
fn store() -> Snapshot {
    let mut snapshot = Snapshot::default();
    let inbox = Project::inbox();
    let mut add = |title: &str, fields: &[(&str, &str)]| {
        let mut task = Task::new(inbox.id, title, OrderKey::middle());
        for (name, text) in fields {
            task.custom.set(name, Some((*text).to_owned()));
        }
        snapshot.tasks.insert(task.id, task);
    };
    add("bill", &[("Client", "Acme"), ("Invoice number", "12 b")]);
    add("call", &[("Client", "Beta Corp")]);
    add("walk", &[]);
    snapshot.projects.insert(inbox.id, inbox);
    snapshot
}

fn preview(line: &str) -> Preview {
    let snapshot = store();
    parse_quick_add(line, &Known::from_snapshot(&snapshot)).resolve(&snapshot, &now())
}

fn fields(line: &str) -> Vec<(String, String)> {
    preview(line).fields.iter().map(|f| (f.name.clone(), f.text.clone())).collect()
}

fn found(query: &str) -> Vec<String> {
    let snapshot = store();
    let now = now();
    let expr = parse_filter(query, &Known::from_snapshot(&snapshot)).expect(query);
    let mut titles: Vec<String> = expr.select(&Context::new(&snapshot, &now)).iter().map(|t| t.title.clone()).collect();
    titles.sort();
    titles
}

fn pair(name: &str, text: &str) -> (String, String) {
    (name.to_owned(), text.to_owned())
}

#[test]
fn a_field_in_use_is_read_from_a_line_however_it_is_cased_and_of_several_words() {
    let read = preview("send the bill CLIENT=Acme tomorrow invoice number=\"13 c\" p1");
    assert_eq!(read.title, "send the bill");
    assert_eq!(read.fields.iter().map(|f| (f.name.as_str(), f.text.as_str())).collect::<Vec<_>>(), [("Client", "Acme"), ("Invoice number", "13 c")]);
    assert!(read.due.is_some() && read.diagnostics.is_empty(), "{:?}", read.diagnostics);
    assert_eq!(read.announcement(), "send the bill, due tomorrow, that is Thursday 7 May 2026, priority 1, Client Acme, Invoice number 13 c");
    assert_eq!(fields("x client=https://a.com/?q=1,2"), [pair("Client", "https://a.com/?q=1,2")], "to the next space");
}

#[test]
fn a_new_field_is_one_whose_name_is_quoted_and_is_said_to_be_new() {
    let read = preview("mow \"Lawn size\"=big");
    assert_eq!((read.title.as_str(), read.new_fields.as_slice()), ("mow", ["Lawn size".to_owned()].as_slice()));
    assert!(read.announcement().ends_with("new field Lawn size big"), "{}", read.announcement());
    let read = preview("mow \"Cliant\"=Acme");
    assert!(read.diagnostics[0].message.contains("did you mean 'Client'?"), "{:?}", read.diagnostics);
}

#[test]
fn an_equals_sign_that_names_no_field_stays_in_the_title() {
    for (line, said) in [
        ("prove E=mc2", Some("names no field in use")),
        ("call client= today", Some("says nothing after the =")),
        ("see https://x.com/?a=b", None),
        ("check a == b", None),
        ("check a==b", None),
        ("x = y", None),
        ("say \"hello\" = hi", None),
    ] {
        let read = preview(line);
        assert!(read.fields.is_empty() && read.title.contains('='), "{line}: {read:?}");
        assert_eq!(read.diagnostics.iter().any(|d| said.is_some_and(|said| d.message.contains(said))), said.is_some(), "{line}: {:?}", read.diagnostics);
        assert!(!read.has_errors());
    }
    let twice = preview("x client=a client=b");
    assert_eq!((twice.title.as_str(), twice.fields.get("client").unwrap().text.as_str()), ("x client=b", "a"));
}

#[test]
fn a_filter_selects_by_what_a_field_says_and_a_star_is_anything() {
    assert_eq!(found("client=acme"), ["bill"]);
    assert_eq!(found("client=\"beta corp\""), ["call"]);
    assert_eq!(found("client=beta"), Vec::<String>::new(), "what it says whole");
    assert_eq!(found("client=beta*"), ["call"]);
    assert_eq!(found("client=*"), ["bill", "call"]);
    assert_eq!(found("!client=*"), ["walk"]);
    assert_eq!(found("(invoice number=\"12*\" | client=*corp) & client=*"), ["bill", "call"]);
    assert_eq!(found("search:corp"), ["call"], "a search looks in them too");
}

#[test]
fn a_filter_on_a_field_not_in_use_reads_and_says_so() {
    let snapshot = store();
    let known = Known::from_snapshot(&snapshot);
    let expr = parse_filter("cliant=acme", &known).unwrap();
    let unresolved = expr.unresolved(&snapshot);
    assert_eq!((unresolved[0].kind, unresolved[0].suggestion.as_deref()), (NameKind::Field, Some("Client")));
    assert_eq!(parse_filter("client=* & client=acme", &known).unwrap().describe(), "tasks with client set, and with client acme");
    for (query, why) in [("client=", "needs what it says"), ("due=friday", "takes a colon: due:"), ("client=\"\"", "needs what it says")] {
        let error = parse_filter(query, &known).unwrap_err();
        assert!(error.message.contains(why), "{query}: {}", error.message);
    }
    // A search for what looks like one is still a search.
    assert!(parse_filter("search:a=b", &known).unwrap().describe().contains("a=b"));
}

#[test]
fn a_fields_name_is_completed_then_what_it_has_said() {
    let known = Known::from_snapshot(&store());
    let at = |text: &str, syntax| {
        let found = complete(text, text.len(), syntax, &known);
        (found.replace_span, found.candidates.iter().map(|c| c.text.clone()).collect::<Vec<_>>())
    };
    for syntax in [Syntax::QuickAdd, Syntax::Filter] {
        assert_eq!(at("cli", syntax), ((0, 3), vec!["Client=".to_owned()]));
        assert_eq!(at("inv", syntax).1, ["\"Invoice number\"="]);
        assert_eq!(at("client=", syntax), ((0, 7), vec!["Client=Acme".to_owned(), "Client=\"Beta Corp\"".to_owned()]));
        assert_eq!(at("client=\"beta c", syntax), ((0, 14), vec!["Client=\"Beta Corp\"".to_owned()]));
        assert_eq!(at("invoice number=1", syntax).1, ["\"Invoice number\"=\"12 b\""]);
    }
    let said = complete("client=a", 8, Syntax::QuickAdd, &known);
    assert_eq!((said.candidates[0].label.as_str(), said.announcement.as_str()), ("Client Acme", "1 completion, Client Acme"));

    // What it says may hold an equals sign: only the first ends its name.
    let mut snapshot = store();
    let task = snapshot.tasks.values_mut().next().unwrap();
    task.custom.set("Client", Some("https://a.com/?q=1".to_owned()));
    let known = Known::from_snapshot(&snapshot);
    for typed in ["client=https://a.com/?q=", "client=\"https://a.com/?q="] {
        let found = complete(typed, typed.len(), Syntax::QuickAdd, &known);
        assert_eq!(found.candidates.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["Client https://a.com/?q=1"], "{typed}");
    }
}

proptest! {
    /// A field written is the field read back, in a line and in a filter.
    #[test]
    fn a_field_written_is_read_back(name in "[A-Za-z0-9][A-Za-z0-9 .:/&,-]{0,12}", text in "[a-zA-Z0-9(&!,=\"][a-zA-Z0-9 (&!,=.:/)\"-]{0,14}") {
        let (name, text) = (name.split_whitespace().collect::<Vec<_>>().join(" "), text.trim().to_owned());
        let whole = text.clone();
        let written = field_written(&name, &text);
        // Quoted, as a name not in use yet has to be.
        let written = if written.starts_with('"') { written } else { written.replacen(&name, &format!("\"{name}\""), 1) };
        let quoted = format!("do it {written}");
        let snapshot = store();
        let known = Known::from_snapshot(&snapshot);
        let read = parse_quick_add(&quoted, &known).resolve(&snapshot, &now());
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        prop_assert_eq!(read.fields.get(&name).map(|f| f.text.split_whitespace().collect::<Vec<_>>().join(" ")), Some(text), "{}", quoted);
        prop_assert!(parse_filter(&written, &known).is_ok(), "{}", written);
        prop_assert_eq!(rest_read(&rest_written(&whole)), whole, "in a line that is all one field");
    }
}

#[test]
fn a_forms_line_that_gives_a_field_offers_the_names_in_use_then_what_that_one_has_said() {
    let known = Known::from_snapshot(&store());
    let offered = |text: &str| {
        let found = complete(text, text.len(), Syntax::Field, &known);
        found.candidates.iter().map(|c| format!("{}{}", &text[..found.replace_span.0], c.text)).collect::<Vec<_>>()
    };
    assert!(offered("").contains(&"Client=".to_owned()));
    assert_eq!(offered("cli"), ["Client="]);
    assert!(offered("CLIENT=a").iter().all(|line| line.starts_with("CLIENT=A")), "{:?}", offered("CLIENT=a"));
    assert!(!offered("CLIENT=a").is_empty());
    assert!(offered("nothing=").is_empty());
}
