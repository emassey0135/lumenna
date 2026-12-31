//! What goes on paper, from a store's snapshot to a file.

use jiff::ZonedDateTime;
use jiff::civil::{Date, date, time};
use lumenna_core::model::{BlockAssignment, BlockKind, BlockRef, BlockSeries, BraillePage, Due, Priority, Project, Task, TaskCompletion};
use lumenna_core::order::OrderKey;
use lumenna_core::period::Period;
use lumenna_core::snapshot::Snapshot;
use lumenna_print::{brf, html, page};
use lumenna_records::proposals::TimeStyle;

const DAY: Date = date(2026, 12, 31);

fn now() -> ZonedDateTime {
    "2026-12-30T09:30:00[UTC]".parse().unwrap()
}

/// A day of two blocks, one with a task done and one not in it, and a task due.
fn store() -> Snapshot {
    let mut snapshot = Snapshot::default();
    let inbox = Project::inbox();
    let mut block = |title: &str, kind, hour, minutes| {
        let series = BlockSeries::one_off(title, kind, DAY, time(hour, 0, 0, 0), minutes).unwrap();
        snapshot.series.insert(series.id, series.clone());
        series
    };
    let write = block("Write", BlockKind::Work, 9, 90);
    let mut lunch = block("Lunch <b>with</b> Ann & Bo", BlockKind::Event, 12, 60);
    lunch.location = Some("Smith Hall".to_owned());
    lunch.notes = "Bring the \"plans\"\n\nand a pen".to_owned();
    snapshot.series.insert(lunch.id, lunch);
    let mut task = |title: &str| {
        let task = Task::new(inbox.id, title, OrderKey::middle());
        snapshot.tasks.insert(task.id, task.clone());
        task
    };
    let (report, email, mut bank) = (task("Draft the report"), task("Email Kim"), task("Call the bank 🏦"));
    bank.due = Some(Due { time: Some(time(15, 0, 0, 0)), ..Due::on(DAY) });
    bank.priority = Priority::P1;
    snapshot.tasks.insert(bank.id, bank);
    for (task, planned) in [(&report, Some(45)), (&email, None)] {
        let mut sitting = BlockAssignment::new(BlockRef::OneOff(write.id), task.id, OrderKey::middle());
        sitting.planned_mins = planned;
        snapshot.assignments.insert(sitting.id, sitting);
    }
    let done = TaskCompletion::new(email.id, None);
    snapshot.completions.insert(done.id, done);
    snapshot.projects.insert(inbox.id, inbox);
    snapshot
}

fn uncontracted() -> BraillePage {
    BraillePage { contracted: false, ..BraillePage::default() }
}

/// A BRF's lines, page by page, without its page numbers' lines.
fn pages(brf: &str) -> Vec<Vec<String>> {
    brf.split_terminator('\u{c}').map(|page| page.split_terminator("\r\n").map(str::to_owned).collect()).collect()
}

#[test]
fn a_day_on_paper_says_when_each_thing_is_and_what_is_in_it_and_none_of_it_is_markup() {
    let made = html(&page(&store(), None, DAY, &now(), TimeStyle::TwelveHour));
    let body = &made[made.find("<body>").unwrap()..];
    for said in [
        "<h1>Thursday 31 December 2026</h1>",
        "9:00 AM to 10:30 AM, Write</span>",
        "Draft the report</span>, 45 minutes",
        "Email Kim</span>, done",
        "Lunch &lt;b&gt;with&lt;/b&gt; Ann &amp; Bo</span>, at Smith Hall",
        "Bring the &quot;plans&quot;",
        "due at 3:00 PM, priority 1",
        "<span aria-hidden=\"true\">8 AM</span>",
    ] {
        assert!(body.contains(&said.replace("<span aria-hidden=\"true\">8 AM", "<span>8 AM")), "{said}: {body}");
    }
    assert!(!made.contains("<script") && !made.contains("<b>with"), "{made}");
    assert_eq!(made.matches("Write").count(), 2, "in the list, and in the drawing kept from a screen reader");
}

#[test]
fn no_words_of_a_calendars_get_out_of_the_text_they_are() {
    let mut snapshot = store();
    let hostile = "\"'><img src=x onerror=alert(1)>\u{1}</style><script>";
    let series = snapshot.series.values_mut().find(|series| series.title == "Write").unwrap();
    (series.title, series.location, series.notes, series.emoji) = (hostile.to_owned(), Some(hostile.to_owned()), hostile.to_owned(), Some(hostile.to_owned()));
    for period in [None, Some(Period::Week), Some(Period::Month), Some(Period::Year)] {
        let made = html(&page(&snapshot, period, DAY, &now(), TimeStyle::TwelveHour));
        assert!(!made.contains("<img") && !made.contains("<script") && !made.contains('\u{1}'), "{period:?}");
        assert_eq!(made.matches("</style>").count(), 1);
    }
}

#[test]
fn a_month_on_paper_is_a_table_of_its_days_under_their_weekdays_and_a_year_twelve() {
    let made = html(&page(&store(), Some(Period::Month), DAY, &now(), TimeStyle::TwelveHour));
    assert!(made.contains("<h1>December 2026</h1>") && made.contains("<th scope=\"col\">Monday</th>"));
    // The first of December 2026 is a Tuesday.
    assert!(made.contains("<tr><td class=\"out\"></td><td><span class=\"number\">1</span></td>"), "{made}");
    assert!(made.contains("Email Kim<span class=\"said\">, done</span></p>") && made.contains("Draft the report</p>"), "what is done is said: {made}");
    // What is in a block is on its day too.
    assert!(made.contains("9:00 AM Write") && made.contains("Draft the report") && made.contains("Email Kim"), "{made}");
    let year = html(&page(&store(), Some(Period::Year), DAY, &now(), TimeStyle::TwelveHour));
    assert_eq!((year.matches("<table>").count(), year.matches("class=\"number\"").count()), (12, 365));
}

#[test]
fn a_day_in_braille_is_a_line_to_each_thing_what_runs_over_further_in_than_what_is_under_it() {
    let made = brf(&page(&store(), None, DAY, &now(), TimeStyle::TwelveHour), uncontracted());
    let pages = pages(&made.brf);
    assert_eq!((made.pages, made.unknown, pages.len(), pages[0].len()), (1, 0, 1, 25));
    let expected = [
        "     ,THURSDAY #CA ,DECEMBER #BJBF",
        "",
        "#B BLOCKS1 #A HOUR #CJ MINUTES OF WORK1",
        "  #B TASKS ASSIGNED",
        "",
        "#I3#JJ ,,AM TO #AJ3#CJ ,,AM1 ,WRITE",
        "  ,DRAFT THE REPORT1 #DE MINUTES",
        "  ,EMAIL ,KIM1 DONE",
        "#AB3#JJ ,,PM TO #A3#JJ ,,PM1 ,LUNCH",
        "    @<B@>WITH@<_/B@> ,ANN @& ,BO1 AT",
        "    ,SMITH ,HALL",
        "  ,BRING THE 8PLANS0",
        "  AND A PEN",
        ",CALL THE BANK1 DUE AT #C3#JJ ,,PM1",
        "    PRIORITY #A",
    ];
    assert_eq!(pages[0][..expected.len()], expected);
    assert_eq!(pages[0][24], format!("{}#A", " ".repeat(38)), "the page's number ends its last line");
}

#[test]
fn a_month_in_braille_is_its_dates_marked_then_the_days_with_something_on_them_contracted_where_asked() {
    let made = brf(&page(&store(), Some(Period::Month), DAY, &now(), TimeStyle::TwelveHour), BraillePage::default());
    let page = &pages(&made.brf)[0];
    assert_eq!(page[7..13], [",MON ,TUE ,W$  ,?U  ,FRI ,SAT ,SUN", "     #A   #B   #C   #D   #E   #F", "#G   #H   #I   #AJ  #AA  #AB  #AC", "#AD  #AE  #AF  #AG  #AH  #AI  #BJ", "#BA  #BB  #BC  #BD  #BE  #BF  #BG", "#BH  #BI  #CJ  #CA="]);
    assert_eq!(page[14], "    ,?URS\"D #CA ,DECEMB]");
}

#[test]
fn no_line_is_longer_than_the_embossers_nor_page_nor_is_a_heading_the_last_thing_on_one() {
    let mut snapshot = store();
    for hour in 0..24 {
        for day in 0..7 {
            let on = DAY.checked_sub(jiff::Span::new().days(day)).unwrap();
            let series = BlockSeries::one_off("https://example.com/a/very/long/address/that/no/line/can/hold/whole and words", BlockKind::Event, on, time(hour, 0, 0, 0), 5).unwrap();
            snapshot.series.insert(series.id, series);
        }
    }
    // Days with one thing on them, longer than a page, begun wherever the last left off.
    for day in 10..28 {
        let on = DAY.checked_sub(jiff::Span::new().days(day)).unwrap();
        let mut long = BlockSeries::one_off("Long", BlockKind::Event, on, time(9, 0, 0, 0), 60).unwrap();
        long.notes = "One line of these\n".repeat(9 + day as usize);
        snapshot.series.insert(long.id, long);
    }
    for period in [None, Some(Period::Week), Some(Period::Month), Some(Period::Quarter)] {
        for size in [BraillePage::default(), BraillePage { cells: 20, lines: 10, contracted: false }, BraillePage { cells: 100, lines: 60, contracted: true }, BraillePage { cells: 0, lines: 0, contracted: true }] {
            let made = brf(&page(&snapshot, period, DAY, &now(), TimeStyle::TwelveHour), size);
            let (cells, lines) = (size.cells.max(20) as usize, size.lines.max(10) as usize);
            for page in pages(&made.brf) {
                assert_eq!(page.len(), lines);
                assert!(page.iter().all(|line| line.len() <= cells && line.is_ascii()), "{size:?} {page:?}");
                let last = page[..lines - 1].iter().rfind(|line| !line.is_empty()).unwrap();
                let is_heading = ["DAY", "DECEMB"].iter().any(|said| last.starts_with("    ,") && last.contains(said));
                assert!(!is_heading, "{size:?} {page:?}");
            }
        }
    }
}

#[test]
fn a_month_of_a_quarter_in_braille_has_its_name_over_its_dates_and_says_it_is_empty_where_it_has_none() {
    let made = |cells, lines| {
        let size = BraillePage { cells, lines, contracted: false };
        pages(&brf(&page(&store(), Some(Period::Quarter), DAY, &now(), TimeStyle::TwelveHour), size).brf)
    };
    for lines in [10, 25] {
        let made = made(40, lines);
        for month in [",OCTOBER #", ",NOVEMBER #"] {
            let page = made.iter().find(|page| page.iter().any(|line| line.trim_start().starts_with(month))).unwrap();
            assert!(page.iter().any(|line| line.starts_with(",MON")), "{lines}: {page:?}");
        }
    }
    let first = &made(40, 25)[0];
    let heading = first.iter().position(|line| line.trim_start().starts_with(",OCTOBER #")).unwrap();
    assert!(first[heading - 1].is_empty() && !first[heading - 2].is_empty(), "one blank line over it: {first:?}");
    let narrow = made(20, 25);
    let october = narrow.iter().find_map(|page| page.iter().position(|line| line.trim() == ",OCTOBER #BJBF").map(|at| page[at + 1].clone()));
    assert_eq!(october.as_deref(), Some(",NOTHING PLANNED"), "{narrow:?}");
}

#[test]
fn what_no_braille_here_shows_is_a_question_mark_and_is_counted() {
    let mut snapshot = store();
    snapshot.series.values_mut().find(|series| series.title == "Write").unwrap().title = "Café Встреча 🎉 now".to_owned();
    let made = brf(&page(&snapshot, None, DAY, &now(), TimeStyle::TwentyFourHour), uncontracted());
    assert_eq!(made.unknown, 7);
    assert!(made.brf.contains(",CAF^/E ;8 NOW"), "{}", made.brf);
}

#[test]
fn a_block_whose_days_nobody_can_work_out_is_named_on_the_paper_it_is_left_out_of() {
    let mut store = store();
    let mut broken = BlockSeries::one_off("Dentist", BlockKind::Event, DAY, time(16, 0, 0, 0), 30).unwrap();
    broken.rrule = Some("FREQ=NONSENSE".to_owned());
    broken.end_date = None;
    store.series.insert(broken.id, broken);
    store.settings.braille = uncontracted();
    for period in [None, Some(Period::Week), Some(Period::Month)] {
        let of = |braille| lumenna_print::file(&store, period, DAY, &now(), TimeStyle::TwelveHour, braille);
        assert_eq!(of(false).notices.len(), 1, "{period:?}");
        assert!(of(false).text.contains("Dentist is left out: "), "{period:?}");
        assert!(of(true).text.contains(",D5TI/ IS LEFT") || of(true).text.contains(",DENTIST IS LEFT"), "{period:?}: {}", of(true).text);
    }
}
