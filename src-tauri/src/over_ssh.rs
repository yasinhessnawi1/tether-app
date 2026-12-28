//! A session over ssh goes on by itself once its limit is over, and after an answer that broke off. Its files are on
//! the other machine: when it has come to rest, one small look reads there what Claude said last. That goes over the
//! line which is open already, reads only, and never signs in. Where the session cannot be told to go on, the person hears why.
//!
//! `again` and `carry` do the same for the sessions of this machine.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::again::{freed, online_in, REACHED};
use crate::pty::{claude_title, Doing, Held, PtyManager};
use crate::{peer, sessions, ssh};

const LOOK: Duration = Duration::from_secs(2);
/// So long after it has come to rest its last words stand in its file.
const SETTLED: u64 = 4;
/// So long after the limit the account has room again, whatever the clocks say.
const ROOM: u64 = 30;
/// Between two looks that came to nothing.
const LATER: u64 = 60;
/// So often in a row before the person hears of it.
const MISSES: u32 = 10;
/// After an answer that broke off it is tried again so many seconds later; the last one holds from then on.
const AFTER: [u64; 4] = [15, 60, 180, 600];
/// About a day.
const MOST: usize = 140;
/// Between two sessions that begin to work.
const APART: u64 = 4;
/// The person hears of the same thing again after this: the page may have been loaded anew.
const REMIND: u64 = 30;

/// A session over ssh, as this side knows it.
#[derive(Clone, Debug)]
pub(crate) struct Tab {
    pub id: String,
    pub machine: String,
    /// Its account there, if it is not the usual one.
    pub dir: Option<String>,
    /// Its process there. None where the start did not say it.
    pub pid: Option<u32>,
    pub doing: Option<Doing>,
    pub since: Option<Instant>,
    /// There is a key that sends and answers no question.
    pub key: bool,
    /// Its start has said what it had to say.
    pub told: bool,
}

/// Where the Claude of this terminal runs, if that is over ssh, and with which config folder.
pub(crate) fn place(note: &str) -> Option<(String, Option<String>)> {
    claude_title(note)?;
    let n: Value = serde_json::from_str(note).ok()?;
    let machine = n["spec"]["machine"].as_str()?;
    if ssh::is_local(machine) || peer::id_of(machine).is_some() {
        return None;
    }
    Some((machine.into(), n["spec"]["envConfigDir"].as_str().filter(|d| !d.trim().is_empty()).map(Into::into)))
}

/// What a look has found over there.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Seen {
    /// Claude's own file about this process was found.
    there: bool,
    /// It waits for an answer.
    asks: bool,
    /// The last answer is a limit: when it was met, and when it ends if that was said. In milliseconds.
    limit: Option<(u64, Option<u64>)>,
    broke: bool,
    /// Claude's service can be found from there.
    online: bool,
}

fn script(dir: Option<&str>, pid: u32) -> String {
    let dir = dir.map_or("\"$HOME\"/.claude".into(), crate::pty::remote_cd_target);
    let net = online_in();
    format!(
        r#"d={dir}; f="$d/sessions/{pid}.json"
if [ ! -f "$f" ]; then
  f=
  for q in "$d"/sessions/*.json; do
    n=${{q##*/}}; a=${{n%.json}}
    case "$a" in ""|*[!0-9]*) continue ;; esac
    kill -0 "$a" 2>/dev/null || continue
    for i in 1 2 3; do
      a=$(ps -o ppid= -p "$a" 2>/dev/null | tr -d ' ')
      [ -n "$a" ] || break
      if [ "$a" = {pid} ]; then f=$q; break 2; fi
    done
  done
fi
[ -n "$f" ] || exit 0
printf '@@S\t'; head -c 8192 "$f" | tr -d '\r\n'; printf '\n'
s=$(tr -d '\r\n' < "$f" | sed -n 's/.*"sessionId" *: *"\([0-9a-f-]*\)".*/\1/p')
[ -n "$s" ] || exit 0
t=$(ls -t "$d"/projects/*/"$s".jsonl 2>/dev/null | head -n 1)
[ -n "$t" ] || exit 0
{net}
tail -c 262144 "$t" | LC_ALL=C awk '/"type":"assistant"/ && !/"isSidechain":true/ {{ if (/"error":"rate_limit"/ || /"model":"<synthetic>"/ || /"isApiErrorMessage":true/) print; else print "{{\"type\":\"assistant\"}}" }}' | tail -n 20
true"#
    )
}

fn read(out: &[u8]) -> Seen {
    let mut seen = Seen { online: true, ..Seen::default() };
    let mut said = Vec::new();
    for line in out.split(|b| *b == b'\n') {
        if let Some(own) = line.strip_prefix(b"@@S\t") {
            let own: Value = serde_json::from_slice(own).unwrap_or_default();
            seen.there = own["sessionId"].is_string();
            seen.asks = own["status"] == "waiting";
        } else if line == b"@@N\tno" {
            seen.online = false;
        } else if line.starts_with(b"{") {
            said.extend_from_slice(line);
            said.push(b'\n');
        }
    }
    seen.limit = sessions::limit_in(&said);
    seen.broke = sessions::broke_off(&said);
    seen
}

/// Only over a line that is there: without one ssh would sign in again.
fn look(tab: &Tab, pid: u32) -> Result<Seen, String> {
    if !ssh::line_is_there(&tab.machine) {
        return Err("no line".into());
    }
    ssh::run_remote(&tab.machine, &script(tab.dir.as_deref(), pid), None).map(|out| read(&out))
}

/// What is to be done for one of them.
#[derive(Clone, Debug, PartialEq)]
enum Do {
    Nothing,
    Look,
    /// The person has to do something, and what that is.
    Need(&'static str),
    /// That is over.
    Fine,
}

const BLIND: &str = "Its last answer broke off. Tether cannot see from here why. Write to it to go on.";
const NO_END: &str = "It met a usage limit, and Claude has not said when that ends. Write to it when you want it to go on.";
const NO_KEY: &str = "It can go on now. Tether has no safe key to tell it so: its Claude is older than 2.1.339, or its keys were changed. Write to it to go on.";
const TYPED: &str = "It can go on now, but something stands in its box. It goes on by itself when the box is empty.";
const ASKS: &str = "It can go on when you have answered it.";
const MENU: &str = "It can go on now, but Tether cannot tell whether something is open in its terminal. Write to it to go on.";
const AWAY: &str = "Its last answer broke off, and Claude's service cannot be found from its computer.";
const OFTEN: &str = "Its answers broke off again and again for about a day. Write to it to go on.";

/// One session from rest to rest. Times in seconds since 1970.
#[derive(Default)]
struct Course {
    rest: Option<Instant>,
    /// When to look next.
    due: Option<u64>,
    /// The limit that was seen while it held.
    limit: Option<(u64, u64)>,
    /// How often it was told to go on after an answer that broke off.
    cut: usize,
    misses: u32,
    /// What the person was told, and when.
    said: Option<(&'static str, u64)>,
    /// Something kept it from being told. It is looked at again when that is gone.
    held: bool,
}

impl Course {
    fn need(&mut self, why: &'static str, at: u64) -> Do {
        if self.said.is_some_and(|(had, when)| had == why && at < when + REMIND) {
            return Do::Nothing;
        }
        self.said = Some((why, at));
        Do::Need(why)
    }

    fn fine(&mut self) -> Do {
        if self.said.take().is_some() { Do::Fine } else { Do::Nothing }
    }

    /// Before a look. `held`: why it could not be told something now.
    fn step(&mut self, tab: &Tab, held: impl Fn() -> bool, at: u64) -> Do {
        let failed = match tab.doing {
            Some(Doing::Rests) => false,
            Some(Doing::Failed) => true,
            // It works, or the person is asked by itself.
            _ => {
                (self.rest, self.due, self.held) = (None, None, false);
                return self.fine();
            }
        };
        if !tab.told {
            return Do::Nothing;
        }
        if self.rest.is_none() || self.rest != tab.since {
            self.rest = tab.since;
            self.misses = 0;
            self.held = false;
            if !failed {
                self.cut = 0;
            }
            self.due = Some(at + if failed { AFTER[self.cut.min(AFTER.len() - 1)] } else { SETTLED });
        }
        if tab.pid.is_none() {
            // At rest it has most likely just ended its turn.
            return if failed && self.due.is_some_and(|d| at >= d) { self.need(BLIND, at) } else { Do::Nothing };
        }
        if self.held && !held() {
            (self.held, self.due) = (false, Some(at));
        }
        if self.due.is_some_and(|d| at >= d) {
            return Do::Look;
        }
        self.said.map_or(Do::Nothing, |(why, _)| self.need(why, at))
    }

    /// After it. Some: what the session is to be told.
    fn saw(&mut self, seen: Result<Seen, String>, failed: bool, at: u64) -> (Option<String>, Do) {
        self.due = Some(at + LATER);
        let seen = match seen {
            Ok(seen) if seen.there => seen,
            // No line, or the look failed. A line that broke is waited for by its tab.
            _ => {
                self.misses += 1;
                if self.misses < MISSES {
                    return (None, Do::Nothing);
                }
                // One at rest has most likely just ended its turn; one that waits for the end of its limit has not.
                return (None, if failed || self.limit.is_some() { self.need(BLIND, at) } else { self.due = None; Do::Nothing });
            }
        };
        if seen.asks {
            return (None, if self.said.is_some() || seen.broke { self.need(ASKS, at) } else { Do::Nothing });
        }
        match seen.limit {
            Some((_, None)) => {
                self.due = None;
                return (None, self.need(NO_END, at));
            }
            Some((hit, Some(ends))) => {
                let room = ends / 1000 + ROOM;
                if at < room {
                    if at * 1000 < ends {
                        self.limit = Some((hit, ends));
                    }
                    self.due = Some(room);
                    return (None, self.fine());
                }
                if self.limit == Some((hit, ends)) {
                    return (Some(freed()), Do::Nothing);
                }
                // It was over before Tether looked, and may have been left on purpose.
                self.due = None;
                return (None, Do::Nothing);
            }
            None => self.limit = None,
        }
        if !seen.broke {
            self.due = None;
            return (None, self.fine());
        }
        if self.cut >= MOST {
            self.due = None;
            return (None, self.need(OFTEN, at));
        }
        if !seen.online {
            self.misses += 1;
            return (None, if self.misses >= MISSES { self.need(AWAY, at) } else { Do::Nothing });
        }
        (Some(REACHED.into()), Do::Nothing)
    }

    /// Whether it took the words. `held`: what kept it from that.
    fn told(&mut self, went: bool, key: bool, held: Option<Held>, at: u64) -> Do {
        if went {
            // The end of a limit is no try after a broken answer.
            if self.limit.take().is_none() {
                self.cut += 1;
            }
            // If nothing comes of it, it is looked at again.
            self.due = Some(at + LATER);
            return self.fine();
        }
        self.held = true;
        self.due = None;
        match held {
            _ if !key => self.need(NO_KEY, at),
            Some(Held::Asks) => self.need(ASKS, at),
            Some(Held::Typed) => self.need(TYPED, at),
            // It began to work just now, or will be free in a moment.
            _ => {
                (self.held, self.due) = (false, Some(at + LATER));
                self.misses += 1;
                if self.misses < MISSES { Do::Nothing } else { self.need(MENU, at) }
            }
        }
    }
}

/// Looks after them for as long as Tether runs. `tell`: a terminal, and why its session needs the person; None: no more.
pub fn keep(ptys: PtyManager, tell: impl Fn(&str, Option<&str>) + Send + 'static) {
    let _ = std::thread::Builder::new().name("over-ssh".into()).spawn(move || {
        let mut all = All::default();
        loop {
            std::thread::sleep(LOOK);
            all.round(&ptys, crate::shelf::now() / 1000, &tell);
        }
    });
}

/// The sessions over ssh, and when one of them was told to go on last.
#[derive(Default)]
pub struct All {
    courses: HashMap<String, Course>,
    turn: u64,
}

impl All {
    /// `at`: seconds since 1970.
    pub fn round(&mut self, ptys: &PtyManager, at: u64, tell: &dyn Fn(&str, Option<&str>)) {
        let tabs = ptys.over_ssh();
        self.courses.retain(|id, _| tabs.iter().any(|t| t.id == *id));
        for tab in &tabs {
            let c = self.courses.entry(tab.id.clone()).or_default();
            let say = |what: Do| match what {
                Do::Need(why) => tell(&tab.id, Some(why)),
                Do::Fine => tell(&tab.id, None),
                Do::Nothing | Do::Look => {}
            };
            let step = c.step(tab, || ptys.held(&tab.id).is_some() || !tab.key, at);
            if step != Do::Look {
                say(step);
                continue;
            }
            // Its words would be the next to go out.
            if at < self.turn + APART {
                continue;
            }
            let Some(pid) = tab.pid else { continue };
            let (words, what) = c.saw(look(tab, pid), tab.doing == Some(Doing::Failed), at);
            say(what);
            let Some(words) = words else { continue };
            let went = tab.key && ptys.nudge(&tab.id, &words);
            if went {
                self.turn = at;
            }
            say(c.told(went, tab.key, ptys.held(&tab.id), at));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: u64 = 1_797_071_431;

    fn tab(doing: Doing, since: Instant) -> Tab {
        Tab { id: "t".into(), machine: "devvm".into(), dir: None, pid: Some(77), doing: Some(doing), since: Some(since), key: true, told: true }
    }

    fn seen() -> Seen {
        Seen { there: true, online: true, ..Seen::default() }
    }

    const FREE: fn() -> bool = || false;

    #[test]
    fn which_terminals_are_meant() {
        let note = |machine: &str, args: &str| format!("{{\"title\":\"App\",\"spec\":{{\"machine\":\"{machine}\",\"kind\":\"claude\",\"envConfigDir\":\"/alt\",\"args\":[{args}]}}}}");
        assert_eq!(place(&note("devvm", "")), Some(("devvm".into(), Some("/alt".into()))));
        assert_eq!(place(&note("local", "")), None);
        assert_eq!(place(&note("devvm", "\"auth\",\"login\"")), None);
        assert_eq!(place("x"), None);
    }

    #[test]
    fn it_is_looked_at_once_for_each_rest() {
        let (mut c, rest) = (Course::default(), Instant::now());
        let t = tab(Doing::Rests, rest);
        assert_eq!(c.step(&t, FREE, T), Do::Nothing);
        assert_eq!(c.step(&t, FREE, T + SETTLED), Do::Look);
        assert_eq!(c.saw(Ok(seen()), false, T + SETTLED), (None, Do::Nothing));
        assert_eq!(c.step(&t, FREE, T + 9999), Do::Nothing, "there is nothing to go on with");
        let t = tab(Doing::Rests, rest + Duration::from_secs(1));
        c.step(&t, FREE, T + 10_000);
        assert_eq!(c.step(&t, FREE, T + 10_000 + SETTLED), Do::Look);
    }

    #[test]
    fn it_goes_on_when_its_limit_is_over() {
        let (mut c, t) = (Course::default(), tab(Doing::Rests, Instant::now()));
        let stop = Seen { limit: Some((T * 1000, Some((T + 3600) * 1000))), ..seen() };
        c.step(&t, FREE, T);
        assert_eq!(c.saw(Ok(stop.clone()), false, T + 4), (None, Do::Nothing));
        assert_eq!(c.step(&t, FREE, T + 3600), Do::Nothing);
        assert_eq!(c.step(&t, FREE, T + 3600 + ROOM), Do::Look);
        let (words, _) = c.saw(Ok(stop.clone()), false, T + 3600 + ROOM);
        assert_eq!(words, Some(freed()));
        assert_eq!(c.told(true, true, None, T + 3630), Do::Nothing);
        assert_eq!(c.cut, 0);
        // Nothing came of it: it is not told a second time for the same limit.
        assert_eq!(c.saw(Ok(stop.clone()), false, T + 3700).0, None);

        // One that was over before Tether saw it may have been left on purpose.
        let mut c = Course::default();
        assert_eq!(c.saw(Ok(stop), false, T + 9000), (None, Do::Nothing));
        assert_eq!(c.due, None);
        let open = Seen { limit: Some((T * 1000, None)), ..seen() };
        assert_eq!(c.saw(Ok(open), false, T), (None, Do::Need(NO_END)));
    }

    #[test]
    fn it_goes_on_after_an_answer_that_broke_off_ever_more_slowly() {
        let (mut c, mut at, start) = (Course::default(), T, Instant::now());
        let broke = Seen { broke: true, ..seen() };
        for n in 0..6 {
            let t = tab(Doing::Failed, start + Duration::from_secs(n));
            assert_eq!(c.step(&t, FREE, at), Do::Nothing);
            let wait = AFTER[(n as usize).min(3)];
            assert_eq!(c.step(&t, FREE, at + wait - 1), Do::Nothing);
            at += wait;
            assert_eq!(c.step(&t, FREE, at), Do::Look, "{n}");
            assert_eq!(c.saw(Ok(broke.clone()), true, at).0.as_deref(), Some(REACHED));
            c.told(true, true, None, at);
            c.step(&tab(Doing::Works, start), FREE, at + 1);
        }
        // An answer came: it begins anew.
        c.step(&tab(Doing::Rests, start + Duration::from_secs(9)), FREE, at);
        assert_eq!(c.cut, 0);
        // Without a way to Claude's service it is not told, and after a while the person is.
        let off = Seen { online: false, ..broke };
        for _ in 1..MISSES {
            assert_eq!(c.saw(Ok(off.clone()), true, at), (None, Do::Nothing));
        }
        assert_eq!(c.saw(Ok(off), true, at), (None, Do::Need(AWAY)));
    }

    #[test]
    fn what_keeps_it_is_said_once_and_it_goes_on_when_that_is_gone() {
        let (mut c, t) = (Course::default(), tab(Doing::Failed, Instant::now()));
        let broke = Seen { broke: true, ..seen() };
        c.step(&t, FREE, T);
        assert!(c.saw(Ok(broke.clone()), true, T + 15).0.is_some());
        assert_eq!(c.told(false, true, Some(Held::Typed), T + 15), Do::Need(TYPED));
        let held = || true;
        assert_eq!(c.step(&t, held, T + 17), Do::Nothing);
        assert_eq!(c.step(&t, held, T + 15 + REMIND), Do::Need(TYPED), "a page that was loaded anew hears it too");
        assert_eq!(c.step(&t, FREE, T + 50), Do::Look);
        assert!(c.saw(Ok(broke.clone()), true, T + 50).0.is_some());
        assert_eq!(c.told(true, true, None, T + 50), Do::Fine);

        assert_eq!(c.told(false, false, None, T + 60), Do::Need(NO_KEY));
        assert_eq!(c.step(&tab(Doing::Works, Instant::now()), FREE, T + 70), Do::Fine);
        let ask = Seen { asks: true, ..broke };
        assert_eq!(c.saw(Ok(ask), true, T + 80), (None, Do::Need(ASKS)), "no words while it asks");
    }

    #[test]
    fn where_nothing_can_be_seen_the_person_hears_of_a_broken_answer() {
        let (mut c, now) = (Course::default(), Instant::now());
        let blind = |doing, n| Tab { pid: None, key: false, ..tab(doing, now + Duration::from_secs(n)) };
        c.step(&blind(Doing::Rests, 0), FREE, T);
        assert_eq!(c.step(&blind(Doing::Rests, 0), FREE, T + 99), Do::Nothing);
        c.step(&blind(Doing::Failed, 1), FREE, T + 100);
        assert_eq!(c.step(&blind(Doing::Failed, 1), FREE, T + 115), Do::Need(BLIND));

        let mut c = Course::default();
        for _ in 1..MISSES {
            assert_eq!(c.saw(Err("no line".into()), true, T), (None, Do::Nothing));
        }
        assert_eq!(c.saw(Ok(Seen::default()), true, T), (None, Do::Need(BLIND)));
    }

    #[test]
    fn what_a_look_says_is_read() {
        let own = "@@S\t{\"pid\":77,\"sessionId\":\"a\",\"status\":\"idle\"}\n";
        let broke = r#"{"type":"assistant","isApiErrorMessage":true,"error":"server_error","message":{"model":"<synthetic>"}}"#;
        let limit = r#"{"type":"assistant","timestamp":"2026-12-12T10:30:31.000Z","isApiErrorMessage":true,"error":"rate_limit","quotaLimits":{"resetsAt":1797075031,"rateLimitType":"five_hour"},"message":{"content":[{"type":"text","text":"x"}]}}"#;
        let other = r#"{"type":"assistant"}"#;
        assert_eq!(read(b""), Seen { online: true, ..Seen::default() });
        assert_eq!(read(format!("Welcome\n{own}{other}\n{broke}\n").as_bytes()), Seen { broke: true, ..seen() });
        assert_eq!(read(format!("{own}@@N\tno\n{broke}\n").as_bytes()), Seen { broke: true, online: false, ..seen() });
        assert_eq!(read(format!("{own}{limit}\n").as_bytes()).limit, Some((1_797_071_431_000, Some(1_797_075_031_000))));
        assert_eq!(read(format!("{own}{limit}\n{broke}\n{other}\n").as_bytes()), seen(), "it has answered since");
        assert!(read(own.replace("idle", "waiting").as_bytes()).asks);
    }
}
