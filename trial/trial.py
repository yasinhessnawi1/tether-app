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
                last = [o["kind"], v.get("type"), str(v.get("promptId"))[:4]]
                if v.get("promptId") == d.get("prompt_id"):
                    own.append([o["kind"], v.get("type"), v.get("timestamp"), bool(v.get("forkedFrom"))])
    except Exception as e:
        return repr(e)
    return {"own": own, "last": last, "lines": n}
def waits():
    import time
    t = time.time()
    while time.time() - t < 8:
        l = look(d["transcript_path"])
        if isinstance(l, dict) and l["own"]:
            break
        time.sleep(0.01)
    first = round((time.time() - t) * 1000)
    time.sleep(0.5)
    l = look(d["transcript_path"])
    return [first, l["own"][-3:] if isinstance(l, dict) else l, len(l["own"]) if isinstance(l, dict) else 0]
if name in ("UserPromptSubmit", "PreToolUse"):
    open(r + "/hooks.jsonl", "a").write(json.dumps({"event": name, "id": str(d.get("prompt_id"))[:4], "what": d.get("prompt") or d["tool_input"].get("command") or "agent", "agent": d.get("agent_id"), "at": __import__("datetime").datetime.utcnow().isoformat(), "file": os.path.basename(d["transcript_path"])[:8], "sees": waits() if name == "PreToolUse" else None}) + "\\n")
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
s.give(do="submit", text="P-A " + run("true given"))
time.sleep(4)
s.says(run("true typed-2"))
time.sleep(4)
s.give(do="submit", text="P-B " + run("true given-2"))
time.sleep(4)
tell(s, "A four turns")
for n in range(5):
    s.keys("\x1b[A", wait=0.3)
    print("  up", n + 1, repr(s.box()))
s.keys("\x05\x15")
s.says("/rewind")
time.sleep(2)
print(s.shows())
s.keys("\x1b[A", "\r")
time.sleep(1)
print(s.shows())
s.keys("\r")
time.sleep(3)
tell(s, "B gone back before typed-2")
print(s.shows())
s.keys("\x05\x15")
s.give(do="submit", text="P-C " + run("true given-after-going-back"))
time.sleep(4)
tell(s, "B2 the mod after it")
s.ends()
for n, (what, first) in enumerate((("the mod", True), ("the person", False))):
    BASE[0] += 1000
    s = Session("--resume", ONE, "--fork-session", *MORE)
    if first:
        s.give(do="submit", text="P-D " + run("true first-in-a-fork-given"))
    else:
        s.says(run("true first-in-a-fork-typed"))
    time.sleep(5)
    tell(s, "C a fork, first " + what)
    s.ends()
BASE[0] += 1000
s = Session("--resume", ONE, *MORE)
s.says("/branch")
time.sleep(4)
s.give(do="submit", text="P-E " + run("true given-after-branch"))
time.sleep(4)
tell(s, "D after /branch, first the mod")
s.says("/branch")
time.sleep(4)
s.says(run("true typed-after-branch"))
time.sleep(4)
tell(s, "D2 after /branch, first the person")
s.ends()
BASE[0] += 1000
os.makedirs(ROOT + "/other", exist_ok=True)
shutil.copy(ROOT + "/.claude.json", ROOT + "/other/.claude.json")
shutil.copytree(ROOT + "/.claude/projects", ROOT + "/other/projects")
ENV["CLAUDE_CONFIG_DIR"] = ROOT + "/other"
s = Session("--resume", ONE, *MORE)
s.give(do="submit", text="P-F " + run("true given-in-another-account"))
time.sleep(4)
s.says(run("true typed-in-another-account"))
time.sleep(4)
tell(s, "E under another account")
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
