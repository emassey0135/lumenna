//! The page as one HTML document, for the platform to print and for a screen reader to read: headings,
//! lists and tables, and beside them a day or a week to scale, which is hidden from one.
//!
//! **Nothing in it runs or is loaded from anywhere**, and it says so itself (`default-src 'none'`), since
//! an event's words are other people's: every word goes in through [`text`].

use std::fmt::Write as _;

use lumenna_records::drawing::{BoxLook, DrawnBox, Drawing};
use lumenna_records::paper::{DONE, nothing};
use lumenna_records::types::Swatch;

use crate::page::{Day, Entry, Month, Page};

/// How it looks. Colours are lines, which print where a background does not, and sizes are paper's.
const STYLE: &str = "\
:root{color-scheme:light}\
@page{margin:1.5cm}\
body{margin:1.5em auto;max-width:50em;padding:0 1em;font:11pt/1.35 system-ui,sans-serif;color:#000;background:#fff}\
@media print{body{margin:0;max-width:none;padding:0 1px}}\
h1{font-size:1.6em;margin:0 0 .2em}h2{font-size:1.2em;margin:1em 0 .3em;break-after:avoid}\
ul{list-style:none;margin:0;padding:0}ul ul{margin-left:1.6em}\
li{margin:.35em 0;break-inside:avoid;overflow-wrap:anywhere}\
.what{font-weight:600}.under .what,.task>.what{font-weight:normal}\
.block{border-left:.25em solid #777;padding-left:.6em}\
.said{position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset(50%)}\
.tick{display:inline-block;width:.75em;height:.75em;border:1px solid #000;margin-right:.45em;text-align:center;line-height:.75em}\
.notes{white-space:pre-wrap;margin:.2em 0 0}\
table{border-collapse:collapse;width:100%;table-layout:fixed}\
th{font-weight:600;padding:.2em}td{border:1px solid #777;vertical-align:top;height:5em;padding:.25em;font-size:8.5pt;overflow-wrap:anywhere}\
tr{break-inside:avoid}td.out{border:0}td p{margin:.15em 0}.number{font-weight:600;font-size:10pt}\
section.month{break-before:page}section.month:first-of-type{break-before:auto}\
.drawn{position:relative;margin:.6em 0;break-inside:avoid;font-size:7.5pt;line-height:1.2}\
.beside{float:right;width:44%;margin-left:1.2em}\
.space,.over{position:relative;margin-left:4em}\
.head{position:relative;height:1.5em;margin-left:4em;font-weight:600}.head div{position:absolute;text-align:center}\
.hour{position:absolute;left:-4em;right:0;border-top:1px solid #ccc}.hour span{position:absolute;top:-.6em;left:0;background:#fff;padding-right:.3em}\
.line{position:absolute;top:0;bottom:0;border-left:1px solid #ccc}\
.box{position:absolute;box-sizing:border-box;overflow:hidden;overflow-wrap:anywhere;border:1px solid #777;border-left-width:.35em;border-radius:.2em;background:#fff;padding:0 .3em}\
.box div{overflow:hidden}.box b{display:block}.one{white-space:nowrap}.one b{overflow:hidden;text-overflow:ellipsis}.way{border-style:dashed;border-right:0}.plain{border:0}\
@media screen and (max-width:40em){.beside{float:none;width:auto;margin-left:0}}";

/// `text` as it goes in a document: none of it is markup.
fn text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            // No document may hold these.
            c if c.is_control() && !matches!(c, '\n' | '\t') => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// `page` as a whole document.
#[must_use]
pub fn html(page: &Page) -> String {
    let title = text(&page.title);
    let mut out = format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\">\
         <meta name=\"viewport\" content=\"width=device-width\"><title>{title}</title><style>{STYLE}</style></head>\n<body><h1>{title}</h1>\n"
    );
    if !page.summary.is_empty() {
        put(&mut out, format_args!("<p>{}</p>\n", text(&page.summary)));
    }
    for left_out in &page.left_out {
        put(&mut out, format_args!("<p>{}</p>\n", text(left_out)));
    }
    let one = page.days.len() == 1;
    if let Some(drawing) = &page.drawing {
        drawn(&mut out, drawing, one);
    }
    for day in &page.days {
        // A day's own title is the page's.
        if !one {
            put(&mut out, format_args!("<h2>{}</h2>\n", text(&day.title)));
        }
        if day.entries.is_empty() {
            put(&mut out, format_args!("<p>{}</p>\n", nothing()));
        } else {
            out.push_str("<ul>\n");
            day.entries.iter().for_each(|entry| listed(&mut out, entry));
            out.push_str("</ul>\n");
        }
    }
    for month in &page.months {
        grid(&mut out, month, page.months.len() > 1);
    }
    out.push_str("</body></html>\n");
    out
}

fn put(out: &mut String, args: std::fmt::Arguments) {
    out.write_fmt(args).expect("a string takes it");
}

/// The box to tick before what can be done, for eyes: that it is done is said in its line.
fn tick(done: Option<bool>) -> &'static str {
    match done {
        None => "",
        Some(false) => "<span class=\"tick\" aria-hidden=\"true\"></span>",
        Some(true) => "<span class=\"tick\" aria-hidden=\"true\">\u{d7}</span>",
    }
}

fn emoji(emoji: Option<&str>) -> String {
    emoji.map(|emoji| format!("<span aria-hidden=\"true\">{} </span>", text(emoji))).unwrap_or_default()
}

/// A border of the colour, where there is one.
fn coloured(swatch: Option<&Swatch>) -> String {
    swatch.map(|swatch| format!("border-left-color:{}", text(&swatch.light))).unwrap_or_default()
}

fn listed(out: &mut String, entry: &Entry) {
    let kind = if entry.done.is_some() { "task" } else { "block" };
    put(out, format_args!("<li class=\"{kind}\" style=\"{}\">{}{}<span class=\"what\">{}</span>", coloured(entry.swatch.as_ref()), tick(entry.done), emoji(entry.emoji.as_deref()), text(&entry.line.title)));
    if !entry.line.detail.is_empty() {
        put(out, format_args!(", {}", text(&entry.line.detail)));
    }
    if !entry.notes.trim().is_empty() {
        put(out, format_args!("<p class=\"notes\">{}</p>", text(entry.notes.trim())));
    }
    if !entry.under.is_empty() {
        out.push_str("<ul class=\"under\">");
        entry.under.iter().for_each(|entry| listed(out, entry));
        out.push_str("</ul>");
    }
    out.push_str("</li>\n");
}

/// A month's days, a week to a row; under its own heading where it is one of several.
fn grid(out: &mut String, month: &Month, several: bool) {
    out.push_str("<section class=\"month\">");
    if several {
        put(out, format_args!("<h2>{}</h2>", text(&month.title)));
    }
    out.push_str("<table><thead><tr>");
    for weekday in &month.weekdays {
        put(out, format_args!("<th scope=\"col\">{weekday}</th>"));
    }
    out.push_str("</tr></thead><tbody>\n");
    let cells: Vec<Option<&Day>> = std::iter::repeat_n(None, month.before).chain(month.days.iter().map(Some)).collect();
    for week in cells.chunks(7) {
        out.push_str("<tr>");
        for at in 0..7 {
            let Some(day) = week.get(at).copied().flatten() else {
                out.push_str("<td class=\"out\"></td>");
                continue;
            };
            put(out, format_args!("<td><span class=\"number\">{}</span>", day.date.day()));
            // What is in a block comes after it, and no further in: a day here is narrow.
            for entry in day.entries.iter().flat_map(|entry| std::iter::once(entry).chain(&entry.under)) {
                // Its line here has no room for what is said of it: that it is done is said, and the tick seen.
                let done = if entry.done == Some(true) { format!("<span class=\"said\">, {DONE}</span>") } else { String::new() };
                put(out, format_args!("<p style=\"{}\">{}{}{}{done}</p>", entry.swatch.as_ref().map(|swatch| format!("border-left:.25em solid {};padding-left:.25em", text(&swatch.light))).unwrap_or_default(), tick(entry.done), emoji(entry.emoji.as_deref()), text(&entry.short)));
            }
            out.push_str("</td>");
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</tbody></table></section>\n");
}

/// The hours a drawing goes from and to on paper: a day from eight to six, and whatever is outside it.
fn hours(drawing: &Drawing) -> (f32, f32) {
    let shown = || drawing.boxes.iter().filter(|b| b.look != BoxLook::Free);
    let from = shown().map(|b| b.top * 24.0).fold(8.0_f32, f32::min).max(0.0).floor();
    let to = shown().map(|b| (b.top + b.height) * 24.0).fold(18.0_f32, f32::max).min(24.0).ceil();
    (from, to)
}

fn drawn(out: &mut String, drawing: &Drawing, beside: bool) {
    let (from, to) = hours(drawing);
    // A place down the drawing as a share of the hours shown, in hundredths.
    let down = |share: f32| (share * 24.0 - from) / (to - from) * 100.0;
    put(out, format_args!("<div class=\"drawn{}\" aria-hidden=\"true\">", if beside { " beside" } else { "" }));
    if !drawing.columns.is_empty() {
        out.push_str("<div class=\"head\">");
        for column in &drawing.columns {
            put(out, format_args!("<div style=\"left:{}%;width:{}%\">{}</div>", column.left * 100.0, column.width * 100.0, text(&column.title)));
        }
        out.push_str("</div>");
    }
    if drawing.banner_lines > 0 {
        put(out, format_args!("<div class=\"over\" style=\"height:{:.2}em\">", f64::from(drawing.banner_lines) * 1.5));
        for over in &drawing.banner {
            boxed(out, over, over.top * 100.0, over.height * 100.0, 1);
        }
        out.push_str("</div>");
    }
    // As tall as fits on one sheet of Letter or A4 with what is over it.
    let tall = ((to - from) * 1.6).min(19.0);
    put(out, format_args!("<div class=\"space\" style=\"height:{tall}cm\">"));
    for mark in drawing.marks.iter().filter(|mark| (from..=to).contains(&(mark.top * 24.0))) {
        put(out, format_args!("<div class=\"hour\" style=\"top:{:.3}%\"><span>{}</span></div>", down(mark.top), text(&mark.title)));
    }
    for column in &drawing.columns {
        put(out, format_args!("<div class=\"line\" style=\"left:{}%\"></div>", column.left * 100.0));
    }
    for drawn in drawing.boxes.iter().filter(|b| b.look != BoxLook::Free) {
        let share = drawn.height * 24.0 / (to - from);
        boxed(out, drawn, down(drawn.top), share * 100.0, (share * tall / LINE) as usize);
    }
    out.push_str("</div></div>\n");
}

/// How tall a line in a drawing is, in centimetres: nine points.
const LINE: f32 = 9.0 * 2.54 / 72.0;

/// A box, `lines` of whose words fit in it: what does not fit is left out whole, never cut through.
fn boxed(out: &mut String, drawn: &DrawnBox, top: f32, height: f32, lines: usize) {
    let lines = lines.max(1);
    let look = match drawn.look {
        BoxLook::Travel => " way",
        BoxLook::Task => " plain",
        BoxLook::Block | BoxLook::Free | BoxLook::Cell => "",
    };
    put(out, format_args!(
        "<div class=\"box{look}\" style=\"left:{:.3}%;width:{:.3}%;top:{top:.3}%;height:{height:.3}%;{}\"><div class=\"{}\" style=\"height:{:.1}em\">{}<b>{}</b>{}</div></div>",
        drawn.left * 100.0,
        drawn.width * 100.0,
        coloured(drawn.swatch.as_ref()),
        if lines == 1 { "one" } else { "" },
        lines as f32 * 1.2,
        emoji(drawn.emoji.as_deref()),
        text(&drawn.title),
        text(&drawn.detail),
    ));
}
