use super::*;
use crate::machines::tests::temp_dir;
use std::cell::Cell;

struct Pc {
    notes: Notes,
    id: EndpointId,
    folder: PathBuf,
}

fn pc(name: &str) -> Pc {
    let dir = temp_dir("notes");
    let folder = dir.join("garden");
    std::fs::create_dir_all(&folder).unwrap();
    let id = identity(&dir).unwrap().public();
    Pc { notes: Notes { young: 0, ..Notes::at(dir, name.into()) }, id, folder }
}

impl Pc {
    fn docs(&self) -> PathBuf {
        self.folder.join(DOCS)
    }

    fn write(&self, path: &str, text: &str) {
        let file = self.docs().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.docs().join(path)).ok()
    }

    fn delete(&self, path: &str) {
        std::fs::remove_file(self.docs().join(path)).unwrap();
    }

    fn share(&self) -> Share {
        self.notes.shares().unwrap().remove(0)
    }

    fn look(&self) {
        self.notes.look(&self.share(), &machine_id(&self.id)).unwrap();
    }

    fn files(&self) -> Vec<String> {
        let mut all: Vec<_> = walk(&self.docs()).unwrap().unwrap_or_default().0.into_iter().map(|f| f.path).collect();
        all.sort();
        all
    }

    fn all(&self) -> Vec<(String, String)> {
        self.files().into_iter().map(|p| (p.clone(), self.read(&p).unwrap())).collect()
    }

    fn about(&self) -> Shown {
        self.notes.about().unwrap().remove(0)
    }

    fn binned(&self) -> usize {
        fn count(d: &Path) -> usize {
            std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| if e.path().is_dir() { count(&e.path()) } else { 1 }).sum()
        }
        count(&self.notes.dir.join("bin"))
    }
}

fn know(a: &Pc, b: &Pc) {
    for (x, y) in [(a, b), (b, a)] {
        let peer = Peer { id: y.id, name: y.notes.name.clone(), server: false, controls_me: true, i_control: true };
        Store::open(x.notes.base()).unwrap().put(peer).unwrap();
    }
}

fn begin(all: &[&Pc]) {
    for (i, a) in all.iter().enumerate() {
        all[i + 1..].iter().for_each(|b| know(a, b));
    }
    let members = all.iter().enumerate().map(|(i, p)| (if i == 0 { "local".into() } else { machine_id(&p.id) }, p.folder.to_string_lossy().into_owned()));
    all[0].notes.set("n:garden", "garden", members.collect()).unwrap();
}

/// `to` asks `from`, as it goes over the line.
fn fetch(to: &Pc, from: &Pc) -> Met {
    to.notes.fetch(&to.share(), &from.id, |step| carry(to, from, step))
}

fn carry(to: &Pc, from: &Pc, step: Step) -> Result<Said, String> {
    let step = serde_json::from_value(json!(step)).unwrap();
    from.notes.answer(&to.id, step).map(|said| serde_json::from_value(json!(said)).unwrap())
}

/// Each looks and asks each other one, until nothing changes.
fn settle(all: &[&Pc]) {
    for _ in 0..4 {
        for a in all {
            if a.notes.shares().unwrap().is_empty() {
                continue;
            }
            a.look();
            for b in all.iter().filter(|b| b.id != a.id) {
                let met = fetch(a, b);
                assert!(["together", "coming", "off"].contains(&met.state), "{met:?}");
            }
        }
    }
}

#[test]
fn notes_are_the_same_on_both_and_stay_so() {
    let (a, b) = (pc("Mac"), pc("Shed PC"));
    a.write("STATE.md", "one");
    a.write("specs/beds/deep.md", "two");
    a.write("empty.md", "");
    a.write("twice/a.md", "the same");
    a.write("twice/b.md", "the same");
    b.write("from-there.md", "three");
    begin(&[&a, &b]);
    settle(&[&a, &b]);
    assert_eq!(a.all(), b.all());
    assert_eq!(a.files(), ["STATE.md", "empty.md", "from-there.md", "specs/beds/deep.md", "twice/a.md", "twice/b.md"]);
    assert_eq!((a.about().notes, b.about().notes, b.about().name.as_str()), (6, 6, "garden"));

    b.write("STATE.md", "one, changed");
    settle(&[&a, &b]);
    assert_eq!(a.read("STATE.md").as_deref(), Some("one, changed"));
    // What was replaced is kept for a while.
    assert_eq!((a.binned(), a.about().both.len()), (1, 0));

    a.delete("specs/beds/deep.md");
    settle(&[&a, &b]);
    assert!(!b.docs().join("specs").exists() && b.binned() == 1);
    // Nothing more is done once they are the same.
    let seq = (a.notes.index(&a.share().id).seq, b.notes.index(&b.share().id).seq);
    settle(&[&a, &b]);
    assert_eq!(seq, (a.notes.index(&a.share().id).seq, b.notes.index(&b.share().id).seq));
}

#[test]
fn the_same_note_changed_on_two_is_there_twice() {
    let (a, b, c) = (pc("Mac"), pc("Shed: PC"), pc("Laptop"));
    a.write("plans/STATE.md", "first");
    begin(&[&a, &b, &c]);
    settle(&[&a, &b, &c]);
    a.write("plans/STATE.md", "of the Mac");
    b.write("plans/STATE.md", "of the PC!");
    set_time(&a.docs().join("plans/STATE.md"), now() - 50_000);
    set_time(&b.docs().join("plans/STATE.md"), now() - 20_000);
    settle(&[&a, &b, &c]);
    for p in [&a, &b, &c] {
        let all = p.all();
        assert_eq!(all.len(), 2, "{all:?}");
        assert_eq!(p.read("plans/STATE.md").as_deref(), Some("of the PC!"));
        let both = p.about().both;
        assert!(both.len() == 1 && both[0].starts_with("plans/STATE (also changed on Mac") && both[0].ends_with(").md"), "{both:?}");
        assert_eq!(p.read(&both[0]).as_deref(), Some("of the Mac"));
    }
    // Two that began with different notes of one name keep both too.
    let (a, b) = (pc("Mac"), pc("PC"));
    a.write("README.md", "here");
    b.write("README.md", "there");
    begin(&[&a, &b]);
    settle(&[&a, &b]);
    assert!(a.all() == b.all() && a.files().len() == 2, "{:?} {:?}", a.all(), b.all());
}

#[test]
fn a_third_one_that_hears_late_makes_no_second_version() {
    let (a, b, c) = (pc("Mac"), pc("PC"), pc("Laptop"));
    a.write("STATE.md", "1");
    begin(&[&a, &b, &c]);
    settle(&[&a, &b, &c]);
    a.write("STATE.md", "22");
    a.look();
    fetch(&c, &a);
    a.write("STATE.md", "333");
    a.look();
    fetch(&b, &a);
    // It has the one in between, and hears the last from somebody else.
    fetch(&c, &b);
    assert_eq!(c.all(), b.all());
    fetch(&b, &c);
    settle(&[&a, &b, &c]);
    assert_eq!((c.all(), c.files().len()), (a.all(), 1));
}

#[test]
fn a_change_wins_over_a_deletion() {
    let (a, b) = (pc("Mac"), pc("PC"));
    for n in ["a.md", "b.md", "c.md", "d.md", "e.md"] {
        a.write(n, "text");
    }
    begin(&[&a, &b]);
    settle(&[&a, &b]);
    a.delete("a.md");
    b.write("a.md", "still needed");
    settle(&[&a, &b]);
    assert!(a.all() == b.all() && a.read("a.md").as_deref() == Some("still needed"), "{:?}", a.all());
}

#[test]
fn many_that_vanish_wait_for_the_person() {
    let (a, b) = (pc("Mac"), pc("PC"));
    for n in 0..6 {
        a.write(&format!("{n}.md"), &n.to_string());
    }
    begin(&[&a, &b]);
    settle(&[&a, &b]);
    std::fs::remove_dir_all(a.docs()).unwrap();
    settle(&[&a, &b]);
    assert_eq!((a.about().gone.len(), b.files().len(), a.files().len()), (6, 6, 0));
    // "Bring them back."
    a.notes.decide(&a.share().id, false);
    settle(&[&a, &b]);
    assert!(a.about().gone.is_empty() && a.all() == b.all() && b.files().len() == 6);
    // "Delete them everywhere."
    for n in 0..4 {
        a.delete(&format!("{n}.md"));
    }
    settle(&[&a, &b]);
    assert_eq!((a.about().gone.len(), b.files().len()), (4, 6));
    a.notes.decide(&a.share().id, true);
    settle(&[&a, &b]);
    assert_eq!((b.files().len(), a.files().len(), b.binned()), (2, 2, 4));
}

#[test]
fn a_large_one_goes_on_where_it_stopped_and_holds_up_nothing() {
    let (a, b) = (pc("Mac"), pc("PC"));
    let large: String = (0..700_000u32).map(|n| char::from(b'a' + (n.wrapping_mul(2654435761) >> 27) as u8 % 26)).collect::<String>().repeat(5);
    a.write("a-large.csv", &large);
    a.write("z-note.md", "small");
    begin(&[&a, &b]);
    a.look();
    // Nothing is known there before the first time.
    let s = a.share();
    b.notes.heard(&machine_id(&b.id), s).unwrap();
    let asked = Cell::new(0);
    let met = b.notes.fetch(&b.share(), &a.id, |step| {
        asked.set(asked.get() + 1);
        if asked.get() > 3 { Err("the line broke".into()) } else { carry(&b, &a, step) }
    });
    assert_eq!((met.state, met.why.as_str()), ("away", "the line broke"));
    assert_eq!(b.files(), ["z-note.md"]);
    let from = Cell::new(0);
    let met = b.notes.fetch(&b.share(), &a.id, |step| {
        if let (Step::Give { wants, .. }, 0) = (&step, from.get()) {
            from.set(wants[0].from);
        }
        carry(&b, &a, step)
    });
    assert!(met.state == "together" && from.get() > 0, "{met:?} {}", from.get());
    assert!(b.read("a-large.csv") == Some(large));
    assert_eq!(std::fs::read_dir(b.notes.dir.join("parts").join(b.share().id)).unwrap().count(), 0);
}

#[test]
fn what_is_damaged_on_the_way_is_not_taken() {
    let (a, b) = (pc("Mac"), pc("PC"));
    a.write("STATE.md", "right");
    begin(&[&a, &b]);
    a.look();
    b.notes.heard(&machine_id(&b.id), a.share()).unwrap();
    b.notes.fetch(&b.share(), &a.id, |step| {
        carry(&b, &a, step).map(|said| match said {
            Said::Parts(_) => Said::Parts(vec![Some(STANDARD.encode("wrong"))]),
            said => said,
        })
    });
    assert!(b.files().is_empty() && b.about().stuck.len() == 1);
    fetch(&b, &a);
    assert!(b.read("STATE.md").as_deref() == Some("right") && b.about().stuck.is_empty());
}

#[test]
fn keys_and_the_history_stay_here() {
    let (a, b) = (pc("Mac"), pc("PC"));
    for p in [".env", "deep/server.pem", "id_ed25519", ".git/config", "x/.git/HEAD", ".DS_Store"] {
        a.write(p, "nobody else's");
    }
    a.write("looks-plain.txt", "-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n");
    a.write(".env.example", "NAME=");
    a.write("about-keys.md", "A file begins with `-----BEGIN PRIVATE KEY-----`.");
    begin(&[&a, &b]);
    settle(&[&a, &b]);
    assert_eq!(b.files(), [".env.example", "about-keys.md"]);
    assert!(!b.docs().join(".git").exists() && !b.docs().join("x").exists());
    assert_eq!(a.about().stay, [".env", "deep/server.pem", "id_ed25519", "looks-plain.txt"]);
    // One that asks for it by name gets nothing either.
    a.notes.index(&a.share().id);
    let wants = vec![Want { path: ".env".into(), hash: hex(Sha256::digest("nobody else's")), from: 0 }, Want { path: "../secret".into(), hash: "0".repeat(64), from: 0 }];
    assert!(matches!(carry(&b, &a, Step::Give { id: a.share().id, wants }), Ok(Said::Parts(p)) if p == [None, None]));
}

#[test]
fn names_that_lead_elsewhere_or_that_another_system_lacks() {
    for bad in ["", "/etc/x", "a//b", "../a", "a/../b", ".", "a\\b", "C:/x", "what?.md", "con", "NUL.txt", "a/com1.md", "ends.", "ends ", "a\nb"] {
        assert!(!may_travel(bad), "{bad}");
    }
    for good in ["README.md", "a/b/c d.md", ".hidden", "æøå.md", "console.md", "a (also).md", "common.md"] {
        assert!(may_travel(good), "{good}");
    }
    let (a, b) = (pc("Mac"), pc("PC"));
    begin(&[&a, &b]);
    a.look();
    b.notes.heard(&machine_id(&b.id), a.share()).unwrap();
    let v = Ver { hash: "0".repeat(64), size: 1, at: 1, by: "x".into(), seen: [("x".into(), 1)].into() };
    let met = b.notes.fetch(&b.share(), &a.id, |step| match step {
        Step::Look { share, .. } => Ok(Said::Have { share, epoch: "e".into(), seq: 1, notes: [("../out.md".to_string(), v.clone())].into() }),
        Step::Give { .. } => panic!("it asked for it"),
    });
    assert!(met.state == "together" && !b.folder.join("out.md").exists());
}

#[cfg(unix)]
#[test]
fn a_link_does_not_lead_out_of_the_notes() {
    let (a, b) = (pc("Mac"), pc("PC"));
    a.write("beds/plan.md", "text");
    let out = temp_dir("notes-out");
    std::fs::create_dir_all(b.docs()).unwrap();
    std::os::unix::fs::symlink(&out, b.docs().join("beds")).unwrap();
    begin(&[&a, &b]);
    settle(&[&a, &b]);
    assert!(std::fs::read_dir(&out).unwrap().next().is_none());
    assert_eq!(b.about().stuck.len(), 1);
}

#[test]
fn a_device_leaves_and_all_stop() {
    let (a, b, c) = (pc("Mac"), pc("PC"), pc("Laptop"));
    a.write("STATE.md", "1");
    begin(&[&a, &b, &c]);
    settle(&[&a, &b, &c]);
    let folder = |p: &Pc| p.folder.to_string_lossy().into_owned();
    // The Laptop is taken out on the PC.
    b.notes.set("n:garden", "garden", [("local".into(), folder(&b)), (machine_id(&a.id), folder(&a))].into()).unwrap();
    assert_eq!(fetch(&c, &b).state, "off");
    assert!(c.notes.about().unwrap().is_empty());
    b.write("STATE.md", "2");
    b.look();
    fetch(&a, &b);
    assert_eq!((a.read("STATE.md").as_deref(), c.read("STATE.md").as_deref()), (Some("2"), Some("1")));
    // It was away meanwhile and still believes the old: it is told.
    assert!(!a.share().members.contains_key(&machine_id(&c.id)));
    a.notes.set("n:garden", "garden", BTreeMap::new()).unwrap();
    assert_eq!(fetch(&b, &a).state, "off");
    assert!(b.notes.about().unwrap().is_empty() && b.read("STATE.md").is_some());
    let wants = vec![Want { path: "STATE.md".into(), hash: hex(Sha256::digest("2")), from: 0 }];
    assert!(carry(&b, &a, Step::Give { id: a.share().id, wants }).is_err());
}

#[test]
fn only_own_computers_hear_anything() {
    let (a, b, c) = (pc("Mac"), pc("PC"), pc("Somebody"));
    begin(&[&a, &b]);
    a.look();
    let step = || Step::Look { share: a.share(), epoch: String::new(), since: 0 };
    assert!(a.notes.answer(&c.id, step()).is_err());
    let peer = Peer { id: c.id, name: "server".into(), server: true, controls_me: false, i_control: true };
    Store::open(a.notes.base()).unwrap().put(peer).unwrap();
    assert!(a.notes.answer(&c.id, step()).is_err());
    assert!(a.notes.answer(&b.id, step()).is_ok());
}

#[test]
fn what_this_device_knew_can_be_lost() {
    let (a, b) = (pc("Mac"), pc("PC"));
    a.write("STATE.md", "1");
    a.write("PLAN.md", "1");
    begin(&[&a, &b]);
    settle(&[&a, &b]);
    a.write("STATE.md", "changed, and nobody has heard of it");
    std::fs::write(a.notes.dir.join(format!("{}.json", a.share().id)), "{").unwrap();
    lock(&a.notes.all).clear();
    lock(&a.notes.from).clear();
    settle(&[&a, &b]);
    assert!(a.all() == b.all() && a.read("PLAN.md").as_deref() == Some("1"));
    assert!(a.all().iter().any(|(_, t)| t.starts_with("changed")), "{:?}", a.all());
}

#[test]
fn the_same_history_with_something_else_in_it_is_both() {
    let v = |hash: &str, at| Ver { hash: hash.into(), size: 1, at, by: "x".into(), seen: [("a".to_string(), 5)].into() };
    assert_eq!(plan(Some(&v("aa", 1)), &v("aa", 1), "b"), Plan::Nothing);
    assert_eq!(plan(Some(&v("aa", 2)), &v("bb", 1), "b"), Plan::Nothing, "the other side puts its own aside");
    assert_eq!(plan(Some(&v("bb", 1)), &v("aa", 2), "b"), Plan::Both(v("aa", 2)));
}

#[test]
fn notes_in_the_repository_of_the_project_are_left_to_it() {
    let a = pc("Mac");
    let git = |dir: &Path, args: &[&str]| assert!(crate::parcel::git(dir).args(args).output().unwrap().status.success());
    a.write("STATE.md", "1");
    git(&a.folder, &["init", "-q"]);
    assert_eq!(carried(&a.folder), Carried::No);
    git(&a.folder, &["add", "."]);
    assert_eq!(carried(&a.folder), Carried::Project);
    assert!(a.notes.fit_for(&a.folder).is_err());
    let b = pc("PC");
    b.write("STATE.md", "1");
    git(&b.docs(), &["init", "-q"]);
    assert_eq!(carried(&b.folder), Carried::No);
    git(&b.docs(), &["remote", "add", "origin", "https://example.com/a.git"]);
    assert_eq!(carried(&b.folder), Carried::Own);
}
