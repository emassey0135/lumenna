//! The places: Today, Tasks, the projects as they nest, labels, saved filters, Blocks, the
//! trash, drawn from the app's view (`view.sidebar`), with its row in hand (`sidebar_held`) and
//! its folding.
//!
//! A tree view like every list here, so a subproject's level is the control's to report.
//! Moving through it shows each place in the middle pane, as Explorer's folder tree does.
//! What a project, label, filter or heading can have done to it is the core's, offered in its
//! context menu and run as the app's, the row held first so the change lands back here; Delete
//! runs a row's Delete and F2 its Rename.

use std::cell::{Cell, RefCell};

use lumenna_app::{ActingOn, Side, ViewModel};
use lumenna_ffi::ShellEvent;
use lumenna_records::{ActionKind, Offered};
use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::UI::Controls::{
    NM_SETFOCUS, NMHDR, NMTREEVIEWW, NMTVKEYDOWN, TVIS_EXPANDED, TVN_ITEMEXPANDEDW, TVN_KEYDOWN, TVN_SELCHANGEDW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DELETE, VK_F2};

use super::app::App;
use super::controls::{self, rect};
use super::tree::{Item, Tree};
use super::view::Metrics;
use super::{actions, menu, screens};
use lumenna_records::places::{Place, SidebarEntry, SidebarGroup, SidebarKind};

const TREE: u16 = 200;
pub struct Sidebar {
    pub tree: Tree,
    entries: RefCell<Vec<SidebarEntry>>,
    /// The place shown when the sidebar was last drawn, by key.
    shown: RefCell<String>,
    /// The landing count of the sidebar's row in hand when last drawn.
    landing: Cell<u32>,
    /// Whether a row here was put in hand since the main list's last was.
    acting: Cell<bool>,
    /// A row the tree itself just folded or unfolded, which the tree has already said.
    pub folded_by_tree: Cell<bool>,
}

impl Sidebar {
    pub fn create(pane: HWND) -> Self {
        Self {
            tree: Tree::create(pane, TREE, &super::words().places, false),
            entries: RefCell::new(Vec::new()),
            shown: RefCell::new(String::new()),
            landing: Cell::new(0),
            acting: Cell::new(false),
            folded_by_tree: Cell::new(false),
        }
    }

    pub fn layout(&self, width: i32, height: i32, m: Metrics) {
        let gap = m.gap();
        controls::place(self.tree.hwnd, rect(gap, gap, width - gap, height - 2 * gap));
    }

    /// Draws the app's sidebar. The selection moves to the row the app holds when it moved it
    /// (a place renamed, made or deleted), to the place shown when another was opened, and
    /// otherwise stays where the person left it.
    pub fn draw(&self, app: &App, view: &ViewModel) {
        if !view.ready {
            return;
        }
        let items = view
            .sidebar
            .iter()
            .map(|entry| Item {
                key: entry.key(),
                text: entry.text.clone(),
                depth: entry.depth,
                checked: None,
                expanded: fold(entry).map(|kind| kind == ActionKind::Collapse),
                swatch: entry.swatch.clone(),
                emoji: entry.emoji.clone(),
                heading: false,
            })
            .collect();
        *self.entries.borrow_mut() = view.sidebar.clone();
        let rebuilt = self.tree.set(items);
        // What the window shows, which has followed the app: this turn may be from before the
        // person last went somewhere.
        let place = app.place_shown().as_ref().map(place_key).unwrap_or_default();
        let opened = *self.shown.borrow() != place;
        *self.shown.borrow_mut() = place.clone();
        let held = &view.sidebar_held;
        let landed = held.landing != self.landing.replace(held.landing);
        let target = if landed {
            held.focus.clone()
        } else if opened {
            Some(place)
        } else if rebuilt {
            held.focus.clone().or(Some(place))
        } else {
            None
        };
        if let Some(index) = target.and_then(|key| self.tree.index_of(&key)) {
            self.tree.select_quietly(index);
        }
        if landed && controls::lost(app.main) {
            controls::focus(self.tree.hwnd);
        }
    }

    /// Puts the row selected in hand here, for what is done next.
    pub fn hold(&self, app: &App) {
        if let Some(entry) = self.selected() {
            app.crux.send(ShellEvent::Hold(Side::Sidebar, entry.key()));
            self.acting.set(true);
        }
    }

    /// The row selected, as what a command is for, while focus is here.
    pub fn held(&self) -> Option<ActingOn> {
        (controls::focused() == self.tree.hwnd).then(|| self.selected()).flatten().map(|entry| ActingOn::Held(Side::Sidebar, entry.key()))
    }

    /// Focus came into the main list: its row is in hand again, if one here was.
    pub fn left(&self, app: &App) {
        if self.acting.take()
            && let Some(key) = app.crux.view().focus
        {
            app.crux.send(ShellEvent::Focus(key));
        }
    }

    fn selected(&self) -> Option<SidebarEntry> {
        let index = self.tree.selected()?;
        self.entries.borrow().get(index).cloned()
    }

    pub fn notify(&self, app: &App, header: &NMHDR, lparam: LPARAM) -> Option<isize> {
        if header.hwndFrom != self.tree.hwnd {
            return None;
        }
        match header.code {
            TVN_SELCHANGEDW if !self.tree.busy() => {
                if let Some(entry) = self.selected()
                    && let SidebarKind::Place(place) = entry.kind
                    && app.place_shown().is_none_or(|shown| shown.id() != place.id())
                {
                    app.show_place(place);
                }
                // After the place opens, which puts its own list's row in hand.
                self.hold(app);
                Some(0)
            }
            // Come back to with no move made, the row there is in hand again.
            NM_SETFOCUS if !self.tree.busy() => {
                self.hold(app);
                Some(0)
            }
            TVN_ITEMEXPANDEDW if !self.tree.busy() => {
                // Folding is the app's: the tree's own Left, Right or click is its Expand or
                // Collapse.
                let notice = unsafe { &*(lparam.0 as *const NMTREEVIEWW) };
                let kind = if notice.itemNew.state.0 & TVIS_EXPANDED.0 != 0 { ActionKind::Expand } else { ActionKind::Collapse };
                let entry = self.tree.index_of_handle(notice.itemNew.hItem).and_then(|i| self.entries.borrow().get(i).cloned());
                if let Some(entry) = entry
                    && let Some(action) = actions::of_kind(&entry.offered, &[kind])
                {
                    self.folded_by_tree.set(true);
                    // A click can fold an entry other than the one selected, which the app
                    // holds to fold it: the selected one is held again after.
                    let selected = self.selected().map(|selected| selected.key()).filter(|selected| *selected != entry.key());
                    self.act(app, &entry, action);
                    if selected.is_some() {
                        self.hold(app);
                    }
                }
                Some(0)
            }
            TVN_KEYDOWN => {
                // Delete and F2 do what they do in Explorer: the row's own Delete, asking first
                // as the context menu's does, and its Rename. Where there is none, as for the
                // Inbox, the app says why.
                let key = unsafe { &*(lparam.0 as *const NMTVKEYDOWN) }.wVKey;
                let runs = match key {
                    k if k == VK_DELETE.0 => "delete",
                    k if k == VK_F2.0 => "rename",
                    _ => return Some(0),
                };
                // A heading has no actions, and stays quiet.
                if let Some(entry) = self.selected().filter(|entry| !entry.offered.is_empty()) {
                    app.crux.send(ShellEvent::KeyOn(ActingOn::Held(Side::Sidebar, entry.key()), runs.to_owned()));
                }
                Some(1)
            }
            _ => None,
        }
    }

    pub fn context_menu(&self, app: &App, control: HWND, point: Option<POINT>) -> bool {
        if control != self.tree.hwnd {
            return false;
        }
        let index = point.and_then(|p| self.tree.index_at(p)).or_else(|| self.tree.selected());
        let Some(index) = index else { return true };
        let Some(entry) = self.entries.borrow().get(index).cloned() else { return true };
        let mut items = actions::menu(&entry.offered);
        // A place opens in a window of its own besides.
        let place = if let SidebarKind::Place(place) = &entry.kind { Some(place.clone()) } else { None };
        if place.is_some() {
            if !items.is_empty() {
                items.push((0, String::new()));
            }
            items.push((menu::NEW_WINDOW, super::words().open_in_new_window.clone()));
        }
        if items.is_empty() {
            return true;
        }
        let items: Vec<(u16, &str)> = items.iter().map(|(id, text)| (*id, text.as_str())).collect();
        let at = point.unwrap_or_else(|| self.tree.menu_point(index));
        match (app.popup(&items, at), place) {
            (Some(menu::NEW_WINDOW), Some(place)) => screens::open_beside(app, place),
            (Some(command), _) => {
                if let Some(action) = actions::chosen(&entry.offered, command) {
                    self.act(app, &entry, action);
                }
            }
            (None, _) => {}
        }
        true
    }

    /// Adds a project, label or saved filter, as its heading's New does: for the File menu.
    pub fn add(&self, app: &App, group: SidebarGroup) {
        let key = SidebarEntry::key_of(&SidebarKind::Group(group));
        let entry = self.entries.borrow().iter().find(|entry| entry.key() == key).cloned();
        // A heading's own action comes first, before its folding.
        if let Some(entry) = entry
            && let Some(action) = entry.offered.first().cloned()
        {
            self.act(app, &entry, action);
        }
    }

    /// Runs one of a row's actions as the app's, the row held first: what it renames, makes or
    /// removes, the app goes to, and the window with it.
    fn act(&self, app: &App, entry: &SidebarEntry, action: Offered) {
        app.crux.send(ShellEvent::ActOn(ActingOn::Held(Side::Sidebar, entry.key()), action));
    }
}

/// The Expand or Collapse a row offers, when something is under it.
fn fold(entry: &SidebarEntry) -> Option<ActionKind> {
    entry.offered.iter().map(|action| action.kind).find(|kind| matches!(kind, ActionKind::Expand | ActionKind::Collapse))
}

pub fn place_key(place: &Place) -> String {
    SidebarEntry::key_of(&SidebarKind::Place(place.clone()))
}
