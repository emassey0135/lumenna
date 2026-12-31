//! The planner: a day as it is lived, as a tree, drawn from the app's view (`view.day`): which
//! day, its rows, the row in hand and what is folded are the app's.
//!
//! The first row is the summary — what a glance at a timeline gives a sighted user. Then
//! blocks in time order with their sittings beneath them, free time as rows of its own, and
//! now as a position rather than a highlight. Today opens on now, not on midnight.
//!
//! On a sitting, Space starts or stops its timer and Delete takes it out of the block; on a
//! block, Enter changes it and Delete deletes it; on free time, Enter adds a block there.
//! Everything else is in the row's context menu. What can be done to the day itself is the
//! summary row's, and the Day menu's. Each runs as the app's (`rows.rs`), but for a sitting's
//! task, whose form is the details.

use std::rc::Rc;

use lumenna_app::lines::Lines;
use lumenna_app::{DayItem, ViewModel};
use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::UI::Controls::{NM_DBLCLK, NMHDR};

use super::app::App;
use super::controls::rect;
use super::rows::{Rows, Shown};
use super::timeline::Timeline;
use super::tree::Item;
use super::view::{Metrics, View};
use super::actions;

const TREE: u16 = 504;

pub struct DayView {
    pub rows: Rows<DayItem>,
    /// The day to scale, with the list.
    timeline: Rc<Timeline>,
}

impl DayView {
    pub fn create(_app: &App, pane: HWND) -> Rc<Self> {
        Rc::new(Self { rows: Rows::create(pane, TREE, &super::words().the_day, false), timeline: Timeline::create(pane) })
    }

    /// Draws the app's day: `landed` when the app moved the row in hand itself.
    pub fn draw(&self, app: &App, view: &ViewModel, lines: &Lines, landed: bool) {
        let Some(day) = &view.day else { return };
        app.set_title(&lines.day_title);
        let shown = day
            .items
            .iter()
            .zip(&lines.day)
            .map(|(item, line)| Shown {
                item: Item {
                    key: item.key.clone(),
                    text: line.text.clone(),
                    depth: item.depth,
                    checked: None,
                    expanded: item.expanded,
                    swatch: item.swatch(),
                    emoji: item.emoji(),
                    heading: false,
                },
                row: item.clone(),
                offered: item.offered.clone(),
            })
            .collect();
        self.rows.draw(app, shown, view.focus.as_deref(), landed);
        self.timeline.draw(app, view.drawing.as_ref());
    }
}

impl View for DayView {
    fn focus_target(&self) -> HWND {
        self.rows.tree.hwnd
    }

    fn layout(&self, width: i32, height: i32, m: Metrics) {
        let gap = m.gap();
        self.timeline.layout(self.rows.tree.hwnd, rect(gap, gap, width - 2 * gap, (height - 2 * gap).max(m.line)), m);
    }

    fn notify(&self, app: &App, header: &NMHDR, lparam: LPARAM) -> Option<isize> {
        if header.hwndFrom == self.rows.tree.hwnd && header.code == NM_DBLCLK {
            app.defer(|app| {
                if let Some(day) = app.day() {
                    day.rows.open(app);
                }
            });
            return Some(1);
        }
        self.rows.notify(app, header, lparam)
    }

    fn context_menu(&self, app: &App, control: HWND, point: Option<POINT>) -> bool {
        self.rows.context_menu(app, control, point, |key, _, action| actions::act_on_row(app, key, action))
    }

    fn take(&self, key: &str) {
        self.rows.take(key);
    }

    fn enter(&self, app: &App, focus: HWND) -> bool {
        if focus == self.rows.tree.hwnd {
            self.rows.open(app);
            return true;
        }
        false
    }

    fn took_fold(&self) -> bool {
        self.rows.took_fold()
    }

    fn windows(&self) -> Vec<HWND> {
        vec![self.rows.tree.hwnd, self.timeline.hwnd]
    }
}
