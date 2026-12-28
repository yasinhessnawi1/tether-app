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
if name in ("SubagentStart", "SessionStart"):
    open(r + "/hooks.jsonl", "a").write(json.dumps(d) + "\\n")
if name == "PreToolUse" and d.get("agent_id"):
    import glob
    for f in glob.glob(d["transcript_path"][:-6] + "/**/*" + d["agent_id"] + "*", recursive=True):
        l = [json.loads(x) for x in open(f) if x.startswith("{")] if f.endswith("l") else open(f).read()[:300]
        first = [{k: str(v.get(k))[:160] for k in ("type", "promptId", "agentId", "isSidechain", "origin", "timestamp", "message", "parentUuid", "sessionId")} for v in l[:2]] if f.endswith("l") else l
        open(r + "/hooks.jsonl", "a").write(json.dumps({"helper": f[len(d["transcript_path"]) - 6:], "first": first}) + "\\n")
if name in ("UserPromptSubmit", "PreToolUse"):
    open(r + "/hooks.jsonl", "a").write(json.dumps({"event": name, "id": str(d.get("prompt_id"))[:4], "what": d.get("prompt") or d["tool_input"].get("command") or "agent", "agent": d.get("agent_id"), "keys": sorted(d), "at": __import__("datetime").datetime.utcnow().isoformat(), "file": os.path.basename(d["transcript_path"])[:8], "sees": waits() if name == "PreToolUse" else None}) + "\\n")
if d["hook_event_name"] == "UserPromptSubmit" and os.path.exists(r + "/block"):
    print(json.dumps({"decision": "block", "reason": "Held.", "hookSpecificOutput": {"hookEventName": "UserPromptSubmit", "suppressOriginalPrompt": True}}))
""")
one = [{"matcher": "", "hooks": [{"type": "command", "command": "python3 " + hook, "timeout": 20}]}]
SETTINGS = json.dumps({"hooks": {k: one for k in ("UserPromptSubmit", "PreToolUse", "SubagentStart", "SessionStart", "Stop", "Interrupt", "PostCompact")}})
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
        print("  hook ", json.dumps({k: v for k, v in x.items() if k not in ("cwd", "transcript_path", "session_id")})[:900])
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


ASK = ROOT + "/ask.py"
open(ASK, "w").write("""import json, os, sys
sys.stdin.read()
f = os.environ["TRIAL_DIR"] + "/no"
if os.path.exists(f):
    print(json.dumps({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": json.load(open(f))}}))
""")
a = json.loads(SETTINGS)
a["hooks"]["PermissionRequest"] = [{"matcher": "", "hooks": [{"type": "command", "command": "python3 " + ASK, "timeout": 20}]}]
SETTINGS = json.dumps(a)
def no(title, decision, keys=()):
    if decision:
        json.dump(decision, open(ROOT + "/no", "w"))
    elif os.path.exists(ROOT + "/no"):
        os.remove(ROOT + "/no")
    print("=== " + title)
    s.says(title + " " + run("mkdir " + title))
    time.sleep(4)
    if not decision:
        print(s.shows()[-900:])
    s.keys(*keys)
    time.sleep(3)
s = Session("--permission-mode", "default", "--session-id", ONE)
no("N1-card-no", {"behavior": "deny", "message": "The user said no."})
no("N2-card-words", {"behavior": "deny", "message": "Not like this, use a branch"})
no("N3-card-stop", {"behavior": "deny", "message": "The user said no, and wants you to stop.", "interrupt": True})
no("N4-key-escape", None, ["\x1b"])
no("N5-key-digit", None, ["3"])
no("N6-key-digit-words", None, ["\x1b[B", "\x1b[B", "\t", "use a branch", "\r"])
no("N7-allowed", {"behavior": "allow"})
s.ends()
for f in glob.glob(ROOT + "/.claude/projects/*/*.jsonl"):
    for l in open(f):
        v = json.loads(l)
        if v.get("type") == "user":
            print("  ", json.dumps({k: v.get(k) for k in v if k not in ("parentUuid", "cwd", "gitBranch", "version", "sessionId", "uuid", "userType", "entrypoint", "slug")})[:900])
sys.exit()
for f in glob.glob(ROOT + "/.claude/projects/*/*.jsonl"):
    print(f[-50:])
    for l in open(f):
        v = json.loads(l)
        if v.get("origin") or "origin" in json.dumps(v.get("attachment") or {}) or v.get("forkedFrom"):
            print("  ", json.dumps({k: v.get(k) for k in v if k in ("type", "origin", "promptSource", "promptId", "attachment", "message", "forkedFrom", "timestamp")})[:360])
model.kill()
print("\n".join(l[:300] for l in open(ROOT + "/debug.txt") if "tether:" in l.lower() or "plugin" in l.lower() and "rror" in l)[:6000])
shutil.rmtree(ROOT, ignore_errors=True)
