//! Every block series, drawn from the app's view of Blocks (`view.list`), under how many there are: Enter changes one, Delete runs its Delete, and the context menu offers what the core
//! gives each row, run as the app's (`rows.rs`), its form the app's block form.

use std::rc::Rc;

use lumenna_app::ViewModel;
use lumenna_app::lines::Lines;
use lumenna_records::RowView;
use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::UI::Controls::{NM_DBLCLK, NMHDR, WC_STATICW};
use windows::Win32::System::SystemServices::SS_NOPREFIX;

use super::app::App;
use super::controls::{self, rect};
use super::rows::{Rows, Shown};
use super::tree::Item;
use super::view::{Metrics, View};
use super::actions;

const TREE: u16 = 600;

pub struct BlockList {
    count: HWND,
    pub rows: Rows<RowView>,
}

impl BlockList {
    pub fn create(_app: &App, pane: HWND) -> Rc<Self> {
        let count = controls::create(pane, WC_STATICW, "", SS_NOPREFIX.0, 0, 0);
        let rows = Rows::create(pane, TREE, &lumenna_records::places::place_title(&lumenna_records::places::Place::Blocks), false);
        Rc::new(Self { count, rows })
    }

    /// Draws the app's Blocks: `landed` when the app moved the row in hand itself.
    pub fn draw(&self, app: &App, view: &ViewModel, lines: &Lines, landed: bool) {
        let Some(list) = &view.list else { return };
        controls::set_text(self.count, &lines.readback);
        let shown = list
            .items
            .iter()
            .zip(&lines.list)
            .map(|(item, line)| Shown {
                item: Item {
                    key: item.key.clone(),
                    text: line.text.clone(),
                    depth: item.row.depth,
                    checked: None,
                    expanded: item.row.expanded,
                    swatch: item.row.swatch.clone(),
                    emoji: item.row.emoji.clone(),
                    heading: item.heading,
                },
                row: item.row.clone(),
                offered: actions::of_row(&list.offered, &item.actions),
            })
            .collect();
        self.rows.draw(app, shown, view.focus.as_deref(), landed);
    }

}

impl View for BlockList {
    fn focus_target(&self) -> HWND {
        self.rows.tree.hwnd
    }

    fn layout(&self, width: i32, height: i32, m: Metrics) {
        let gap = m.gap();
        controls::place(self.count, rect(gap, gap, width - 2 * gap, m.line));
        let y = gap + m.line + gap;
        controls::place(self.rows.tree.hwnd, rect(gap, y, width - 2 * gap, (height - y - gap).max(m.line)));
    }

    fn notify(&self, app: &App, header: &NMHDR, lparam: LPARAM) -> Option<isize> {
        if header.hwndFrom == self.rows.tree.hwnd && header.code == NM_DBLCLK {
            app.defer(|app| {
                if let Some(blocks) = app.blocks() {
                    blocks.rows.open(app);
                }
            });
            return Some(1);
        }
        self.rows.notify(app, header, lparam)
    }

    fn context_menu(&self, app: &App, control: HWND, point: Option<POINT>) -> bool {
        self.rows.context_menu(app, control, point, |key, _, action| actions::act_on_row(app, key, action))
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
        vec![self.count, self.rows.tree.hwnd]
    }
}
