//! What goes on paper, from a store's snapshot to a file.

use jiff::ZonedDateTime;
use jiff::civil::{Date, date, time};
use lumenna_core::model::{BlockAssignment, BlockKind, BlockRef, BlockSeries, BraillePage, Due, Priority, Project, Task, TaskCompletion};
use lumenna_core::order::OrderKey;
use lumenna_core::period::Period;
use lumenna_core::snapshot::Snapshot;
use lumenna_print::{brf, html, page, timeline};
use lumenna_records::paper::Kind;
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
        let of = |kind| lumenna_print::file(&store, period, DAY, &now(), TimeStyle::TwelveHour, kind);
        assert_eq!(of(Kind::Page).notices.len(), 1, "{period:?}");
        assert!(of(Kind::Page).text.contains("Dentist is left out: "), "{period:?}");
        for kind in [Kind::Braille, Kind::Timeline].into_iter().filter(|kind| kind.is_of(period)) {
            assert!(of(kind).text.contains(",DENTIST IS LEFT"), "{period:?}: {}", of(kind).text);
        }
    }
}

/// A day of blocks with no tasks: each its title, when it starts and how many minutes it lasts.
fn day_of(blocks: &[(&str, (i8, i8), u32)]) -> Snapshot {
    let mut snapshot = Snapshot::default();
    for (title, (hour, minute), minutes) in blocks {
        let series = BlockSeries::one_off(*title, BlockKind::Work, DAY, time(*hour, *minute, 0, 0), *minutes).unwrap();
        snapshot.series.insert(series.id, series);
    }
    snapshot
}

/// The lines of `snapshot`'s day to scale, all pages together, from the one that says when it is from and to.
fn to_scale(snapshot: &Snapshot, style: TimeStyle, size: BraillePage) -> Vec<String> {
    let made = timeline(&page(snapshot, None, DAY, &now(), style), size);
    let lines: Vec<String> = pages(&made.brf).into_iter().flat_map(|page| page[..page.len() - 1].to_vec()).collect();
    let from = lines.iter().position(|line| line.starts_with('#') && line.contains(" TO ")).unwrap_or(0);
    let last = lines.iter().rposition(|line| !line.is_empty()).unwrap();
    lines[from..=last].to_vec()
}

#[test]
fn a_day_to_scale_is_a_line_to_each_half_hour_its_bars_under_each_other_whatever_the_hour() {
    let day = day_of(&[("Write the report", (9, 0), 90), ("Stand-up", (10, 0), 15), ("Lunch", (12, 0), 60), ("Read", (13, 0), 30)]);
    let expected = [
        "#I3#JJ ,,AM TO #A3#CJ ,,PM",
        "#JI3#JJ =   ,WRITE THE REPORT",
        "#JI3#CJ =",
        "#AJ3#JJ = = ,STAND-UP",
        "#AJ3#CJ",
        "#AA3#JJ",
        "#AA3#CJ",
        "#AB3#JJ =   ,LUNCH",
        "#AB3#CJ G",
        "#JA3#JJ =   ,READ",
    ];
    assert_eq!(to_scale(&day, TimeStyle::TwelveHour, uncontracted()), expected);
    let working = day_of(&[("Write", (9, 0), 60), ("Call", (9, 30), 30), ("Read", (16, 0), 60)]);
    assert_eq!(timeline(&page(&working, None, DAY, &now(), TimeStyle::TwelveHour), BraillePage::default()).pages, 1, "a working day and how it is read are on one page");
    let by_day = to_scale(&day, TimeStyle::TwentyFourHour, uncontracted());
    assert_eq!((by_day[0].as_str(), by_day[9].as_str()), ("#JI3#JJ TO #AC3#CJ", "#AC3#JJ =   ,READ"));
}

#[test]
fn a_block_that_starts_between_the_lines_to_scale_says_when_and_one_past_midnight_goes_on_to_its_end() {
    let day = day_of(&[("Write", (21, 0), 45), ("Read", (21, 45), 30), ("Film", (23, 0), 120)]);
    assert_eq!(
        to_scale(&day, TimeStyle::TwelveHour, uncontracted()),
        [
            "#I3#JJ ,,PM TO #A3#JJ ,,AM",
            "#JI3#JJ =   ,WRITE",
            "#JI3#CJ = = #I3#DE ,,PM1 ,READ",
            "#AJ3#JJ   =",
            "#AJ3#CJ",
            "#AA3#JJ =   ,FILM",
            "#AA3#CJ =",
            "#AB3#JJ =",
            "#AB3#CJ =",
        ]
    );
}

#[test]
fn days_whose_blocks_last_otherwise_are_never_the_same_to_scale() {
    let made = |first, third| {
        let day = day_of(&[("A", (9, 0), first), ("B", (9, 0), 30), ("C", (9, 30), third), ("D", (10, 0), 30)]);
        timeline(&page(&day, None, DAY, &now(), TimeStyle::TwelveHour), uncontracted()).brf
    };
    assert_ne!(made(90, 30), made(60, 60));
    let day = day_of(&[("Write", (9, 0), 60), ("Read", (10, 0), 30), ("Walk", (11, 0), 30)]);
    assert_eq!(
        to_scale(&day, TimeStyle::TwelveHour, uncontracted())[1..],
        ["#JI3#JJ = ,WRITE", "#JI3#CJ G", "#AJ3#JJ = ,READ", "#AJ3#CJ", "#AA3#JJ = ,WALK"],
        "one ends short of the next only where that is right under it"
    );
}

#[test]
fn names_that_run_over_to_scale_go_beside_the_lines_after_them_and_onto_their_own_only_where_those_have_names() {
    let long = "A meeting about the plans for the new building";
    let narrow = BraillePage { cells: 32, lines: 25, contracted: false };
    let day = day_of(&[(long, (9, 0), 90), ("Read", (10, 30), 30)]);
    assert_eq!(to_scale(&day, TimeStyle::TwelveHour, narrow)[1..], ["#JI3#JJ = ,A MEETING ABOUT THE", "#JI3#CJ =   PLANS FOR THE NEW", "#AJ3#JJ G   BUILDING", "#AJ3#CJ = ,READ"]);
    let day = day_of(&[(long, (9, 0), 30), ("Read", (9, 30), 30)]);
    let lines = to_scale(&day, TimeStyle::TwelveHour, narrow);
    assert_eq!(lines[1..], ["#JI3#JJ = ,A MEETING ABOUT THE", "        =   PLANS FOR THE NEW", "        G   BUILDING", "#JI3#CJ = ,READ"]);
}

#[test]
fn what_has_no_time_of_day_is_a_line_beside_a_day_to_scale_and_how_it_is_read_says_only_what_is_in_it() {
    let read = |snapshot: &Snapshot| timeline(&page(snapshot, None, DAY, &now(), TimeStyle::TwelveHour), uncontracted()).brf.replace("\r\n", " ").split_whitespace().collect::<Vec<_>>().join(" ");
    let mut snapshot = day_of(&[("Write", (9, 0), 60)]);
    let plain = read(&snapshot);
    assert!(plain.contains(",EACH LINE IS HALF AN HOUR4") && !plain.contains(",BARS SIDE") && !plain.contains(",A TIME BEFORE") && !plain.contains(",A LINE WITH NO TIME"), "{plain}");
    let inbox = Project::inbox();
    let mut task = Task::new(inbox.id, "Call the bank", OrderKey::middle());
    task.due = Some(Due::on(DAY));
    snapshot.tasks.insert(task.id, task);
    snapshot.projects.insert(inbox.id, inbox);
    for (title, minute, minutes) in [("Read", 15, 30), ("A name longer than what is left of its line", 0, 15)] {
        let series = BlockSeries::one_off(title, BlockKind::Work, DAY, time(9, minute, 0, 0), minutes).unwrap();
        snapshot.series.insert(series.id, series);
    }
    let all = read(&snapshot);
    for said in [",BARS SIDE", ",A TIME BEFORE", ",CALL THE BANK1 DUE"] {
        assert!(all.contains(said), "{said}: {all}");
    }
    let nothing = read(&Snapshot::default());
    assert!(nothing.contains(",NOTHING PLANNED") && !nothing.contains(",EACH LINE"), "{nothing}");
}

#[test]
fn a_day_with_more_bars_than_the_line_has_room_for_is_a_list_that_says_why_and_no_line_to_scale_is_too_long() {
    let many: Vec<(&str, (i8, i8), u32)> = (0..20).map(|minute| ("One of many https://example.com/an/address/no/line/holds", (9, minute), 300)).collect();
    let size = |cells, lines| BraillePage { cells, lines, contracted: false };
    let made = |snapshot: &Snapshot, period, size| timeline(&page(snapshot, period, DAY, &now(), TimeStyle::TwelveHour), size).brf;
    for count in 1..=many.len() {
        let day = day_of(&many[..count]);
        for period in [None, Some(Period::Week)] {
            for size in [size(20, 10), size(40, 25), size(100, 60)] {
                let brf = made(&day, period, size);
                assert!(pages(&brf).iter().all(|page| page.len() == size.lines as usize && page.iter().all(|line| line.len() <= size.cells as usize)), "{count} {size:?} {brf}");
                let bars = 8 + 2 * count + 6 <= size.cells as usize;
                assert_eq!(brf.contains(",TOO MANY"), !bars, "{count} {size:?} {brf}");
                assert_eq!(brf.contains(",EACH LINE"), bars, "{count} {size:?} {brf}");
            }
        }
    }
}

#[test]
fn a_week_to_scale_has_each_day_under_its_name_and_how_it_is_read_once() {
    let mut store = store();
    store.settings.braille = uncontracted();
    let made = lumenna_print::file(&store, Some(Period::Week), DAY, &now(), TimeStyle::TwelveHour, Kind::Timeline);
    assert_eq!(made.name, "Lumenna week of 2026-12-28 timeline.brf");
    assert_eq!(made.text.matches(",EACH LINE").count(), 1);
    assert_eq!(made.text.matches(",NOTHING PLANNED").count(), 6);
    let lines: Vec<&str> = made.text.split("\r\n").collect();
    let day = lines.iter().position(|line| line.contains("    ,THURSDAY #CA")).unwrap();
    assert_eq!(lines[day + 1..day + 3], ["#I3#JJ ,,AM TO #A3#JJ ,,PM", "#JI3#JJ = ,WRITE"]);
}
