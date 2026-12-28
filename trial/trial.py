"""What becomes of a prompt that a mod hands to the real Claude Code. For a trial only."""
import fcntl, glob, json, os, pty, shutil, struct, subprocess, sys, tempfile, termios, threading, time
import pyte

HERE = os.path.dirname(os.path.abspath(__file__))
CLAUDE = os.environ["TETHER_REAL_CLAUDE"]
KEY = "sk-ant-api03-made-up-for-a-test-0000000000000000000000000000"
ROOT = os.path.realpath(tempfile.mkdtemp(prefix="trial-", dir="/tmp"))
WORK = ROOT + "/work"
os.makedirs(WORK)
model = subprocess.Popen(["python3", HERE + "/../src-tauri/tests/fixtures/bin/scripted-model", ROOT + "/model.jsonl"], stdout=subprocess.PIPE, text=True)
PORT = model.stdout.readline().strip()
json.dump({"hasCompletedOnboarding": True, "theme": "dark", "customApiKeyResponses": {"approved": [KEY[-20:]], "rejected": []}, "projects": {WORK: {"hasTrustDialogAccepted": True}}}, open(ROOT + "/.claude.json", "w"))
hook = ROOT + "/hook.py"
open(hook, "w").write("""import json, os, sys
d = json.load(sys.stdin)
r = os.environ["TRIAL_DIR"]
name = d["hook_event_name"]
def look(path):
    own, last, n = [], None, 0
    try:
        for l in open(path):
            v = json.loads(l)
            n += 1
            o = v.get("origin") or ((v.get("attachment") or {}).get("origin") if isinstance(v.get("attachment"), dict) else None)
            if o:
                last = [o, v.get("type"), str(v.get("promptId"))[:4]]
                if v.get("promptId") == d.get("prompt_id"):
                    own.append([o, v.get("type"), v.get("promptSource")])
    except Exception as e:
        return repr(e)
    return {"own": own, "last": last, "lines": n}
if name in ("UserPromptSubmit", "PreToolUse"):
    open(r + "/hooks.jsonl", "a").write(json.dumps({"event": name, "id": str(d.get("prompt_id"))[:4], "what": d.get("prompt") or d["tool_input"].get("command") or "agent", "agent": d.get("agent_id"), "source": d.get("source"), "file": os.path.basename(d["transcript_path"])[:8], "sees": look(d["transcript_path"])}) + "\\n")
if d["hook_event_name"] == "UserPromptSubmit" and os.path.exists(r + "/block"):
    print(json.dumps({"decision": "block", "reason": "Held.", "hookSpecificOutput": {"hookEventName": "UserPromptSubmit", "suppressOriginalPrompt": True}}))
""")
one = [{"matcher": "", "hooks": [{"type": "command", "command": "python3 " + hook, "timeout": 20}]}]
SETTINGS = json.dumps({"hooks": {k: one for k in ("UserPromptSubmit", "PreToolUse", "SessionStart", "Stop", "Interrupt", "PostCompact")}})
ENV = {k: v for k, v in os.environ.items() if k in ("PATH", "LANG")}
ENV |= {"HOME": ROOT, "SHELL": "/bin/sh", "TERM": "xterm-256color", "TRIAL_DIR": ROOT, "ANTHROPIC_BASE_URL": "http://127.0.0.1:" + PORT, "ANTHROPIC_API_KEY": KEY, "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1", "DISABLE_AUTOUPDATER": "1", "ENABLE_TOOL_SEARCH": "false"}


def lines(name):
    try:
        return [json.loads(l) for l in open(ROOT + "/" + name) if l.strip()]
    except FileNotFoundError:
        return []


def mod():
    for _ in range(20):
        try:
            return json.load(open(ROOT + "/mod.json"))
        except Exception:
            time.sleep(0.05)
    return []


class Session:
    order = 0

    def __init__(self, *more):
        self.screen = pyte.Screen(140, 50)
        self.stream = pyte.ByteStream(self.screen)
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.chdir(WORK)
            os.execve(CLAUDE, [CLAUDE, "--plugin-dir", HERE + "/mod", "--settings", SETTINGS, "--debug-file", ROOT + "/debug.txt", *more], ENV)
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", 50, 140, 0, 0))
        self.lock = threading.Lock()
        threading.Thread(target=self.reads, daemon=True).start()
        time.sleep(8)

    def reads(self):
        while True:
            try:
                data = os.read(self.fd, 65536)
            except OSError:
                return
            with self.lock:
                try:
                    self.stream.feed(data)
                except Exception:
                    pass
            for ask, answer in ((b"\x1b[c", b"\x1b[?62;c"), (b"\x1b[>0q", b"\x1bP>|trial\x1b\\"), (b"\x1b[6n", b"\x1b[1;1R")):
                if ask in data:
                    os.write(self.fd, answer)

    def shows(self):
        with self.lock:
            return "\n".join("   | " + l.rstrip() for l in self.screen.display if l.strip())

    def keys(self, *all, wait=0.7):
        for k in all:
            os.write(self.fd, k.encode())
            time.sleep(wait)

    def says(self, text):
        self.keys(text, "\r")

    def give(self, **order):
        Session.order += 1
        n = Session.order + BASE[0]
        json.dump({"n": n, **order}, open(ROOT + "/order.tmp", "w"))
        os.replace(ROOT + "/order.tmp", ROOT + "/order.json")
        time.sleep(1)
        return n

    def box(self):
        n = self.give(do="read")
        for _ in range(30):
            for m in mod():
                if m.get("n") == n and "box" in m:
                    return m["box"]
            time.sleep(0.1)
        return "(nobody says)"

    def ends(self):
        os.close(self.fd)
        try:
            os.kill(self.pid, 15)
        except ProcessLookupError:
            pass
        time.sleep(2)


BASE = [0]
seen = {"mod": 0, "hooks": 0, "model": 0}


def tell(s, title):
    """All that has come since the last time."""
    print("\n=== " + title)
    m, h, l = mod(), lines("hooks.jsonl"), lines("model.jsonl")
    if len(m) < seen["mod"]:
        seen["mod"] = 0
    for x in m[seen["mod"]:]:
        if "box" not in x:
            print("  mod  ", json.dumps(x)[:300])
    for x in h[seen["hooks"]:]:
        print("  hook ", json.dumps({k: v for k, v in x.items() if k not in ("cwd", "transcript_path", "session_id")})[:420])
    for x in l[seen["model"]:]:
        print("  model", json.dumps(x["new"])[:600])
    seen.update(mod=len(m), hooks=len(h), model=len(l))
    print("  box  ", repr(s.box()))
    seen["mod"] = len(mod())


def scene(f):
    try:
        f()
    except Exception as e:
        print("!!", f.__name__, repr(e))


ONE = "11111111-1111-4111-8111-111111111111"
MORE = ["--permission-mode", "default", "--allowed-tools", "Bash,Agent"]


def run(*all):
    return "Run these: " + json.dumps(list(all))


s = Session(*MORE, "--session-id", ONE)
s.says(run("true typed"))
time.sleep(4)
tell(s, "A typed")
s.give(do="submit", text="P " + run("true given"))
time.sleep(4)
tell(s, "B given by the mod")
s.give(do="submit", text="P " + run("sleep 5; true p1", "sleep 5; true p2", "true p3"))
time.sleep(2)
s.says(run("sleep 3; true mine-into-it", "true mine-2"))
time.sleep(18)
tell(s, "C the person writes into the turn of the mod")
s.says(run("sleep 5; true m1", "sleep 5; true m2", "true m3"))
time.sleep(2)
s.give(do="submit", text="P " + run("true waited"))
time.sleep(18)
tell(s, "D the mod gives one while the person's turn runs")
s.says(run("sleep 5; true n1", "sleep 5; true n2", "true n3"))
time.sleep(2)
s.give(do="submit", text="P " + run("true went-into", "true went-into-2"), wait=False)
time.sleep(18)
tell(s, "D2 the same, into it")
s.says("word by word")
time.sleep(2)
s.says(run("true typed-queued"))
time.sleep(38)
tell(s, "E the person's waits for a turn without commands")
s.give(do="submit", text="P word by word")
time.sleep(2)
s.says(run("true typed-behind-p"))
time.sleep(38)
tell(s, "E2 the person's waits for a turn of the mod")
s.give(do="submit", text="P " + run("BG sleep 6"))
time.sleep(14)
tell(s, "F a background command of the mod's turn ends")
s.says(run("BG sleep 6"))
time.sleep(14)
tell(s, "F2 the same of the person's")
s.give(do="submit", text="P " + run("BG sleep 8"))
time.sleep(4)
s.says("a word of mine")
time.sleep(12)
tell(s, "F3 it was the mod's, and ends after a turn of the person")
s.give(do="submit", text="P " + run("AGENT true child-of-p", "true p-after-child"))
time.sleep(12)
tell(s, "G a helper in the mod's turn")
s.give(do="submit", text="P " + run("BG AGENT sleep 8; true late-child-1; true late-child-2"))
time.sleep(4)
s.says(run("true mine-meanwhile"))
time.sleep(18)
tell(s, "G2 a helper of the mod's turn outlives it, and the person has written")
s.give(do="submit", text="P think first")
time.sleep(2)
s.keys("\x1b")
time.sleep(2)
s.give(do="submit", text="P " + run("true after-escape"))
time.sleep(4)
tell(s, "K after Escape")
s.ends()
BASE[0] = 1000
s = Session("--resume", ONE, *MORE)
s.give(do="submit", text="P " + run("true after-escape-and-resume"))
time.sleep(4)
tell(s, "K2 after Escape and a new start")
s.says("/clear")
time.sleep(3)
s.give(do="submit", text="P " + run("true after-clear"))
time.sleep(4)
tell(s, "K3 after /clear")
s.ends()
BASE[0] = 2000
s = Session("--resume", ONE, "--fork-session", *MORE)
s.says(run("true typed-in-a-fork"))
time.sleep(4)
tell(s, "H a fork")
s.give(do="submit", text="P " + run("true given-in-a-fork"))
time.sleep(4)
tell(s, "H2 a fork")
s.ends()
BASE[0] = 3000
s = Session(*MORE, "--", run("true first-words"))
time.sleep(4)
tell(s, "I first words of the program")
s.ends()
BASE[0] = 4000
os.rename(WORK + "/../order.json", WORK + "/../order.old")
Session.order += 1
json.dump({"n": Session.order + BASE[0], "do": "submit", "text": "P " + run("true at-once")}, open(ROOT + "/order.json", "w"))
s = Session(*MORE)
time.sleep(4)
tell(s, "J given while the program starts")
s.ends()
for f in glob.glob(ROOT + "/.claude/projects/*/*.jsonl"):
    print(f[-50:])
    for l in open(f):
        v = json.loads(l)
        if v.get("origin") or "origin" in json.dumps(v.get("attachment") or {}) or v.get("forkedFrom"):
            print("  ", json.dumps({k: v.get(k) for k in v if k in ("type", "origin", "promptSource", "promptId", "attachment", "message", "forkedFrom", "timestamp")})[:360])
model.kill()
print("\n".join(l[:300] for l in open(ROOT + "/debug.txt") if "tether:" in l.lower() or "plugin" in l.lower() and "rror" in l)[:6000])
shutil.rmtree(ROOT, ignore_errors=True)
