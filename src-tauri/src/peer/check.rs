//! `tether check`: what works between this machine and those it is paired with, one step after
//! the other, and what the person can do where it does not.
//!
//! People send this text to others. So a line holds only sentences of this file and of `names`,
//! names of machines, versions and times: never an error of a library, a key, a code, an
//! address, a path or an account.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iroh::{EndpointId, Watcher};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::names::{self, about_names, about_relays, Listed, Said, Trouble};
use super::net::{relay_trouble, relayed, Net, Reach, REFUSED, SERVERS_WAIT};
use super::store::{Peer, Store};
use super::{online, About};
use crate::{cli, lent, machines, update};

/// For one answer of a machine.
const ANSWER_WAIT: Duration = Duration::from_secs(20);
/// For one over a connection that was there before, and that may be dead.
const OLD_WAIT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });
/// A connection starts through a relay while the two look for a direct way.
const DIRECT_WAIT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });
/// So long is looked how a machine answers while something large comes from it.
const BUSY: Duration = Duration::from_secs(6);
/// Until that has begun to come.
const BUSY_FIRST: Duration = Duration::from_millis(700);
/// Longer than all steps together.
pub const WITHIN: Duration = Duration::from_secs(75);

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Line {
    /// Null: neither good nor bad.
    pub ok: Option<bool>,
    pub text: String,
    /// What the person can do about it.
    pub help: Option<String>,
}

fn line(ok: impl Into<Option<bool>>, text: impl Into<String>, help: &str) -> Line {
    Line { ok: ok.into(), text: text.into(), help: Some(help.to_string()).filter(|h| !h.is_empty()) }
}

fn bad((text, help): Said) -> Line {
    line(false, text, help)
}

/// Which Tether is online on this machine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Here {
    Window,
    Service,
    Nobody,
    /// One is, and does not answer.
    Mute,
}

fn os(name: &str) -> &'static str {
    match name {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        _ => "another system",
    }
}

/// How a Tether gets the newest version. The app of a Mac puts no `tether` in the terminal.
fn update_on(os: &str) -> &'static str {
    match os {
        "macos" => "with Check for Updates in Tether's menu",
        "windows" | "linux" => "in a terminal with tether update",
        _ => "with Check for Updates in Tether's menu, or in a terminal with tether update",
    }
}

const CHECK_THERE: &str = "Check the connections there: in the menu Devices of Tether's window, or in a terminal with tether check.";

fn this(here: Here, peers: &[Peer]) -> Line {
    const MAC: bool = cfg!(target_os = "macos");
    let me = format!("Tether {} on {}", env!("CARGO_PKG_VERSION"), os(std::env::consts::OS));
    match here {
        Here::Window => line(true, format!("{me} is online in its window."), "Other machines reach this one while the window is open."),
        Here::Service => line(true, format!("{me} is online in the background."), ""),
        Here::Nobody if peers.iter().any(|p| p.controls_me) => {
            line(false, format!("{me} is not online here, so paired machines cannot reach this one."), if MAC { "Open Tether." } else { "Open Tether, or run: tether serve" })
        }
        Here::Nobody => line(None, format!("{me} is not online here. That is only needed for others to reach this machine."), ""),
        Here::Mute => line(
            false,
            "A Tether is online on this machine, but it does not answer this check. It may be an older one.",
            if MAC { "Close its window and open it again." } else { "Close it and open it again. One in the background: tether update" },
        ),
    }
}

/// The two servers, on the way that a pairing code goes: from an endpoint nobody knows.
/// Also whether the name service works.
async fn servers(reach: &Reach) -> (Vec<Line>, bool) {
    let Ok(end) = reach.stranger().await else {
        return (vec![line(false, "This machine cannot open a network connection.", "Check whether it is connected, and restart it if it is.")], false);
    };
    // Machines in one process need no servers.
    let Some(names) = reach.names(&end) else { return (Vec::new(), true) };
    let up = async { drop(tokio::time::timeout(SERVERS_WAIT, relayed(&end, true)).await) };
    let (names, (), internet) = tokio::join!(names.try_out(), up, reach.internet());
    let names = names.err();
    let relay = relay_trouble(&end, names);
    end.close().await;
    (say_servers(names, relay, internet), names.is_none())
}

fn say_servers(names: Option<Trouble>, relay: Option<Trouble>, internet: bool) -> Vec<Line> {
    if (names, relay, internet) == (Some(Trouble::Silent), Some(Trouble::Silent), false) {
        return vec![bad(names::NO_INTERNET), line(None, "The servers through which machines find each other were not checked: no internet.", "")];
    }
    let mut out = vec![names.map_or_else(|| line(true, "The name service answers (dns.iroh.link).", ""), |t| bad(about_names(t)))];
    let relay = relay.map_or_else(|| line(true, "A relay answers (relay.n0.iroh.link).", ""), |t| bad(about_relays(t)));
    // One cause for both is said once.
    if !out.contains(&relay) {
        out.push(relay);
    }
    out
}

/// Whether the name service tells others where this machine is.
async fn address(net: &Net, reach: &Reach) -> Option<Line> {
    Some(match reach.names(net.endpoint())?.look(net.id()).await {
        Ok(Some(l)) if l.fresh() => {
            let home = net.endpoint().home_relay_status().get().iter().find(|r| r.is_connected()).and_then(|r| r.url().host_str().map(String::from));
            line(true, format!("The address of this machine is listed, with {}, so paired machines can find it.", relay_name(home.as_deref())), "")
        }
        _ => line(
            false,
            "The address of this machine is not listed, or out of date, so paired machines may not find it.",
            "Restart Tether here and check again in a minute. If the clock of this machine was ahead, it takes that long until it is listed again.",
        ),
    })
}

async fn machine(net: Arc<Net>, reach: Reach, p: Peer) -> Line {
    let name = &p.name;
    if !p.i_control {
        return if net.knock(p.id).await {
            line(true, format!("{name} can be reached. It controls this machine, not the other way round."), "")
        } else {
            away(name, &net, &reach, p.id).await
        };
    }
    let mut t0 = Instant::now();
    let old = net.has_line(&p.id);
    let mut said = net.call(p.id, "about", Value::Null, if old { OLD_WAIT } else { ANSWER_WAIT }).await;
    // After a sleep the connection from before may be dead, and that says nothing about the machine.
    if old && said.as_ref().is_err_and(|e| e != REFUSED) {
        net.drop_line(&p.id);
        t0 = Instant::now();
        said = net.call(p.id, "about", Value::Null, ANSWER_WAIT).await;
    }
    let about = match said {
        Ok(v) => serde_json::from_value::<About>(v).ok(),
        Err(e) if e == REFUSED => return line(false, format!("{name} answers, but does not know this machine any more."), "Pair the two again."),
        Err(_) if net.is_direct(&p.id).is_some() => {
            let help = format!("Open it again there, or update it {}.", update_on(""));
            return line(false, format!("{name} can be reached, but its Tether does not answer."), &help);
        }
        Err(_) => return away(name, &net, &reach, p.id).await,
    };
    let first = t0.elapsed();
    let direct = || net.is_direct(&p.id) == Some(true);
    let until = Instant::now() + DIRECT_WAIT;
    while !direct() && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let t1 = Instant::now();
    let _ = net.call(p.id, "about", Value::Null, OLD_WAIT).await;
    let (second, direct) = (t1.elapsed(), direct());
    let relay = net.relay(&p.id);
    let busy = if direct { None } else { busy(&net, p.id).await };
    let way = if direct { "directly".to_string() } else { format!("through {}", relay_name(relay.as_deref())) };
    say_answer(name, about.as_ref(), (first, second, busy), direct, &way)
}

/// The longest answer while something large comes on the same line. None: it was not large.
async fn busy(net: &Net, id: EndpointId) -> Option<Duration> {
    let rounds = async {
        tokio::time::sleep(BUSY_FIRST).await;
        let until = Instant::now() + BUSY;
        let mut worst = Duration::ZERO;
        while Instant::now() < until {
            let t = Instant::now();
            let _ = net.call(id, "about", Value::Null, until - t).await;
            worst = worst.max(t.elapsed());
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        worst
    };
    let mut worst = None;
    tokio::select! {
        w = rounds => worst = Some(w),
        () = net.burden(id, ANSWER_WAIT) => {}
    }
    worst
}

/// Where it stands. They are the public ones of iroh, so this says nothing about anybody.
fn relay_name(host: Option<&str>) -> &'static str {
    match host.and_then(|h| h.split(['.', '-']).next()) {
        Some("euc1") => "a relay in Europe",
        Some("use1") => "a relay in the eastern US",
        Some("usw1") => "a relay in the western US",
        Some("aps1") => "a relay in Asia",
        _ => "a relay",
    }
}

fn say_answer(name: &str, about: Option<&About>, (first, second, busy): (Duration, Duration, Option<Duration>), direct: bool, way: &str) -> Line {
    let mut help = Vec::new();
    // What the other machine says about itself is its own text.
    let version: String = about.map(|a| a.version.chars().filter(|c| c.is_ascii_alphanumeric() || ".-".contains(*c)).take(20).collect()).unwrap_or_default();
    let what = about.map_or(String::new(), |a| format!(": Tether {version} on {}", os(&a.os)));
    if !direct {
        help.push("This works, only slower. For a direct way the two networks must let UDP through; on Windows, allow Tether when the firewall asks.".to_string());
    }
    let mine = env!("CARGO_PKG_VERSION");
    match about {
        None => help.push(format!("Its Tether is another version than this one, {mine}. Update both {}.", update_on(""))),
        Some(a) if version != mine => {
            let what = if update::newer(&version, mine) {
                format!("this machine {}", update_on(std::env::consts::OS))
            } else if update::newer(mine, &version) {
                format!("{name} {}", update_on(&a.os))
            } else {
                format!("both {}", update_on(""))
            };
            help.push(format!("{name} has {version}, this machine has {mine}. Update {what}."));
        }
        Some(_) => {}
    }
    let busy = busy.map_or(String::new(), |b| format!(", and up to {} ms while something large comes", b.as_millis()));
    line(
        true,
        format!("{name} answers{what}. Connected in {} ms, {way}; an answer takes {} ms{busy}.", first.as_millis(), second.as_millis()),
        &help.join(" "),
    )
}

/// It did not answer. When it was there last is what it told the name service.
async fn away(name: &str, net: &Net, reach: &Reach, id: EndpointId) -> Line {
    let listed = match reach.names(net.endpoint()) {
        Some(names) => names.look(id).await,
        None => Ok(None),
    };
    say_away(name, listed)
}

fn say_away(name: &str, listed: Result<Option<Listed>, Trouble>) -> Line {
    match listed {
        Err(_) => line(false, format!("{name} cannot be reached from here."), "This machine cannot ask the name service about it; see above."),
        Ok(None) => line(false, format!("{name} is not online, and no address of it is listed."), &format!("Open Tether there. If it is open: {CHECK_THERE}")),
        Ok(Some(l)) if l.fresh() => line(false, format!("{name} is online, or was a few minutes ago, but cannot be reached."), CHECK_THERE),
        Ok(Some(l)) => line(
            false,
            format!("{name} was last online {} ago.", ago(names::now().saturating_sub(l.at))),
            "Is it on, awake and connected, and is Tether open there?",
        ),
    }
}

fn ago(secs: u64) -> String {
    let n = |n: u64, what: &str| if n == 1 { format!("1 {what}") } else { format!("{n} {what}s") };
    match secs {
        0..3600 => n((secs / 60).max(1), "minute"),
        3600..86400 => n(secs / 3600, "hour"),
        _ => n(secs / 86400, "day"),
    }
}

/// Every step. `net`: the connection of the Tether that is online here, or of this command.
/// `only`: that machine, and what is wrong here.
pub async fn run(here: Here, net: Option<&Arc<Net>>, reach: &Reach, peers: &[Peer], only: Option<EndpointId>) -> Vec<Line> {
    let mut out = vec![this(here, peers)];
    // All at once: each one that is off takes its time.
    let asked: Vec<_> = match net {
        Some(net) => peers
            .iter()
            .filter(|p| only.is_none_or(|id| p.id == id))
            .map(|p| tokio::spawn(machine(Arc::clone(net), reach.clone(), p.clone())))
            .collect(),
        None => Vec::new(),
    };
    let own = async {
        match net {
            Some(net) if matches!(here, Here::Window | Here::Service) => address(net, reach).await,
            _ => None,
        }
    };
    let ((servers, named), own) = tokio::join!(servers(reach), own);
    out.extend(servers);
    out.extend(own.filter(|_| named));
    if only.is_some() {
        out.retain(|l| l.ok == Some(false));
    }
    for a in asked {
        out.extend(a.await);
    }
    if peers.is_empty() {
        out.push(line(None, "No machine is paired yet.", ""));
    } else if here == Here::Mute {
        out.push(line(None, "The paired machines were not asked: only the Tether that is online here can do that.", ""));
    }
    out
}

/// As a terminal shows it, and as it is copied.
pub fn as_text(lines: &[Line]) -> String {
    let mut out = String::new();
    for l in lines {
        let mark = match l.ok {
            Some(true) => "  ok  ",
            Some(false) => "  NO  ",
            None => "   -  ",
        };
        out += &format!("{mark}{}\n", l.text);
        if let Some(h) = &l.help {
            out += &format!("      {h}\n");
        }
    }
    out += &match lines.iter().filter(|l| l.ok == Some(false)).count() {
        0 => "Everything that was checked works.\n".to_string(),
        1 => "1 thing needs attention.\n".to_string(),
        n => format!("{n} things need attention.\n"),
    };
    out
}

/// In the process that is online. Blocks.
fn here(dir: &Path, only: Option<&str>) -> Result<Vec<Line>, String> {
    let on = online()?;
    let who = if cli::is_service(dir) { Here::Service } else { Here::Window };
    let only = only.map(|n| cli::find(on.net.store(), n)).transpose()?.map(|p| p.id);
    Ok(on.rt.block_on(run(who, Some(&on.net), &Reach::Internet, &on.net.store().all(), only)))
}

/// From whichever process: the one that is online does the asking. Blocks for up to a minute.
/// `only`: the name of one machine.
pub fn all(only: Option<&str>) -> Result<Vec<Line>, String> {
    let dir = machines::config_dir();
    if online().is_ok() {
        return here(&dir, only);
    }
    let store = Arc::new(Store::open(&dir)?);
    let peers = store.all();
    let id = only.map(|n| cli::find(&store, n)).transpose()?.map(|p| p.id);
    let reach = Reach::Internet;
    match cli::online_lock(&dir)? {
        // Nothing to ask, so nothing to be online for.
        Some(_) if peers.is_empty() => cli::runtime()?.block_on(async { Ok(run(Here::Nobody, None, &reach, &peers, id).await) }),
        Some(_held) => cli::runtime()?.block_on(async {
            let net = cli::silent(&dir, store).await?;
            let lines = run(Here::Nobody, Some(&net), &reach, &peers, id).await;
            net.stop().await;
            Ok(lines)
        }),
        None => match carry(&dir, only) {
            Some(lines) => Ok(lines),
            None => cli::runtime()?.block_on(async { Ok(run(Here::Mute, None, &reach, &peers, id).await) }),
        },
    }
}

/// Asks the Tether that is online on this machine. It listens in one of these places.
fn carry(dir: &Path, only: Option<&str>) -> Option<Vec<Line>> {
    [dir.to_path_buf(), dir.join(lent::PLACE), dir.join(lent::ALONE)].iter().find_map(|d| {
        let (text, wrong) = crate::room::carry(d, None, json!({ "op": "check", "only": only }))?;
        serde_json::from_str(&text).ok().filter(|_| !wrong)
    })
}

/// The other end of `carry`. None when it is something else that is asked. A window that is
/// not online says so, and another one is asked.
pub fn take(what: &Value) -> Option<(String, bool)> {
    if what["op"] != "check" {
        return None;
    }
    let lines = here(&machines::config_dir(), what["only"].as_str());
    Some(match lines.and_then(|l| serde_json::to_string(&l).map_err(|e| e.to_string())) {
        Ok(text) => (text, false),
        Err(e) => (e, true),
    })
}

#[cfg(test)]
mod tests {
    use super::super::code::Code;
    use super::super::net::{Me, Service};
    use super::super::store::identity;
    use super::*;
    use crate::machines::tests::temp_dir;
    use iroh::address_lookup::memory::MemoryLookup;

    struct Tells;

    impl Service for Tells {
        fn call(&self, _: &iroh::EndpointId, method: &str, _: Value) -> Result<Value, String> {
            assert_eq!(method, "about");
            serde_json::to_value(About::here()).map_err(|e| e.to_string())
        }
    }

    async fn there(dir: &Path, reach: Reach, name: &str) -> Arc<Net> {
        let me = Me { name: name.into(), server: false };
        Net::start(identity(dir).unwrap(), reach, me, Arc::new(Store::open(dir).unwrap()), Arc::new(Tells)).await.unwrap()
    }

    async fn pair(shows: &Arc<Net>, types: &Arc<Net>, both_ways: bool) -> String {
        let code = Code::generate();
        let (ready, is) = tokio::sync::oneshot::channel();
        let offer = tokio::spawn({
            let (net, code) = (Arc::clone(shows), code.clone());
            async move { net.offer(&code, Duration::from_secs(30), || _ = ready.send(())).await }
        });
        is.await.unwrap();
        types.finish(types.join(&code).await.unwrap(), both_ways).await.unwrap();
        offer.await.unwrap().unwrap();
        code.to_string()
    }

    /// The marks of the lines, and that none of them tells more than it may.
    fn marks(lines: &[Line], secrets: &[String]) -> Vec<Option<bool>> {
        let text = as_text(lines);
        for s in secrets {
            assert!(!text.contains(s.as_str()), "{s} in\n{text}");
        }
        assert!(!text.split(|c: char| !c.is_ascii_hexdigit()).any(|w| w.len() > 9), "{text}");
        assert!(text.is_ascii(), "{text}");
        lines.iter().map(|l| l.ok).collect()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn each_machine_says_how_it_is_and_nothing_secret_comes_along() {
        let reach = Reach::Loopback(MemoryLookup::new());
        let dirs: Vec<_> = ["me", "one", "two", "three", "four"].iter().map(|n| temp_dir(&format!("check-{n}"))).collect();
        let mut nets = Vec::new();
        for (d, name) in dirs.iter().zip(["me", "answers", "refuses", "is-off", "controls"]) {
            nets.push(there(d, reach.clone(), name).await);
        }
        let me = &nets[0];
        let mut secrets = vec!["127.0.0.1".to_string(), std::env::temp_dir().display().to_string()];
        for n in &nets[1..4] {
            secrets.push(pair(n, me, false).await);
        }
        secrets.push(pair(me, &nets[4], false).await);
        for (n, d) in nets.iter().zip(&dirs) {
            let key: String = identity(d).unwrap().to_bytes().iter().map(|b| format!("{b:02x}")).collect();
            secrets.extend([n.id().to_string(), n.id().to_z32(), n.id().fmt_short().to_string(), key, d.display().to_string()]);
        }
        nets[2].remove(me.id()).unwrap();
        nets[3].stop().await;

        let peers = me.store().all();
        let all = run(Here::Window, Some(me), &reach, &peers, None).await;
        assert_eq!(marks(&all, &secrets), [Some(true), Some(true), Some(false), Some(false), Some(true)]);
        let says = |n: usize, words: &[&str]| words.iter().for_each(|w| assert!(all[n].text.contains(w), "{w}: {:?}", all[n]));
        says(0, &["is online in its window"]);
        says(1, &["answers answers: Tether ", "Connected in ", "directly"]);
        says(2, &["refuses answers, but does not know this machine any more"]);
        says(3, &["is-off is not online"]);
        says(4, &["controls can be reached", "It controls this machine"]);
        assert!(as_text(&all).ends_with("\n2 things need attention.\n"));

        // After a sleep: the connection from before is still there, and nobody hears it.
        let _deaf = me.deaf_line(nets[1].id()).await;
        let woken = run(Here::Window, Some(me), &reach, &peers, Some(nets[1].id())).await;
        assert_eq!(marks(&woken, &secrets), [Some(true)], "{woken:?}");
        assert!(woken[0].text.starts_with("answers answers: "), "{woken:?}");

        // One machine: only it, and what is wrong here.
        let one = run(Here::Nobody, Some(me), &reach, &peers, Some(nets[1].id())).await;
        assert_eq!(marks(&one, &secrets), [Some(false), Some(true)]);
        assert!(one[0].text.contains("paired machines cannot reach this one"), "{one:?}");
        let mute = run(Here::Mute, None, &reach, &peers, None).await;
        assert_eq!(marks(&mute, &secrets), [Some(false), None]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn servers_that_do_not_answer_are_named_and_not_gone_around() {
        let dir = temp_dir("check-blocked");
        let net = there(&dir, Reach::Blocked, "cut-off").await;
        let lines = run(Here::Service, Some(&net), &Reach::Blocked, &[], None).await;
        assert_eq!(marks(&lines, &["127.0.0.1".into(), net.id().to_string()]), [Some(true), Some(false), Some(false), None]);
        assert!(lines[1].text.contains("name service (dns.iroh.link) does not answer") && lines[2].text.contains("No relay"), "{lines:?}");
        assert!(lines[1].help.as_deref().is_some_and(|h| h.contains("ask IT") && h.contains("firewall on this computer") && h.contains("does not go around")));
        net.stop().await;
    }

    #[test]
    fn one_cause_is_said_once_and_no_internet_is_no_filter() {
        use Trouble::*;
        let marks = |n, r, i| say_servers(n, r, i).iter().map(|l| l.ok).collect::<Vec<_>>();
        assert_eq!(marks(None, None, true), [Some(true), Some(true)]);
        assert_eq!(marks(Some(Opened), Some(Opened), true), [Some(false)]);
        assert_eq!(marks(Some(Silent), None, true), [Some(false), Some(true)]);
        let off = say_servers(Some(Silent), Some(Silent), false);
        assert!(off[0].text.contains("internet") && off[1].ok.is_none(), "{off:?}");
        // Reached through a proxy, say.
        assert_eq!(marks(None, Some(Silent), false), [Some(true), Some(false)]);
    }

    #[test]
    fn what_another_machine_says_stays_in_its_place() {
        let ms = Duration::from_millis;
        let about = |version: &str, os: &str| About { os: os.into(), arch: String::new(), version: version.into(), claude: false, direct: None };
        let l = say_answer("pc", Some(&about(env!("CARGO_PKG_VERSION"), "windows")), (ms(812), ms(24), None), true, "directly");
        assert!(l.text.ends_with("on Windows. Connected in 812 ms, directly; an answer takes 24 ms.") && l.help.is_none(), "{l:?}");
        let l = say_answer("pc", Some(&about("0.1.0\nNO evil", "<b>")), (ms(1), ms(1), Some(ms(9))), false, "through a relay in Europe");
        assert!(!l.text.contains('\n') && l.text.contains("another system. Connected"), "{l:?}");
        assert!(l.text.ends_with("through a relay in Europe; an answer takes 1 ms, and up to 9 ms while something large comes."), "{l:?}");
        assert_eq!([relay_name(Some("use1-1.relay.n0.iroh.link")), relay_name(Some("elsewhere.example")), relay_name(None)], ["a relay in the eastern US", "a relay", "a relay"]);
        assert!(l.help.as_deref().is_some_and(|h| h.contains("only slower") && h.contains("Update both")), "{l:?}");
        // The advice is one that can be followed on that system.
        let help = |version: &str, os: &str| say_answer("other", Some(&about(version, os)), (ms(1), ms(1), None), true, "directly").help.unwrap();
        assert!(help("0.1.0", "macos").ends_with("Update other with Check for Updates in Tether's menu."));
        assert!(help("0.1.0", "linux").ends_with("Update other in a terminal with tether update."));
        assert!(help("99.0.0", "linux").ends_with(&format!("Update this machine {}.", update_on(std::env::consts::OS))));
        assert!(say_answer("pc", None, (ms(1), ms(1), None), true, "directly").help.is_some());
    }

    #[test]
    fn a_machine_that_is_away_says_since_when() {
        let at = |ago: u64| Ok(Some(Listed { at: names::now() - ago, relay: true }));
        assert!(say_away("pc", at(3 * 3600 + 5)).text.contains("last online 3 hours ago"));
        assert!(say_away("pc", at(60)).text.contains("cannot be reached"));
        assert!(say_away("pc", Ok(None)).text.contains("not online"));
        assert!(say_away("pc", at(60)).help.unwrap().contains("menu Devices"));
        assert!(say_away("pc", Err(Trouble::Silent)).help.unwrap().contains("see above"));
        assert_eq!([ago(5), ago(1500), ago(3600), ago(200_000)], ["1 minute", "25 minutes", "1 hour", "2 days"]);
    }

    #[test]
    fn the_command_gets_its_lines_from_the_tether_that_is_online() {
        let dir = temp_dir("check-carry");
        assert_eq!(carry(&dir, None), None);
        // A window that is not online, and the service beside it.
        let (window, service) = (crate::ask::Asks::default(), crate::ask::Asks::default());
        window.on_room(|_, what| take(what).unwrap());
        window.listen(&dir, "k".into()).unwrap();
        assert_eq!(carry(&dir, None), None);
        let lines = vec![line(true, "one", ""), line(None, "two", "three")];
        let said = lines.clone();
        service.on_room(move |_, what| {
            assert_eq!((&what["op"], &what["only"]), (&json!("check"), &json!("pc")));
            (serde_json::to_string(&said).unwrap(), false)
        });
        service.listen(&dir.join(lent::PLACE), "k".into()).unwrap();
        assert_eq!(carry(&dir, Some("pc")), Some(lines));
        assert!(take(&json!({ "op": "who" })).is_none());
    }
}
