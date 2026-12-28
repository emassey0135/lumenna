//! Two projects or labels of one name, merged on two devices that have not yet heard from each
//! other: each way round, everything ends up in one, on both, and undo takes it back.

mod shared;

use lumenna_core::snapshot::Snapshot;
use lumenna_host::Lumenna;
use shared::sync;

struct Device {
    lumenna: std::sync::Arc<Lumenna>,
    _directory: tempfile::TempDir,
}

impl Device {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        Self { lumenna: Lumenna::open(directory.path().to_str().unwrap()).unwrap(), _directory: directory }
    }

    fn now(&self) -> Snapshot {
        self.lumenna.snapshot().unwrap().0
    }

    fn titles(&self, query: &str) -> Vec<String> {
        let mut titles: Vec<String> = self.lumenna.list_tasks(query).unwrap().rows.into_iter().map(|r| r.title).collect();
        titles.sort();
        titles
    }

    /// The live projects as a tree, each with its sections.
    fn projects(&self) -> Vec<String> {
        let snapshot = self.now();
        let live = |p: &&lumenna_core::model::Project| p.deleted_at.is_none() && !p.is_inbox;
        let mut lines: Vec<String> = snapshot
            .projects
            .values()
            .filter(live)
            .map(|p| {
                let parent = p.parent_id.and_then(|id| snapshot.projects.get(&id)).map_or("", |p| p.name.as_str());
                assert!(p.parent_id.is_none_or(|id| snapshot.projects[&id].deleted_at.is_none()), "what {} is inside is in the trash", p.name);
                let mut sections: Vec<&str> = snapshot.sections_of(p.id).into_iter().map(|s| s.name.as_str()).collect();
                sections.sort_unstable();
                format!("{parent}/{} {sections:?}", p.name)
            })
            .collect();
        lines.sort();
        lines
    }
}

/// Two devices that each made a project called Work and a label called home, with tasks, a
/// section of a name the other has and one of its own, a task in the trash and a project inside,
/// then heard from each other. With them, the identifiers of the projects and of the labels, the
/// older first.
fn twins() -> (Device, Device, [String; 2], [String; 2]) {
    let (phone, laptop) = (Device::new(), Device::new());
    for (device, task, inside, section) in [(&phone, "Report", "Thesis", "Later"), (&laptop, "Call", "Garden", "Ideas")] {
        let lumenna = &device.lumenna;
        lumenna.add_project("Work", None).unwrap();
        lumenna.add_project(inside, Some("Work".to_owned())).unwrap();
        for name in ["Soon", section] {
            lumenna.add_section("Work", name).unwrap();
        }
        for (what, place) in [("soon", "#Work /Soon @home"), ("own", &format!("#Work /{section}")), ("loose", "#Work"), ("inside", &format!("#{inside}"))] {
            lumenna.add_task(&format!("{task} {what} {place}")).unwrap();
        }
        let gone = lumenna.add_task(&format!("{task} gone #Work")).unwrap();
        lumenna.trash_task(&gone.affected.tasks[0]).unwrap();
    }
    phone.lumenna.recolour_project("Work", Some("red".to_owned())).unwrap();
    laptop.lumenna.recolour_label("home", Some("blue".to_owned())).unwrap();
    settle(&phone, &laptop);
    let snapshot = phone.now();
    let projects: Vec<String> = snapshot.projects.values().filter(|p| p.name == "Work").map(|p| p.id.to_string()).collect();
    let labels: Vec<String> = snapshot.labels.keys().map(ToString::to_string).collect();
    (phone, laptop, projects.try_into().unwrap(), labels.try_into().unwrap())
}

/// Syncs until neither has anything new, each reading (and so repairing) between.
fn settle(a: &Device, b: &Device) {
    for _ in 0..3 {
        sync(&a.lumenna, &b.lumenna);
        a.titles("");
        b.titles("");
    }
    assert_eq!(a.now(), b.now(), "both hold the same");
}

/// The phone keeps the first of the pair as it chooses, the laptop the second.
fn merged_each_way((phone, laptop, projects, labels): &(Device, Device, [String; 2], [String; 2])) {
    phone.lumenna.merge_projects(&projects[1], &projects[0]).unwrap();
    phone.lumenna.merge_labels(&labels[1], &labels[0]).unwrap();
    laptop.lumenna.merge_projects(&projects[0], &projects[1]).unwrap();
    laptop.lumenna.merge_labels(&labels[0], &labels[1]).unwrap();
}

const ALL: [&str; 8] = ["Call inside", "Call loose", "Call own", "Call soon", "Report inside", "Report loose", "Report own", "Report soon"];

#[test]
fn a_pair_two_devices_merge_each_way_ends_as_one_with_everything_in_it() {
    let made = twins();
    merged_each_way(&made);
    let (phone, laptop, ..) = &made;
    let one = ["/Work [\"Ideas\", \"Later\", \"Soon\"]", "Work/Garden []", "Work/Thesis []"];
    for device in [phone, laptop] {
        assert_eq!(device.projects(), one, "each alone");
    }
    settle(phone, laptop);
    for device in [phone, laptop] {
        assert_eq!(device.projects(), one);
        assert_eq!(device.titles("##Work"), ALL);
        assert_eq!(device.titles("#Work & /Soon"), ["Call soon", "Report soon"], "under the one heading of its name");
        assert_eq!(device.titles("#Work & /Later"), ["Report own"]);
        assert_eq!(device.titles("#Work & /Ideas"), ["Call own"]);
        assert_eq!(device.titles("@home"), ["Call soon", "Report soon"]);
        assert_eq!(device.titles("#Work & deleted"), ["Call gone", "Report gone"], "restored, each is where the rest went");
        let snapshot = device.now();
        assert_eq!(snapshot.project_by_name("Work").unwrap().color.as_deref(), Some("red"), "the colour one of them had");
        assert_eq!(snapshot.label_by_name("home").unwrap().color.as_deref(), Some("blue"));
    }
}

#[test]
fn undo_takes_a_whole_merge_back_on_a_device_alone_whichever_was_chosen() {
    for [from, into] in [[0, 1], [1, 0]] {
        let (phone, _laptop, projects, labels) = twins();
        let before = phone.now();
        phone.lumenna.merge_projects(&projects[from], &projects[into]).unwrap();
        phone.lumenna.merge_labels(&labels[from], &labels[into]).unwrap();
        assert_eq!(phone.titles("##Work"), ALL);
        for _ in 0..2 {
            phone.lumenna.undo().unwrap();
        }
        assert_eq!(phone.now(), before, "in one step each");
    }
}

#[test]
fn either_device_takes_back_a_merge_both_made_and_the_other_then_has_nothing_left_to_undo() {
    for first in [0, 1] {
        let made = twins();
        let (phone, laptop, projects, _) = &made;
        let before = phone.now();
        merged_each_way(&made);
        settle(phone, laptop);
        let order = if first == 0 { [phone, laptop] } else { [laptop, phone] };
        for (at, device) in order.into_iter().enumerate() {
            for _ in 0..2 {
                device.lumenna.undo().unwrap();
            }
            settle(phone, laptop);
            for device in [phone, laptop] {
                assert_eq!(device.projects(), ["/Work [\"Ideas\", \"Soon\"]", "/Work [\"Later\", \"Soon\"]", "Work/Garden []", "Work/Thesis []"]);
                let (tasks, was) = (device.now().tasks, &before.tasks);
                assert_eq!(&tasks, was, "each task is back in its own project, section and label");
                assert_eq!(device.now().labels.values().filter(|l| l.deleted_at.is_none()).count(), 2);
                assert_eq!(device.now().projects.keys().filter(|id| projects.contains(&id.to_string())).count(), 2);
            }
            if at == 1 {
                assert_eq!((phone.now().projects, phone.now().labels), (before.projects.clone(), before.labels.clone()), "looks and all");
            }
        }
    }
}
