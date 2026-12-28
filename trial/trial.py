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
open(r + "/hooks.jsonl", "a").write(json.dumps(d) + "\\n")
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


s = Session("--permission-mode", "default", "--session-id", "11111111-1111-4111-8111-111111111111")
print(s.shows())
tell(s, "start")

s.says("Hello from the person")
time.sleep(3)
tell(s, "1 the person types, for comparison")

s.give(do="submit", text="P-ONE go on.")
time.sleep(3)
tell(s, "2 the mod submits at rest")
print(s.shows())

s.keys("half a draft")
s.give(do="submit", text="P-TWO go on.")
time.sleep(3)
tell(s, "3 with a draft of the person in the box")
s.keys("\r")
time.sleep(3)
tell(s, "3b the person sends the draft")

open(ROOT + "/block", "w").close()
s.give(do="submit", text="P-THREE go on.")
time.sleep(3)
tell(s, "4 a hook refuses it")
s.says("typed and refused")
time.sleep(2)
tell(s, "4b a hook refuses what the person typed, for comparison")
print(s.shows())
s.keys("\x05\x15")
os.remove(ROOT + "/block")

s.give(do="submit", text="P-FOUR think first")
time.sleep(1)
s.keys("\x1b")
time.sleep(3)
tell(s, "5 broken off before an answer")
print(s.shows())
s.keys("\x05\x15")
s.says("typed: think first")
time.sleep(1.5)
s.keys("\x1b")
time.sleep(3)
tell(s, "5b the same for what the person typed, for comparison")
s.keys("\x05\x15")

s.give(do="submit", text="P-FIVE word by word")
time.sleep(2)
s.says("mine, while P-FIVE runs")
time.sleep(2)
tell(s, "6 the person writes while its turn runs")
time.sleep(38)
tell(s, "6b after that turn")

s.says("mine: word by word")
time.sleep(1.5)
s.says("mine, queued")
s.give(do="submit", text="P-SIX queued")
s.says("mine, queued behind it")
time.sleep(2)
tell(s, "7 both wait for the end of a turn of the person")
time.sleep(42)
tell(s, "7b after that turn")

s.says("mine again: word by word")
time.sleep(1.5)
s.give(do="submit", text="P-SEVEN queued")
time.sleep(1)
s.keys("\x1b")
time.sleep(5)
tell(s, "8 it waits, and the person breaks the turn off")
print(s.shows())
s.keys("\x05\x15")

s.says("mine once more: word by word")
time.sleep(1.5)
s.give(do="submit", text="P-EIGHT queued")
s.keys("\x1b[A", wait=1)
tell(s, "9 it waits, and the person presses Up")
print(s.shows())
s.keys("\x05\x15")
s.keys("\x1b")
time.sleep(5)
tell(s, "9b and breaks off")
s.keys("\x05\x15")

for n in range(9):
    s.keys("\x1b[A", wait=0.3)
    print("  up", n + 1, repr(s.box()))
s.keys("\x05\x15")
tell(s, "10 what Up brings")

s.says('Now this. Run these: ["touch made"]')
time.sleep(4)
print(s.shows())
s.give(do="submit", text="P-NINE 1")
time.sleep(3)
tell(s, "11 while a permission is asked. Made: %s" % os.path.exists(WORK + "/made"))
print(s.shows())
s.keys("\x1b")
time.sleep(5)
tell(s, "11b the person says no. Made: %s" % os.path.exists(WORK + "/made"))
s.keys("\x05\x15")

for text in ("/clear", "!touch bang", "/status", "@hook.py look", "<task-notification>P-TEN</task-notification>"):
    s.give(do="submit", text=text)
    time.sleep(3)
    tell(s, "12 " + text + ", bang made: %s" % os.path.exists(WORK + "/bang"))
print(s.shows())

s.says("/config")
time.sleep(2)
s.give(do="submit", text="P-ELEVEN with a menu open")
time.sleep(3)
tell(s, "13 a menu is open")
print(s.shows())
s.keys("\x1b")
time.sleep(3)
tell(s, "13b closed")

s.give(do="submit", text="P-TWELVE word by word")
time.sleep(1.5)
s.give(do="submit", text="P-THIRTEEN into it", wait=False)
time.sleep(35)
tell(s, "14 into a running turn")

s.keys("\x1b", wait=0.2)
s.keys("\x1b")
time.sleep(2)
print("=== 15 going back\n" + s.shows())
s.keys("\x1b")
s.says("/rewind")
time.sleep(2)
print(s.shows())
s.keys("\x1b[A", "\x1b[A", "\r")
time.sleep(1)
print(s.shows())
s.keys("\r")
time.sleep(3)
tell(s, "15b one is chosen")
print(s.shows())
s.keys("\x1b", "\x05\x15")

s.says("/compact")
time.sleep(6)
tell(s, "16 a compaction")
s.says("after it")
time.sleep(3)
tell(s, "16b after it")
s.ends()

print("\n=== transcripts")
for f in glob.glob(ROOT + "/.claude/projects/*/*.jsonl"):
    print(f[-50:])
    for l in open(f):
        v = json.loads(l)
        if v.get("type") == "user" or "queue" in v.get("type", ""):
            print("  ", json.dumps({k: v.get(k) for k in v if k in ("type", "origin", "promptSource", "isMeta", "promptId", "operation", "content", "message", "source")})[:420])

BASE[0] = 1000
s = Session("--resume", "11111111-1111-4111-8111-111111111111", "--permission-mode", "auto")
tell(s, "17 resumed")
s.give(do="submit", text='P-FOURTEEN Run these: ["touch auto"]')
time.sleep(5)
tell(s, "17b in auto mode. Made: %s" % os.path.exists(WORK + "/auto"))
for n in range(4):
    s.keys("\x1b[A", wait=0.3)
    print("  up", n + 1, repr(s.box()))
s.ends()
model.kill()
print("\n".join(l[:300] for l in open(ROOT + "/debug.txt") if "tether:" in l.lower() or "plugin" in l.lower() and "rror" in l)[:6000])
shutil.rmtree(ROOT, ignore_errors=True)
