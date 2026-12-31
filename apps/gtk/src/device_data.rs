//! What this desktop's own apps hold, handed to the core as it has them: GNOME's calendars and its
//! contacts' birthdays, which Evolution Data Server keeps for every app that shows them (GNOME
//! Calendar and Contacts, Evolution). Where it runs none there is nothing to offer. What each becomes is
//! the core's (`records::device`); nothing here is ever changed.
//!
//! The core calls these on threads of its own and waits. A calendar is opened once and kept open, on
//! the one connection this app has to the bus: what holds it goes as whoever opened it does, and a view
//! of it says when it changes.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use gtk::glib::{self, KeyFile, KeyFileFlags, Variant};
use gtk::{gdk, gio};
use lumenna_ffi::{Device, DeviceApps, people_in};
use lumenna_records::device::{DeviceCalendar, DevicePerson, DeviceReminder};

/// What the service's names on the bus begin with; each ends with the version of what it answers.
const SERVICE: &str = "org.gnome.evolution.dataserver";

/// Where its objects are.
const AT: &str = "/org/gnome/evolution/dataserver";

/// How long it is waited for, in milliseconds: it may have to start first.
const PATIENCE: i32 = 60_000;

/// Evolution Data Server, over the session's bus.
pub struct DeviceData {
    bus: gio::DBusConnection,
    /// The names it answers to: its sources, and its calendars and address books where it has each.
    sources: String,
    calendars: Option<String>,
    books: Option<String>,
    /// The calendars and address books open, by their source: the name and the path each answers at.
    open: Mutex<HashMap<String, (String, String)>>,
}

/// A calendar or an address book, as its settings say it.
struct Source {
    uid: String,
    name: String,
    account: String,
    colour: Option<String>,
}

/// The two kinds of what it keeps, which it answers for alike.
#[derive(Clone, Copy)]
enum Kind {
    Calendar,
    AddressBook,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Calendar => "Calendar",
            Self::AddressBook => "AddressBook",
        }
    }

    /// What asks for everything one holds that is of use here.
    fn query(self) -> &'static str {
        match self {
            // What is long over too: asked for by when it is, a day moved out of that time would be left
            // out, and look to be where its rule has it.
            Self::Calendar => "#t",
            Self::AddressBook => "(or (exists \"birth_date\") (exists \"anniversary\"))",
        }
    }
}

impl DeviceData {
    /// What this desktop keeps, where it keeps anything.
    pub fn new() -> Option<Self> {
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).ok()?;
        let names = ask(&bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "ListActivatableNames", None)?;
        let names: Vec<String> = names.child_value(0).get()?;
        let named = |what: &str| {
            let begins = format!("{SERVICE}.{what}");
            names.iter().find(|name| name.strip_prefix(&begins).is_some_and(|version| version.parse::<u32>().is_ok())).cloned()
        };
        let kept = Self { sources: named("Sources")?, calendars: named("Calendar"), books: named("AddressBook"), bus, open: Mutex::default() };
        (kept.has_calendars() || kept.has_contacts()).then_some(kept)
    }

    /// Whether it keeps calendars.
    pub fn has_calendars(&self) -> bool {
        self.calendars.is_some()
    }

    /// Whether it keeps contacts.
    pub fn has_contacts(&self) -> bool {
        self.books.is_some()
    }

    /// Tells `device` as what these hold changes, on GTK's main thread.
    pub fn follow(&self, device: &Arc<Device>) {
        let views = ["CalendarView", "AddressBookView"].map(|view| (format!("{SERVICE}.{view}"), ["ObjectsAdded", "ObjectsModified", "ObjectsRemoved"].as_slice()));
        let sources = ("org.freedesktop.DBus.ObjectManager".to_owned(), ["InterfacesAdded", "InterfacesRemoved"].as_slice());
        for (interface, signals) in views.into_iter().chain([sources]) {
            let from = interface.starts_with("org.freedesktop").then_some(self.sources.as_str());
            for signal in signals {
                // Weakly: the device keeps what it reads through.
                let device = Arc::downgrade(device);
                let told = move |_: gio::DBusSignalRef<'_>| {
                    if let Some(device) = device.upgrade() {
                        drop(gio::spawn_blocking(move || device.apps_changed()));
                    }
                };
                let heard = self.bus.subscribe_to_signal(from, Some(&interface), Some(signal), None, None, gio::DBusSignalFlags::NONE, told);
                // For as long as the app runs.
                std::mem::forget(heard);
            }
        }
    }

    /// The sources of `kind` in use.
    fn sources(&self, kind: Kind) -> Option<Vec<Source>> {
        let answer = ask(&self.bus, &self.sources, &format!("{AT}/SourceManager"), "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", None)?;
        let mut held: HashMap<String, KeyFile> = HashMap::new();
        for object in answer.child_value(0).iter() {
            let interfaces = glib::VariantDict::new(None);
            for interface in object.child_value(1).iter() {
                interfaces.insert_value(interface.child_value(0).str().unwrap_or_default(), &interface.child_value(1));
            }
            let Some(source) = interfaces.lookup_value(&format!("{SERVICE}.Source"), None) else { continue };
            let source = glib::VariantDict::new(Some(&source));
            let said = |name: &str| source.lookup::<String>(name).ok().flatten();
            let (Some(uid), Some(data)) = (said("UID"), said("Data")) else { continue };
            let file = KeyFile::new();
            if file.load_from_data(&data, KeyFileFlags::KEEP_TRANSLATIONS).is_ok() {
                held.insert(uid, file);
            }
        }
        const MAIN: &str = "Data Source";
        let parent = |file: &KeyFile| file.string(MAIN, "Parent").ok().map(String::from).filter(|parent| !parent.is_empty());
        let named = |file: &KeyFile| file.locale_string(MAIN, "DisplayName", None).map(String::from).unwrap_or_default();
        let in_use = |file: &KeyFile| {
            // One is off where what it is of is, an account turned off.
            let mut up = Some(file);
            for _ in 0..8 {
                let Some(file) = up else { break };
                if file.boolean(MAIN, "Enabled").is_ok_and(|on| !on) {
                    return false;
                }
                up = parent(file).and_then(|parent| held.get(&parent));
            }
            true
        };
        let kind = match kind {
            Kind::Calendar => "Calendar",
            Kind::AddressBook => "Address Book",
        };
        let of_kind = held.iter().filter(|(_, file)| {
            let backend = file.string(kind, "BackendName");
            // The birthdays are the contacts', which the core reads itself.
            backend.is_ok_and(|backend| backend != "contacts" && !backend.is_empty()) && in_use(file)
        });
        let source = |(uid, file): (&String, &KeyFile)| Source {
            uid: uid.clone(),
            name: named(file),
            account: parent(file).and_then(|parent| held.get(&parent)).map(named).unwrap_or_default(),
            colour: file.string(kind, "Color").ok().and_then(|colour| gdk::RGBA::parse(colour).ok()).map(|colour| {
                let part = |part: f32| (part * 255.0).round() as u8;
                format!("#{:02X}{:02X}{:02X}", part(colour.red()), part(colour.green()), part(colour.blue()))
            }),
        };
        Some(of_kind.map(source).collect())
    }

    /// Where the `kind` that is `source` answers, opened if it was not.
    fn opened(&self, kind: Kind, source: &str) -> Option<(String, String)> {
        if let Some(open) = self.open.lock().unwrap_or_else(PoisonError::into_inner).get(source) {
            return Some(open.clone());
        }
        let bus = match kind {
            Kind::Calendar => self.calendars.as_ref()?,
            Kind::AddressBook => self.books.as_ref()?,
        };
        let name = kind.name();
        let factory = format!("{AT}/{name}Factory");
        let (path, bus) = ask(&self.bus, bus, &factory, &format!("{SERVICE}.{name}Factory"), &format!("Open{name}"), Some(&(source,).into()))?.get::<(String, String)>()?;
        let interface = format!("{SERVICE}.{name}");
        ask(&self.bus, &bus, &path, &interface, "Open", None)?;
        // It is read whether or not it can say when it changes.
        if let Some(view) = ask(&self.bus, &bus, &path, &interface, "GetView", Some(&(kind.query(),).into())) {
            let view: String = view.child_value(0).str().unwrap_or_default().to_owned();
            let interface = format!("{interface}View");
            // Not of what is there already.
            let _ = ask(&self.bus, &bus, &view, &interface, "SetFlags", Some(&(0_u32,).into()));
            let _ = ask(&self.bus, &bus, &view, &interface, "Start", None);
        }
        let open = (bus, path);
        self.open.lock().unwrap_or_else(PoisonError::into_inner).insert(source.to_owned(), open.clone());
        Some(open)
    }

    /// Everything of use in the `kind` that is `source`, each as it is kept, with where to ask more of
    /// it; none where it cannot be read.
    fn holds(&self, kind: Kind, source: &str) -> Option<(Vec<String>, (String, String))> {
        let list = match kind {
            Kind::Calendar => "GetObjectList",
            Kind::AddressBook => "GetContactList",
        };
        let interface = format!("{SERVICE}.{}", kind.name());
        // Twice: what held one open may have gone since.
        for _ in 0..2 {
            let (bus, path) = self.opened(kind, source)?;
            if let Some(answer) = ask(&self.bus, &bus, &path, &interface, list, Some(&(kind.query(),).into())) {
                return Some((answer.child_value(0).get()?, (bus, path)));
            }
            self.open.lock().unwrap_or_else(PoisonError::into_inner).remove(source);
        }
        None
    }

    /// What the calendar that is `source` holds, as one of iCalendar's, with the zones its events name.
    fn icalendar(&self, source: &str) -> Option<String> {
        let (events, (bus, path)) = self.holds(Kind::Calendar, source)?;
        let zones: BTreeSet<String> = events.iter().flat_map(|event| zones_in(event)).collect();
        let explained = zones.into_iter().filter_map(|zone| {
            let zone = ask(&self.bus, &bus, &path, &format!("{SERVICE}.Calendar"), "GetTimezone", Some(&(zone.as_str(),).into()))?;
            Some(zone.child_value(0).str()?.trim().to_owned())
        });
        let mut text = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\n".to_owned();
        for part in explained.chain(events.iter().map(|event| event.trim().to_owned())) {
            text += &part;
            text += "\r\n";
        }
        Some(text + "END:VCALENDAR\r\n")
    }
}

impl DeviceApps for DeviceData {
    fn calendars(&self, _: i64, _: i64, _: bool) -> Option<Vec<DeviceCalendar>> {
        // One that cannot be read is left out, never handed over with nothing in it.
        let calendar = |source: Source| {
            let icalendar = Some(self.icalendar(&source.uid)?);
            Some(DeviceCalendar { id: source.uid, name: source.name, account: source.account, colour: source.colour, events: Vec::new(), icalendar })
        };
        self.calendars.as_ref()?;
        Some(self.sources(Kind::Calendar)?.into_iter().filter_map(calendar).collect())
    }

    fn people(&self, _: bool) -> Option<Vec<DevicePerson>> {
        let sources = self.sources(Kind::AddressBook)?;
        // An address book not read would take its people's days away.
        let cards: Option<Vec<Vec<String>>> = sources.iter().map(|source| Some(self.holds(Kind::AddressBook, &source.uid)?.0)).collect();
        Some(people_in(&cards?.concat().join("\r\n")))
    }

    fn reminders(&self, _: bool) -> Option<Vec<DeviceReminder>> {
        None
    }
}

/// The zones `event` names.
fn zones_in(event: &str) -> Vec<String> {
    // A long line goes on in the next, after a blank.
    let whole = event.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
    let zone = |line: &str| {
        let named = line.split_once(";TZID=")?.1;
        match named.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"').map(|(zone, _)| zone.to_owned()),
            None => named.split([':', ';']).next().map(str::to_owned),
        }
    };
    whole.lines().filter_map(zone).collect()
}

/// What `bus` answers; none where it could not.
fn ask(on: &gio::DBusConnection, bus: &str, path: &str, interface: &str, method: &str, said: Option<&Variant>) -> Option<Variant> {
    on.call_sync(Some(bus), path, interface, method, said, None, gio::DBusCallFlags::NONE, PATIENCE, gio::Cancellable::NONE).ok()
}

#[cfg(test)]
mod tests {
    use super::zones_in;

    #[test]
    fn a_zone_named_over_two_lines_is_found_whole() {
        let event = "BEGIN:VEVENT\r\nDTSTART;TZID=\"/freeassociation.sourceforge.net/America/Indiana/Indianap\r\n olis\":20270108T090000\r\nDTEND;TZID=Europe/Berlin:20270108T100000\r\nSUMMARY:A\r\nEND:VEVENT";
        assert_eq!(zones_in(event), ["/freeassociation.sourceforge.net/America/Indiana/Indianapolis", "Europe/Berlin"]);
    }
}
