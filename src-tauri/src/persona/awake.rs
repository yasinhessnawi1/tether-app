//! One that is awake: how it starts and ends, what it says through the door, and what the tab shows
//! of it. Nothing here starts one by itself.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
#[cfg(unix)]
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

use super::budget::{Meter, Used};
use super::overview::Sources;
use super::tab::{self, Account};
#[cfg(unix)]
use super::talk::Do;
use super::talk::{self, By, End};
use super::speak::Event;
use super::which;
#[cfg(unix)]
use super::which::{Pick, Room};
use super::{lock, Id, Means, Personas, ProjectId};
use crate::limits;
use crate::pty::{self, Doing, OnEvent};
use crate::shelf;

/// So long nothing has to be said about what it does.
const SILENT: Duration = Duration::from_secs(8);
/// So long after its first prompt its tools may take.
const TOOLS_WITHIN: Duration = Duration::from_secs(10);
/// One that says nothing of itself for so long on another account stands at a question there.
const MUTE: Duration = Duration::from_secs(30);
/// So often it is looked whether an account has room again before anybody said so.
#[cfg(unix)]
const LOOK_AGAIN: Duration = Duration::from_secs(10);

#[cfg_attr(windows, allow(dead_code))]
pub struct Awake {
    /// Its hidden terminal.
    pub(super) tab: String,
    /// Its Claude. Only what runs under it gets an answer at the door.
    pub(super) pid: u32,
    /// The id of its talk for Claude.
    session: String,
    dir: PathBuf,
    /// The account it thinks on.
    on: Account,
    with: With,
    /// Claude still has the last talk.
    goes_on: bool,
    meter: Meter,
    since: Instant,
    /// When it stood at its prompt for the first time.
    at_prompt: Option<Instant>,
    /// Claude has asked for its tools.
    tools: bool,
    /// Letters went to it before it said what it does. They may stand at its prompt.
    typed: bool,
    usd: Option<f64>,
    tokens: Option<u64>,
    /// The door and the lock. They go with it, in this order.
    _held: Box<dyn std::any::Any + Send>,
}

/// What the person had chosen when it was started.
#[derive(Clone, Default, PartialEq)]
#[cfg_attr(windows, allow(dead_code))]
struct With {
    /// Those with a tick.
    accounts: Vec<String>,
    /// The sum of its instructions, which hold its name.
    sum: String,
    model: String,
    effort: String,
    open: Vec<ProjectId>,
}

/// Words that wait until an account has room.
#[cfg_attr(windows, allow(dead_code))]
pub struct Waiting {
    /// A later one takes the place of this one.
    n: u64,
    dir: PathBuf,
    /// Then it is tried again.
    at: u64,
    /// Until when, for the tab.
    words: String,
}

/// An account on which Claude asks the person something first.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Asking {
    pub name: String,
    pub config_dir: String,
}

/// For the tab.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub state: &'static str,
    /// Words wait, or an answer is under way.
    pub busy: bool,
    /// Its terminal, also after it ended by itself: the last words may say why.
    pub tab: Option<String>,
    /// Of this talk, by list price.
    pub usd: Option<f64>,
    pub tokens: Option<u64>,
    /// The name of the account it thinks on.
    pub account: Option<String>,
    /// All its accounts are full: until when. Then it goes on by itself.
    pub waits: Option<String>,
    pub asks: Vec<Asking>,
    /// Who is awake, of all of them.
    pub awake: Vec<Id>,
}

/// `age`: since it was started. `prompt`: since it first stood at its prompt.
fn word(doing: Option<Doing>, tools: bool, age: Duration, prompt: Option<Duration>) -> &'static str {
    match doing {
        Some(Doing::Ended) => "asleep",
        Some(Doing::Asks) => "asks",
        // Claude asks for the tools after every question of its own at the start. So it stands at one
        // that says nothing of itself, or the computer is slow.
        None if !tools && age >= SILENT => "slow",
        // Its tools are there, and it does not say whether it can be written to.
        None if age >= MUTE => "slow",
        None => "starts",
        Some(_) if !tools => if prompt.is_some_and(|p| p >= TOOLS_WITHIN) { "noTools" } else { "starts" },
        Some(Doing::Works) => "works",
        Some(Doing::Rests | Doing::Failed) => "ready",
    }
}

/// A talk that Claude can take up again has a transcript in its account.
pub(super) fn transcript(account: &str, session: &str) -> Option<PathBuf> {
    let file = Some(format!("{session}.jsonl")).filter(|_| crate::sessions::is_uuid(session))?;
    let projects = std::fs::read_dir(Path::new(account).join("projects")).into_iter().flatten().flatten();
    projects.into_iter().map(|p| p.path().join(&file)).find(|p| std::fs::metadata(p).is_ok_and(|m| m.len() > 0))
}

/// Whether Claude can take it up on this account: its transcript is there, or is shared with it, as for
/// any session that goes on under another account.
#[cfg(unix)]
fn reaches(from: &str, to: &str, session: &str) -> bool {
    match transcript(from, session) {
        Some(at) if from != to => crate::switch::switch_account_impl(crate::desk::HERE, &at.to_string_lossy(), to).inspect_err(|e| eprintln!("the talk begins anew on another account: {e}")).is_ok(),
        _ => transcript(to, session).is_some(),
    }
}

/// An account without a tick has this conversation, and would get what is said from now on: all of them
/// share one transcript. `been`: where it has been.
#[cfg(unix)]
fn strays(session: &str, been: &[String], all: &[Account], ticked: &[String]) -> bool {
    let without = |dir: &String| !ticked.contains(dir);
    been.iter().any(without) || all.iter().any(|a| without(&a.config_dir) && transcript(&a.config_dir, session).is_some())
}

/// Claude says that its account is signed out.
fn signed_out(error: &str) -> bool {
    matches!(error, "authentication_failed" | "oauth_org_not_allowed")
}

impl Personas {
    /// `exe`: this program. `look`: everything an overview is made of.
    pub fn set_up(&self, exe: String, look: impl Fn() -> Sources + Send + Sync + 'static) {
        let _ = self.0.means.set(Means { exe, look: Box::new(look) });
    }

    /// The accounts of this computer as they are now.
    pub(super) fn know(&self, accounts: &[Account]) {
        let had = std::mem::replace(&mut *lock(&self.0.known), accounts.to_vec());
        let was_out = |a: &&Account| a.logged_in && had.iter().any(|h| h.config_dir == a.config_dir && !h.logged_in);
        // Somebody has logged in to them again.
        for a in accounts.iter().filter(was_out) {
            lock(&self.0.marks).out.remove(&a.config_dir);
        }
    }

    /// The person has saved the settings.
    pub(super) fn saved(&self) {
        lock(&self.0.marks).saved();
    }

    /// The person wants something of it.
    pub(super) fn wanted(&self, awake: bool) {
        lock(&self.0.marks).anew(awake, shelf::now());
    }

    /// Only at a click or a word of the person. When it is awake already this does nothing.
    pub fn start(&self, id: &Id, dir: &Path, accounts: &[Account], cols: u16, rows: u16) -> Result<(), String> {
        self.wanted(false);
        self.start_after(self.0.ends.load(Ordering::SeqCst), id, dir, accounts, cols, rows)
    }

    #[cfg(windows)]
    pub(super) fn start_after(&self, _: u64, _: &Id, dir: &Path, accounts: &[Account], _: u16, _: u16) -> Result<(), String> {
        tab::may_start(dir, &self.bounds(dir)?, accounts).map(drop)
    }

    /// `ends`: how often something was ended when the person asked for this. One end more, and it
    /// does not start.
    #[cfg(unix)]
    pub(super) fn start_after(&self, ends: u64, id: &Id, dir: &Path, accounts: &[Account], cols: u16, rows: u16) -> Result<(), String> {
        let _one = lock(&self.0.starting);
        self.know(accounts);
        while !self.start_once(ends, id, dir, accounts, cols, rows)? {}
        Ok(())
    }

    #[cfg(unix)]
    fn with(&self, id: &Id, dir: &Path, b: &super::bounds::Bounds) -> Result<With, String> {
        let instructions = self.instructions(id, dir, b)?.1;
        Ok(With { accounts: b.accounts.clone(), sum: super::accepted::sha(instructions.as_bytes()), model: b.model.clone(), effort: b.effort.clone(), open: self.open(id, dir)?.1 })
    }

    /// What is known now of these accounts.
    #[cfg(unix)]
    fn rooms(&self, accounts: &[&Account]) -> Vec<Room> {
        let now = shelf::now();
        let windows: Vec<_> = accounts.iter().map(|a| limits::known(&a.config_dir, a.env.is_none())).collect();
        let marks = lock(&self.0.marks);
        accounts.iter().zip(&windows).map(|(a, w)| marks.room(a, w, now)).collect()
    }

    /// Where the next turn would go out, when the talk is `here`.
    #[cfg(unix)]
    fn choice(&self, dir: &Path, here: Option<&str>) -> Result<(Vec<Room>, Pick), String> {
        let known = lock(&self.0.known).clone();
        let rooms = self.rooms(&tab::may_start(dir, &self.bounds(dir)?, &known)?);
        let pick = which::pick(&rooms, here);
        Ok((rooms, pick))
    }

    /// The account on which it talked last.
    #[cfg(unix)]
    fn was_on(&self, id: &Id, dir: &Path) -> Option<String> {
        self.talk(id, dir, |t| t.was_on().map(str::to_string)).ok()?.0
    }

    /// What is said in the talk when it starts on `to`, and it talked on `was` last. `anew`: it should
    /// have gone on there and could not.
    #[cfg(unix)]
    #[allow(clippy::too_many_arguments)]
    fn say_where(&self, id: &Id, dir: &Path, accounts: &[Account], rooms: &[Room], to: usize, was: Option<&str>, anew: bool) {
        let Some(was) = was else { return };
        let mut new = Vec::new();
        for (account, said) in &mut lock(&self.0.marks).asks {
            if !std::mem::replace(said, true) {
                new.extend(rooms.iter().find(|r| r.dir == *account).map(|r| r.name.clone()));
            }
        }
        let new: Vec<&str> = new.iter().map(String::as_str).collect();
        let text = if rooms[to].dir != was {
            let name = accounts.iter().find(|a| a.config_dir == was).map_or("the account before", |a| a.name.as_str());
            which::moved(rooms, to, (was, name)) + if anew { which::ANEW } else { "" }
        } else if !new.is_empty() {
            which::stays(&rooms[to].name, &new)
        } else {
            return;
        };
        let _ = self.tells(id, dir, |t| t.moves(&rooms[to].dir, text));
    }

    /// False: the person has chosen something else meanwhile. Under `starting`.
    #[cfg(unix)]
    fn start_once(&self, ends: u64, id: &Id, dir: &Path, accounts: &[Account], cols: u16, rows: u16) -> Result<bool, String> {
        use super::{door, start, who, KIND};
        use crate::types::PtySpec;

        self.stands(id, dir)?;
        let bounds = self.bounds(dir)?;
        let ticked = tab::may_start(dir, &bounds, accounts)?;
        let with = self.with(id, dir, &bounds)?;
        let (name, instructions) = self.instructions(id, dir, &bounds)?;
        let exe = self.0.means.get().ok_or("Tether is not ready yet.")?.exe.clone();
        if lock(&self.0.awake).contains_key(id) {
            return Ok(true);
        }
        let rooms = self.rooms(&ticked);
        let was = self.was_on(id, dir);
        // A long talk may have to go into it first, and its hook does not wait for that long.
        self.remember(id, dir);
        let wanted = lock(&self.0.marks).wanted.clone();
        // Where the person wants to answer something it goes also when others have more room.
        let there = wanted.and_then(|w| rooms.iter().position(|r| r.dir == w && r.takes()));
        let to = match there.map_or_else(|| which::pick(&rooms, was.as_deref()), Pick::On) {
            Pick::On(i) => i,
            Pick::Until(i) => {
                self.talk(id, dir, |t| t.keeps(&with.accounts, &with.sum, &with.open, shelf::now()))?;
                return self.wait(ends, id, dir, &rooms, i).map(|()| true);
            }
            Pick::Nobody => return Err(which::none(&rooms)),
        };
        let account = ticked[to];
        start::claude_is_new_enough(account.env.as_deref())?;
        let home = dir.join("home");
        start::empty_home(&home)?;
        self.makes_way(id, dir)?;
        let held = start::only_here(dir)?;
        let file = dir.join(format!("instructions-{}.txt", id.file()));
        super::write_private(&file, instructions.as_bytes())?;

        // The last talk goes on when that is worth it, else a new one begins.
        let sum = with.sum.clone();
        let (last, _) = self.talk(id, dir, |t| t.goes_on(&with.accounts, &sum, &with.open, shelf::now()).cloned())?;
        let last = last.filter(|l| !strays(&l.session, &l.been, accounts, &with.accounts));
        let could = last.is_some();
        let last = last.filter(|l| reaches(&l.account, &account.config_dir, &l.session));
        let goes_on = last.is_some();
        let meter = Meter::new(goes_on, last.as_ref().and_then(|l| l.usd));
        let session = last.map_or_else(who::uuid, |l| l.session);
        let inside = || (Arc::downgrade(&self.0), id.clone(), session.clone());
        let door = {
            let ((one, who, talk), (inner, whose, this)) = (inside(), inside());
            let may = move |pid: u32| {
                let Some(inner) = one.upgrade() else { return false };
                // Held through the start: who comes early waits here until it is known who is who.
                let claude = lock(&inner.awake).get(&who).filter(|a| a.session == talk).map(|a| a.pid);
                claude.is_some_and(|c| crate::remote::descends_from(pid, &[c].into()))
            };
            let answer = move |what: &Value| match inner.upgrade() {
                Some(inner) => Personas(inner).heard(&whose, &this, what),
                None => Err("Tether ends.".into()),
            };
            door::open(dir, may, answer)?
        };
        let sock = door::path_in(dir).to_string_lossy().into_owned();
        let spec = PtySpec {
            machine: crate::desk::HERE.into(),
            kind: KIND.into(),
            cwd: home.to_string_lossy().into_owned(),
            env_config_dir: account.env.clone(),
            args: Some(start::argv(!goes_on, &session, &name, &bounds, &exe, &sock, &file.to_string_lossy())),
            by: None,
            cols,
            rows,
        };
        let watched;
        {
            // Whoever ends it waits for this, or has raised the count before.
            let mut awake = lock(&self.0.awake);
            if self.0.ends.load(Ordering::SeqCst) != ends {
                return Err("It was switched off meanwhile.".into());
            }
            if self.bounds(dir).and_then(|b| self.with(id, dir, &b)).ok().as_ref() != Some(&with) {
                return Ok(false);
            }
            let tab = self.0.hidden.open_unseen(spec, String::new())?;
            let Some(pid) = self.0.hidden.pid(&tab) else {
                let _ = self.0.hidden.kill(&tab);
                return Err("It ended at once.".into());
            };
            watched = tab.clone();
            let one = Awake {
                tab,
                pid,
                session: session.clone(),
                dir: dir.into(),
                on: account.clone(),
                with: with.clone(),
                goes_on,
                meter,
                since: Instant::now(),
                at_prompt: None,
                tools: false,
                typed: false,
                usd: None,
                tokens: None,
                _held: Box::new((door, held)),
            };
            self.say_where(id, dir, accounts, &rooms, to, was.as_deref(), could && !goes_on);
            // Its first hook waits at the door until `awake` is free.
            let _ = self.tells(id, dir, |t| {
                t.begin(&session, &account.config_dir, &sum, goes_on, shelf::now());
                t.sees(&with.open, shelf::now());
            });
            awake.insert(id.clone(), one);
        }
        lock(&self.0.waiting).remove(id);
        // The terminal of the last one.
        if let Some(old) = lock(&self.0.gone).remove(id) {
            let _ = self.0.hidden.kill(&old);
        }
        self.tell(id, Event::State);
        self.watch(id.clone(), watched).map(|()| true)
    }

    /// After the person has changed something. One that runs with another choice ends, and starts anew
    /// with the next message: else it would go on where they do not want it any more.
    #[cfg(unix)]
    pub(super) fn fits(&self, id: &Id, dir: &Path) {
        if let Ok(b) = self.bounds(dir) {
            lock(&self.0.marks).ticked(&b.accounts);
        }
        // Words that wait for an account may have one now.
        if let Some(w) = lock(&self.0.waiting).get_mut(id) {
            w.at = 0;
        }
        let known = lock(&self.0.known).clone();
        let ended = {
            let mut awake = lock(&self.0.awake);
            let Some(a) = awake.get_mut(id).filter(|a| a.dir == *dir) else { return };
            if let Ok(now) = self.bounds(dir).and_then(|b| self.with(id, dir, &b)) {
                let as_it = |w: &With| With { open: Vec::new(), accounts: Vec::new(), ..w.clone() };
                let been = self.talk(id, dir, |t| t.been(&a.session)).map(|(b, _)| b).unwrap_or_default();
                let stays = now.accounts.contains(&a.on.config_dir) && !strays(&a.session, &been, &known, &now.accounts);
                let same = stays && as_it(&now) == as_it(&a.with);
                // One more project may be open to it at once. One less, and it has seen too much.
                if same && a.with.open.iter().all(|p| now.open.contains(p)) {
                    if now.open.len() > a.with.open.len() {
                        let _ = self.tells(id, dir, |t| t.sees(&now.open, shelf::now()));
                    }
                    a.with = now;
                    return;
                }
            }
            self.0.ends.fetch_add(1, Ordering::SeqCst);
            let _ = self.0.hidden.kill(&a.tab);
            awake.remove(id)
        };
        self.has_ended(id, ended, By::Settings);
    }

    #[cfg(windows)]
    pub(super) fn fits(&self, _: &Id, _: &Path) {}

    /// At a click: ends it when it is awake and starts it anew. Words that wait go on waiting.
    pub fn again(&self, id: &Id, dir: &Path, accounts: &[Account], cols: u16, rows: u16) -> Result<(), String> {
        let ends = self.take_down(id, By::Tether);
        self.start_after(ends, id, dir, accounts, cols, rows).inspect_err(|why| {
            let _ = self.tells(id, dir, |t| t.hold_all(End::Failed { why: why.clone() }));
        })
    }

    /// At a click: goes to this account, on which Claude asks the person something first.
    #[allow(clippy::too_many_arguments)]
    pub fn answer(&self, id: &Id, dir: &Path, accounts: &[Account], account: &str, cols: u16, rows: u16) -> Result<(), String> {
        if !self.bounds(dir)?.accounts.iter().any(|a| a == account) {
            return Err("This account has no tick.".into());
        }
        if self.talk(id, dir, |t| t.answers())?.0.is_some() {
            return Err("It answers now. Wait until it is done, or stop it first.".into());
        }
        #[cfg(unix)]
        {
            self.know(accounts);
            self.wanted(false);
            let here: Vec<&Account> = accounts.iter().filter(|a| a.config_dir == account).collect();
            let room = self.rooms(&here);
            match room.first() {
                None => return Err("This account is not here any more.".into()),
                Some(r) if r.signed_out => return Err(which::nobody([r.name.as_str()].into_iter())),
                Some(r) if !r.takes() => return Err(which::full(&room, 0)),
                _ => {}
            }
        }
        let ends = self.take_down(id, By::Tether);
        {
            let mut marks = lock(&self.0.marks);
            marks.asks.remove(account);
            marks.wanted = Some(account.into());
        }
        let _ = self.tells(id, dir, |t| t.carries());
        self.start_after(ends, id, dir, accounts, cols, rows).inspect_err(|why| {
            lock(&self.0.marks).wanted = None;
            let _ = self.tells(id, dir, |t| t.hold_all(End::Failed { why: why.clone() }));
        })
    }

    // ------------------------------------------------------------ from one account to the next

    /// Before a message goes out: whether it belongs on another account.
    #[cfg(unix)]
    fn leaves(&self, id: &Id, dir: &Path, on: &str, n: u64) -> bool {
        // A note that Tether asks for is no reason to go anywhere.
        let theirs = self.talk(id, dir, |t| t.get(n).is_some_and(|e| e.speaker == talk::Speaker::Owner));
        theirs.is_ok_and(|(t, _)| t)
            && match self.choice(dir, Some(on)) {
                Ok((rooms, Pick::On(i))) => rooms[i].dir != on,
                Ok((_, Pick::Until(_))) => true,
                _ => false,
            }
    }

    /// Claude asks something before the first word on this account. True: another one takes the talk
    /// meanwhile. What it asks is never answered here, and never hidden: the talk says it.
    #[cfg(unix)]
    fn passes(&self, id: &Id, dir: &Path, on: &str) -> bool {
        let Some(was) = self.was_on(id, dir).filter(|w| w != on) else { return false };
        {
            let mut marks = lock(&self.0.marks);
            if marks.wanted.as_deref() == Some(on) {
                return false;
            }
            marks.asks.entry(on.into()).or_insert(false);
        }
        matches!(self.choice(dir, Some(&was)), Ok((rooms, Pick::On(i))) if !rooms[i].asks)
    }

    /// All accounts are full. The words go on waiting, and go out by themselves at the first room.
    #[cfg(unix)]
    fn wait(&self, ends: u64, id: &Id, dir: &Path, rooms: &[Room], first: usize) -> Result<(), String> {
        static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let words = which::full(rooms, first);
        if !self.talk(id, dir, |t| t.waits())?.0 {
            return Err(words);
        }
        let n = COUNT.fetch_add(1, Ordering::SeqCst);
        let at = rooms[first].full.map_or(0, |f| f.at);
        lock(&self.0.waiting).insert(id.clone(), Waiting { n, dir: dir.into(), at, words });
        self.tell(id, Event::State);
        let (inner, id) = (Arc::downgrade(&self.0), id.clone());
        let started = std::thread::Builder::new().name("persona-wait".into()).spawn(move || {
            let mut looked = Instant::now();
            loop {
                std::thread::sleep(Duration::from_millis(500));
                let Some(inner) = inner.upgrade() else { return };
                if !Personas(inner).still_waits(&id, n, ends, &mut looked) {
                    return;
                }
            }
        });
        started.map(drop).map_err(|e| e.to_string())
    }

    /// False: this wait is over.
    #[cfg(unix)]
    fn still_waits(&self, id: &Id, n: u64, ends: u64, looked: &mut Instant) -> bool {
        let Some((dir, at)) = lock(&self.0.waiting).get(id).filter(|w| w.n == n).map(|w| (w.dir.clone(), w.at)) else { return false };
        if !super::is_on(&dir) {
            self.waits_no_more(id, Some("It was switched off before this was sent."));
            return false;
        }
        match self.talk(id, &dir, |t| t.waits()) {
            Ok((true, _)) => {}
            Ok(_) => {
                self.waits_no_more(id, None);
                return false;
            }
            // Nobody can say it now, so they are not given up.
            Err(_) => return true,
        }
        if shelf::now() < at && looked.elapsed() < LOOK_AGAIN {
            return true;
        }
        // An answer of another one is not cut off for them.
        if self.another_is_busy(id) {
            return true;
        }
        *looked = Instant::now();
        if let Ok((rooms, Pick::Until(i))) = self.choice(&dir, self.was_on(id, &dir).as_deref()) {
            let (at, words) = (rooms[i].full.map_or(0, |f| f.at), which::full(&rooms, i));
            if let Some(w) = lock(&self.0.waiting).get_mut(id).filter(|w| w.n == n) {
                (w.at, w.words) = (at, words);
            }
            return true;
        }
        let known = lock(&self.0.known).clone();
        if let Err(why) = self.start_after(ends, id, &dir, &known, 100, 30) {
            // Whoever ended this wait has said what becomes of the words.
            if lock(&self.0.waiting).get(id).is_some_and(|w| w.n == n) {
                self.waits_no_more(id, Some(&why));
            }
        }
        false
    }

    /// `why`: the words are held, and say this. None: they stay as they are.
    fn waits_no_more(&self, id: &Id, why: Option<&str>) {
        let Some(w) = lock(&self.0.waiting).remove(id) else { return };
        let _ = self.tells(id, &w.dir, |t| match why {
            Some(why) => t.hold_all(End::Failed { why: why.into() }),
            None => t.lets_go(),
        });
        self.tell(id, Event::State);
    }

    /// Looks after it until it ends: what waits goes out in its turn, and what has been quiet for long
    /// ends. One process is watched by one of these, known by its terminal: a talk that goes on has the
    /// same id in the next one.
    #[cfg(unix)]
    fn watch(&self, id: Id, tab: String) -> Result<(), String> {
        let (inner, one) = (Arc::downgrade(&self.0), id.clone());
        let mut n = 0_u32;
        let started = std::thread::Builder::new().name("persona-watch".into()).spawn(move || loop {
            std::thread::sleep(Duration::from_millis(200));
            let Some(inner) = inner.upgrade() else { return };
            n = n.wrapping_add(1);
            if !Personas(inner).look_after(&id, &tab, n.is_multiple_of(5)) {
                return;
            }
        });
        started.map(drop).map_err(|e| {
            self.end(&one);
            e.to_string()
        })
    }

    /// False: it has ended. `switch`: the switch is looked at too.
    #[cfg(unix)]
    fn look_after(&self, id: &Id, tab: &str, switch: bool) -> bool {
        let (session, dir, doing, tools, on, ready, asks) = {
            let mut awake = lock(&self.0.awake);
            let Some(a) = awake.get_mut(id).filter(|a| a.tab == tab) else { return false };
            if !self.0.hidden.live_here().contains(&a.tab) {
                let ended = awake.remove(id);
                // Under the lock, so that the next start clears it away.
                lock(&self.0.gone).insert(id.clone(), tab.into());
                drop(awake);
                self.has_ended(id, ended, By::Itself);
                return false;
            }
            let doing = self.0.hidden.doing(&a.tab);
            let first = a.at_prompt.is_none();
            let asks = first && !a.tools && (doing == Some(Doing::Asks) || (doing.is_none() && a.since.elapsed() >= MUTE));
            if matches!(doing, Some(Doing::Rests | Doing::Failed)) {
                a.at_prompt.get_or_insert_with(Instant::now);
                if std::mem::take(&mut a.typed) {
                    // Ctrl+U takes them away, or they would go out with the next message.
                    let _ = self.0.hidden.write(&a.tab, b"\x15");
                }
            }
            (a.session.clone(), a.dir.clone(), doing, a.tools, a.on.config_dir.clone(), first && a.at_prompt.is_some(), asks)
        };
        if ready {
            let mut marks = lock(&self.0.marks);
            marks.asks.remove(&on);
            marks.wanted = None;
        }
        // Somebody may have switched it off without this tab.
        if switch && !super::is_on(&dir) {
            self.end(id);
            return false;
        }
        // Each second: another one may have room by now.
        if asks && switch && self.passes(id, &dir, &on) {
            self.end_and_go_on(id, tab, true);
            return false;
        }
        let Ok(((), mut todo)) = self.talk(id, &dir, |t| t.tick(&session, shelf::now(), doing, tools)) else { return true };
        while let Some(d) = todo.pop() {
            match d {
                Do::Hand { n, .. } if self.leaves(id, &dir, &on, n) => {
                    let _ = self.tells(id, &dir, |t| {
                        t.handed(n, Err("It goes out on another account.".into()), shelf::now());
                        t.carries();
                    });
                    self.end_and_go_on(id, tab, false);
                    return false;
                }
                Do::Hand { n, text } => {
                    let went = self.0.hidden.hand(tab, &text);
                    if let Ok(((), more)) = self.tells(id, &dir, |t| t.handed(n, went, shelf::now())) {
                        todo.extend(more);
                    }
                }
                // When it does not work any more there is nothing to stop. Its end is heard, or the time runs out.
                Do::Escape => drop(self.0.hidden.escape(tab)),
                Do::Late => {
                    self.gives_up(id, &dir, tab, Some(on.as_str()).filter(|_| asks));
                    return false;
                }
                Do::End => {
                    self.end_and_go_on(id, tab, false);
                    return false;
                }
                _ => {}
            }
        }
        true
    }

    /// Words wait, and it was not ready for long. `asks`: Claude asks something on this account, and nobody
    /// has answered. Then they go on waiting for another one, without a process, and are held only when
    /// there is none to wait for.
    #[cfg(unix)]
    fn gives_up(&self, id: &Id, dir: &Path, tab: &str, asks: Option<&str>) {
        if let Some(on) = asks {
            let mut marks = lock(&self.0.marks);
            marks.asks.entry(on.into()).or_insert(false);
            marks.alone.insert(on.into());
        } else {
            let _ = self.tells(id, dir, |t| t.hold_all(End::Failed { why: talk::NOT_READY.into() }));
        }
        self.end_and_go_on(id, tab, false);
    }

    /// Ends the process. When words wait, or `anyway`, the talk goes on in a new one.
    #[cfg(unix)]
    fn end_and_go_on(&self, id: &Id, tab: &str, anyway: bool) {
        let (ended, ends) = {
            let mut awake = lock(&self.0.awake);
            if awake.get(id).is_none_or(|a| a.tab != tab) {
                return;
            }
            let ends = self.0.ends.fetch_add(1, Ordering::SeqCst) + 1;
            let _ = self.0.hidden.kill(tab);
            (awake.remove(id), ends)
        };
        let Some(a) = ended else { return };
        lock(&self.0.marks).ended(&a.on.config_dir, a.at_prompt.is_some());
        let (dir, session) = (a.dir.clone(), a.session.clone());
        let waits = self.tells(id, &dir, |t| {
            t.ended(&session, By::Tether, shelf::now());
            t.waits()
        });
        // Its door and its lock, for the next one.
        drop(a);
        self.tell(id, Event::State);
        if anyway || waits.is_ok_and(|(w, _)| w) {
            let accounts = lock(&self.0.known).clone();
            if let Err(why) = self.start_after(ends, id, &dir, &accounts, 100, 30) {
                let _ = self.tells(id, &dir, |t| t.hold_all(End::Failed { why }));
            }
        }
    }

    /// Ends it, also in the middle of its start. The talk so far stays in Claude's own files.
    pub fn end(&self, id: &Id) {
        self.take_down(id, By::Person);
    }

    /// Gives the count of the ends with this one.
    fn take_down(&self, id: &Id, by: By) -> u64 {
        let (ended, ends) = {
            let mut awake = lock(&self.0.awake);
            let ends = self.0.ends.fetch_add(1, Ordering::SeqCst) + 1;
            let ended = awake.remove(id);
            for tab in ended.as_ref().map(|a| a.tab.clone()).into_iter().chain(lock(&self.0.gone).remove(id)) {
                let _ = self.0.hidden.kill(&tab);
            }
            (ended, ends)
        };
        self.waits_no_more(id, Some("It was put to sleep before this was sent.").filter(|_| by == By::Person));
        self.has_ended(id, ended, by);
        lock(&self.0.marks).wanted = None;
        ends
    }

    pub(super) fn has_ended(&self, id: &Id, ended: Option<Awake>, by: By) {
        if let Some(a) = ended {
            lock(&self.0.marks).ended(&a.on.config_dir, a.at_prompt.is_some());
            let _ = self.tells(id, &a.dir, |t| t.ended(&a.session, by, shelf::now()));
            // Its door and its lock too, before the page asks.
            drop(a);
            self.tell(id, Event::State);
        }
    }

    /// Tether ends, and whoever is awake with it. They are never handed to the next Tether, and none
    /// comes back by itself; what was under way can be sent again there.
    pub fn end_all(&self) {
        self.end_each(By::Quit);
    }

    pub(super) fn end_each(&self, by: By) {
        let all = {
            let mut awake = lock(&self.0.awake);
            self.0.ends.fetch_add(1, Ordering::SeqCst);
            self.0.hidden.kill_all();
            lock(&self.0.gone).clear();
            std::mem::take(&mut *awake)
        };
        for (id, a) in all {
            self.has_ended(&id, Some(a), by);
        }
        let waiting: Vec<Id> = lock(&self.0.waiting).keys().cloned().collect();
        for id in waiting {
            self.waits_no_more(&id, Some(if by == By::Quit { talk::NOT_SENT } else { "It was switched off before this was sent." }));
        }
    }

    pub fn state(&self, id: &Id) -> State {
        let busy = self.busy(id);
        let waits = lock(&self.0.waiting).get(id).map(|w| w.words.clone());
        let mut asks = self.asking();
        let awake = lock(&self.0.awake);
        let who: Vec<Id> = awake.keys().cloned().collect();
        let Some(a) = awake.get(id) else {
            return State { state: "asleep", busy, tab: lock(&self.0.gone).get(id).cloned(), waits, asks, awake: who, ..State::default() };
        };
        asks.retain(|x| x.config_dir != a.on.config_dir);
        let doing = if self.0.hidden.live_here().contains(&a.tab) { self.0.hidden.doing(&a.tab) } else { Some(Doing::Ended) };
        let state = word(doing, a.tools, a.since.elapsed(), a.at_prompt.map(|t| t.elapsed()));
        State { state, busy, tab: Some(a.tab.clone()), usd: a.usd, tokens: a.tokens, account: Some(a.on.name.clone()), waits: None, asks, awake: who }
    }

    /// Where the person can answer something before it is needed.
    fn asking(&self) -> Vec<Asking> {
        let known = lock(&self.0.known).clone();
        let marks = lock(&self.0.marks);
        known.into_iter().filter(|a| marks.asks.contains_key(&a.config_dir)).map(|a| Asking { name: a.name, config_dir: a.config_dir }).collect()
    }

    // ------------------------------------------------------------ its terminal

    /// Shows its terminal in the page. The page that had it before gets nothing more.
    pub fn attach(&self, id: &Id, on_event: OnEvent) -> Result<String, String> {
        let tab = self.state(id).tab.ok_or("It is asleep.")?;
        self.0.hidden.attach(&tab, on_event)?;
        Ok(tab)
    }

    /// Keys of the person. They pass only while Claude itself asks something, such as whether it may
    /// trust its folder: words in a talk would arrive without anybody knowing whose they are. What
    /// the terminal itself answers always passes.
    pub fn type_in(&self, id: &Id, bytes: &[u8]) -> Result<(), String> {
        let (tab, dir) = lock(&self.0.awake).get(id).map(|a| (a.tab.clone(), a.dir.clone())).ok_or("It is asleep.")?;
        if !pty::keys(bytes).is_empty() {
            if !matches!(self.0.hidden.doing(&tab), None | Some(Doing::Asks)) {
                return Err("Here you can only answer what Claude itself asks.".into());
            }
            // Before they arrive: at a no it ends at once.
            let _ = self.tells(id, &dir, |t| t.stands());
        }
        self.0.hidden.write(&tab, bytes)?;
        // Before it says what it does, nobody knows whether they answer a question or stand at its
        // prompt. After Enter nothing stands there.
        let keys = pty::keys(bytes);
        if !keys.is_empty() && self.0.hidden.doing(&tab).is_none() {
            if let Some(a) = lock(&self.0.awake).get_mut(id).filter(|a| a.tab == tab) {
                a.typed = !keys.ends_with(b"\r");
            }
        }
        Ok(())
    }

    pub fn resize(&self, tab: &str, cols: u16, rows: u16) -> Result<(), String> {
        self.0.hidden.resize(tab, cols, rows)
    }

    pub fn ack(&self, tab: &str, bytes: u64) {
        self.0.hidden.ack(tab, bytes);
    }

    // ------------------------------------------------------------ what comes through the door

    /// `talk`: the one the door was opened for.
    pub fn heard(&self, id: &Id, talk: &str, what: &Value) -> Result<Value, String> {
        let (dir, on, goes_on) = {
            let awake = lock(&self.0.awake);
            let a = awake.get(id).filter(|a| a.session == talk).ok_or("It is asleep.")?;
            (a.dir.clone(), a.on.clone(), a.goes_on)
        };
        let own = || if what["in"]["session_id"] == *talk { Ok(()) } else { Err("This is another talk.".to_string()) };
        let change = |f: &dyn Fn(&mut Awake)| {
            if let Some(a) = lock(&self.0.awake).get_mut(id).filter(|a| a.session == talk) {
                f(a);
            }
            Ok(Value::Null)
        };
        match (what["from"].as_str(), what["op"].as_str()) {
            (Some("tools"), Some("list")) => change(&|a| a.tools = true),
            (Some("tools"), Some("call")) => {
                let name = what["name"].as_str().unwrap_or_default();
                if tools_change(name, &what["args"]) {
                    let _ = self.tells(id, &dir, |t| t.changes());
                }
                let out = self.tool(id, &dir, &self.0.refs, name, &what["args"]);
                if let Ok((_, open)) = self.open(id, &dir) {
                    self.call(id, &open);
                }
                Ok(out)
            }
            (Some("status"), _) => {
                own()?;
                let (usd, tokens) = (what["in"]["cost"].as_f64(), what["in"]["tokens"].as_u64());
                let (unused, _) = self.tells(id, &dir, |t| {
                    t.used(usd, tokens);
                    t.unused()
                })?;
                let mut new = 0.0;
                if let Some(a) = lock(&self.0.awake).get_mut(id).filter(|a| a.session == talk) {
                    new = usd.map_or(0.0, |u| a.meter.heard(u, unused));
                    (a.usd, a.tokens) = (usd.or(a.usd), tokens.or(a.tokens));
                }
                if new > 0.0 {
                    self.count(id, &dir, Used { usd: new, turns: 0 });
                }
                Ok(Value::Null)
            }
            (Some("hook"), _) => {
                own()?;
                let word = |key: &str| what["in"][key].as_str().unwrap_or_default();
                let now = shelf::now();
                let event = word("hook_event_name");
                let text = match event {
                    // After Claude has put its own talk together, it has lost what stood before it.
                    "SessionStart" => self.before_talk(id, &dir, goes_on && word("source") == "resume")?,
                    "UserPromptSubmit" => {
                        let (label, _) = self.tells(id, &dir, |t| t.prompt(word("prompt"), now))?;
                        self.before_turn(id, &dir, &label)
                    }
                    // Nothing is said at the others: a word at the end of an answer would make it go on.
                    _ => {
                        let failed = event == "StopFailure";
                        let limit = failed && word("error") == "rate_limit";
                        let until = if limit { self.met(id, &dir, &on, talk, now) } else { None };
                        let out = failed && signed_out(word("error"));
                        if out {
                            lock(&self.0.marks).out.insert(on.config_dir.clone(), now);
                        }
                        let why = || talk::why_failed(word("error"), word("error_details"));
                        self.tells(id, &dir, |t| match event {
                            "MessageDisplay" => t.display(word("message_id"), what["in"]["index"].as_u64().unwrap_or(0), word("delta")),
                            "Stop" => t.stopped(word("last_assistant_message"), now),
                            "Interrupt" => t.interrupted(now),
                            "StopFailure" if limit => t.at_limit(until, now),
                            "StopFailure" if out => t.gives_way(End::Failed { why: why() }, now),
                            "StopFailure" => t.broke(why(), now),
                            _ => {}
                        })?;
                        return Ok(Value::Null);
                    }
                };
                Ok(json!({ "hookSpecificOutput": { "hookEventName": event, "additionalContext": text } }))
            }
            _ => Err("not known here".into()),
        }
    }

    /// This account has met a limit just now. Gives when it is over, when somebody says so: Claude in the
    /// transcript, which knows the limits of a model too, or else the numbers.
    fn met(&self, id: &Id, dir: &Path, on: &Account, session: &str, now: u64) -> Option<u64> {
        let since = self.tells(id, dir, |t| t.answers()).ok().and_then(|(at, _)| at).unwrap_or(now);
        // An older one may be of the account before.
        let said = transcript(&on.config_dir, session).and_then(|f| crate::sessions::stopped_until_at(&f)).filter(|(hit, ends, _)| hit + 1000 >= since && *ends > now);
        let (until, free) = which::met(said.map(|(_, ends, whole)| (ends, whole)), &limits::known(&on.config_dir, on.env.is_none()), now);
        lock(&self.0.marks).met.insert(on.config_dir.clone(), free);
        until
    }
}

/// This call of a tool leaves something behind.
fn tools_change(name: &str, args: &Value) -> bool {
    match name {
        "list" => !args["do"].is_null(),
        "pass_on" => !args["text"].is_null(),
        "overview" | "read" | "recall" => false,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_says_what_the_person_can_do() {
        let s = Duration::from_secs;
        assert_eq!(word(None, false, s(7), None), "starts");
        assert_eq!(word(None, false, s(8), None), "slow", "it may stand at a question that says nothing of itself, or not");
        assert_eq!(word(None, true, s(29), None), "starts");
        assert_eq!(word(None, true, s(30), None), "slow", "else it starts for ever and nobody knows why");
        assert_eq!(word(Some(Doing::Asks), false, s(1), None), "asks");
        // Its tools have ten seconds from its first prompt on, however long a question took before.
        assert_eq!(word(Some(Doing::Rests), false, s(90), Some(s(9))), "starts");
        assert_eq!(word(Some(Doing::Rests), false, s(90), Some(s(10))), "noTools");
        assert_eq!(word(Some(Doing::Asks), false, s(90), Some(s(10))), "asks");
        for (doing, is) in [(Doing::Rests, "ready"), (Doing::Failed, "ready"), (Doing::Works, "works"), (Doing::Asks, "asks"), (Doing::Ended, "asleep")] {
            assert_eq!(word(Some(doing), true, s(90), Some(s(60))), is);
        }
    }

    #[test]
    fn only_a_change_is_not_done_twice() {
        for (name, args, is) in [("overview", json!({}), false), ("read", json!({ "id": "s-1" }), false), ("list", json!({}), false), ("recall", json!({ "words": ["cart"] }), false), ("note", json!({}), true), ("list", json!({ "do": "add" }), true), ("pass_on", json!({}), false), ("pass_on", json!({ "text": "x" }), true), ("close_talk", json!({}), true), ("act", json!({}), true)] {
            assert_eq!(tools_change(name, &args), is, "{name} {args}");
        }
    }

    #[cfg(unix)]
    impl Personas {
        /// A small program in place of Claude.
        pub(in crate::persona) fn awake_for_test(&self, script: &str, talk: &str, dir: &Path) -> String {
            self.awake_as(&Id::Varde, script, talk, dir)
        }

        pub(in crate::persona) fn awake_as(&self, id: &Id, script: &str, talk: &str, dir: &Path) -> String {
            let tab = self.0.hidden.run_sh(script);
            let pid = self.0.hidden.pid(&tab).unwrap();
            let one = Awake {
                tab: tab.clone(),
                pid,
                session: talk.into(),
                dir: dir.into(),
                on: Account { name: "Work".into(), config_dir: "/a".into(), logged_in: true, env: None },
                with: With::default(),
                goes_on: false,
                meter: Meter::new(false, None),
                since: Instant::now(),
                at_prompt: None,
                tools: false,
                typed: false,
                usd: None,
                tokens: None,
                _held: Box::new(()),
            };
            let _ = self.talk(id, dir, |t| t.begin(talk, "/a", "sum", false, shelf::now()));
            lock(&self.0.awake).insert(id.clone(), one);
            tab
        }
    }

    /// A is full for an hour, and B asks something. Gives their folders too.
    #[cfg(unix)]
    fn full_and_asks(name: &str) -> (PathBuf, Personas, [String; 2]) {
        let dir = crate::machines::tests::temp_dir(name);
        let accounts = ["A", "B"].map(|n| {
            let at = dir.join(n).to_string_lossy().into_owned();
            std::fs::create_dir_all(&at).unwrap();
            Account { name: n.into(), config_dir: at.clone(), logged_in: true, env: Some(at) }
        });
        let used = json!({ "rate_limits": { "five_hour": { "used_percentage": 100, "resets_at": shelf::now() / 1000 + 3600 } } });
        std::fs::write(dir.join("A/.accountdeck-status.json"), used.to_string()).unwrap();
        std::fs::write(dir.join("on"), "on").unwrap();
        let all = Personas::new();
        all.set_up("tether".into(), Sources::default);
        let dirs = accounts.clone().map(|a| a.config_dir);
        all.choose(&Id::Varde, &dir, &accounts, dirs.to_vec(), "Ada".into(), "opus".into(), "low".into()).unwrap();
        let project = ProjectId::new();
        all.keep(&dir, crate::persona::projects::FILE, &crate::persona::projects::Known::from([(project.clone(), Default::default())])).unwrap();
        all.change_bounds(&dir, |b| b.projects_open = vec![project]).unwrap();
        (dir, all, dirs)
    }

    /// The person is away. The words go out by themselves when A is free, in the same conversation.
    #[cfg(unix)]
    #[test]
    fn a_question_that_nobody_answers_does_not_hold_the_words() {
        const TALK: &str = "11111111-1111-4111-8111-111111111111";
        let (dir, all, [a, b]) = full_and_asks("persona-late");
        let id = Id::Varde;
        let sum = all.with(&id, &dir, &all.bounds(&dir).unwrap()).unwrap().sum;
        let say = |t: &str| all.talk(&id, &dir, |k| k.say(vec![talk::Part::Typed(t.into())], None, shelf::now())).unwrap().0.unwrap();
        all.talk(&id, &dir, |t| {
            t.begin(TALK, &a, &sum, false, shelf::now());
            t.prompt("Hello", shelf::now());
            t.stopped("Yes.", shelf::now());
        })
        .unwrap();
        let at_question = || {
            let tab = all.awake_for_test("exec sleep 1000", TALK, &dir);
            lock(&all.0.awake).get_mut(&id).unwrap().on.config_dir.clone_from(&b);
            lock(&all.0.marks).wanted = Some(b.clone());
            tab
        };
        let tab = at_question();
        let n = say("One");
        all.gives_up(&id, &dir, &tab, Some(&b));
        let s = all.state(&id);
        let waits = s.waits.unwrap();
        assert!(s.state == "asleep" && waits.starts_with("A is at a limit until ") && waits.ends_with(" On B Claude asks something first, which only you can answer."), "{waits}");
        assert_eq!(s.asks, [Asking { name: "B".into(), config_dir: b.clone() }]);
        assert_eq!(lock(&all.0.marks).wanted, None);
        let state = |n: u64| all.talk(&id, &dir, |t| t.see(n).unwrap().state).unwrap().0;
        assert_eq!(state(n), "waits");
        let on = [a.clone(), b.clone()];
        let goes_on = |all: &Personas| all.talk(&id, &dir, |t| t.goes_on(&on, &sum, &[], shelf::now() + 10 * 3_600_000).is_some()).unwrap().0;
        assert!(goes_on(&all), "however long that takes");
        // Its tick is taken away, and nobody is asked about it any more.
        let known = lock(&all.0.known).clone();
        all.choose(&id, &dir, &known, vec![a.clone()], "Ada".into(), "opus".into(), "low".into()).unwrap();
        assert_eq!(all.state(&id).asks, []);
        all.end(&id);
        assert_eq!((all.state(&id).waits, state(n)), (None, "held"));

        // Without another account there is nothing to wait for. Nor without a question.
        all.choose(&id, &dir, &known, vec![b.clone()], "Ada".into(), "opus".into(), "low".into()).unwrap();
        for (asks, why) in [(Some(b.as_str()), "On B Claude asks something first, which only you can answer."), (None, talk::NOT_READY)] {
            let tab = at_question();
            let n = say("Two");
            all.gives_up(&id, &dir, &tab, asks);
            assert_eq!((all.state(&id).waits, state(n)), (None, "held"));
            assert_eq!(all.talk(&id, &dir, |t| t.see(n).unwrap().end).unwrap().0, Some(End::Failed { why: why.into() }));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The person wanted to answer there, and did not. The next words go where there is room.
    #[cfg(unix)]
    #[test]
    fn to_want_an_account_ends_with_its_process() {
        let dir = crate::machines::tests::temp_dir("persona-wanted");
        type Ends = fn(&Personas, &str);
        let quiet: Ends = |all, tab| all.end_and_go_on(&Id::Varde, tab, false);
        let slept: Ends = |all, _| all.end(&Id::Varde);
        for end in [quiet, slept] {
            let all = Personas::new();
            let tab = all.awake_for_test("exec sleep 1000", "one", &dir);
            lock(&all.0.marks).wanted = Some("/a".into());
            end(&all, &tab);
            let marks = lock(&all.0.marks);
            assert_eq!((marks.wanted.as_deref(), marks.asks.get("/a")), (None, Some(&true)));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_account_that_somebody_logged_in_to_is_not_out() {
        let all = Personas::new();
        let is = |logged_in| all.know(&[Account { name: "B".into(), config_dir: "/b".into(), logged_in, env: None }]);
        is(true);
        lock(&all.0.marks).out.insert("/b".into(), shelf::now());
        for (logged_in, out) in [(true, true), (false, true), (true, false)] {
            is(logged_in);
            assert_eq!(lock(&all.0.marks).out.contains_key("/b"), out);
        }
    }

    #[cfg(unix)]
    #[test]
    fn what_comes_through_the_door_belongs_to_this_talk() {
        let dir = crate::machines::tests::temp_dir("persona-heard");
        let all = Personas::new();
        all.awake_for_test("exec sleep 1000", "one", &dir);
        let heard = |talk: &str, what: Value| all.heard(&Id::Varde, talk, &what);
        let hook = |session: &str, event: &str| json!({ "from": "hook", "in": { "session_id": session, "hook_event_name": event, "prompt": "Hello" } });

        let out = heard("one", hook("one", "UserPromptSubmit")).unwrap();
        let text = out["hookSpecificOutput"]["additionalContext"].as_str().unwrap();
        assert!(out["hookSpecificOutput"]["hookEventName"] == "UserPromptSubmit" && text.starts_with("tether\n  turn: 1\n  speaker: unknown\n"), "{out}");
        assert!(!out.to_string().contains("Hello"));
        assert!(heard("one", hook("one", "SessionStart")).unwrap()["hookSpecificOutput"]["additionalContext"].as_str().unwrap().starts_with("tether\n  now: "));
        for event in ["MessageDisplay", "Stop", "Interrupt", "StopFailure", "x"] {
            assert_eq!(heard("one", hook("one", event)), Ok(Value::Null), "{event}");
        }
        assert_eq!(all.page(&Id::Varde, &dir, None, 9).unwrap().turns[0].end, Some(End::Answered));
        assert_eq!(heard("one", hook("two", "UserPromptSubmit")), Err("This is another talk.".into()));
        assert_eq!(heard("two", hook("two", "UserPromptSubmit")), Err("It is asleep.".into()));

        assert_eq!(heard("one", json!({ "from": "status", "in": { "session_id": "one", "cost": 0.12, "tokens": 18000 } })), Ok(Value::Null));
        assert!(heard("one", json!({ "from": "status", "in": { "cost": 9.0 } })).is_err());
        assert_eq!((all.state(&Id::Varde).usd, all.state(&Id::Varde).tokens), (Some(0.12), Some(18000)));
        assert_eq!(super::super::budget::today(&dir, &Id::Varde, shelf::now()), Ok(Used { usd: 0.12, turns: 1 }));
        assert!(heard("one", json!({ "from": "x" })).is_err());
        assert_eq!(heard("one", json!({ "from": "tools", "op": "call", "name": "act" })).unwrap()["ok"], false);
        all.end_all();
        assert!(heard("one", hook("one", "UserPromptSubmit")).is_err());
        assert_eq!(all.state(&Id::Varde), State { state: "asleep", ..State::default() });
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
