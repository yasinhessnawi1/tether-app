"""The made-up home of the window run: accounts, sessions, projects, and what the persona was told.

    window-home.py <home> <Tether's own folder in it> <file for the process ids it starts>

Two of the sessions run, in processes that only sleep: whoever calls this ends them. It says how many sessions there are."""
import hashlib, json, os, re, subprocess, sys, time

home, own, alive = sys.argv[1:]
WINDOWS = os.name == "nt"
main, studio, evening = home + "/.claude", home + "/.accountdeck/claude/claude-studio", home + "/.accountdeck/claude/claude-evening"
garden, tide, bread = (home + "/code/" + n for n in ("garden-map", "tide-table", "bread-book"))


def write(path, text, how="w"):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, how, encoding="utf-8", newline="\n") as f:
        f.write(text)


def flat(v):
    return json.dumps(v, separators=(",", ":"), ensure_ascii=False)


def native(path):
    """As Claude writes a folder on this system."""
    return path.replace("/", "\\") if WINDOWS else path


def encoded(path):
    return re.sub("[^A-Za-z0-9]", "-", native(path))


def age(path, minutes):
    at = time.time() - minutes * 60
    os.utime(path, (at, at))


count = 0


def session(account, folder, minutes, title):
    global count
    count += 1
    id = "aaaaaaaa-0000-4000-8000-%012d" % count
    file = "%s/projects/%s/%s.jsonl" % (account, encoded(folder), id)
    write(file, flat({"type": "user", "message": {"role": "user", "content": title}, "cwd": native(folder), "gitBranch": "main"}) + "\n" + flat({"type": "ai-title", "aiTitle": title}) + "\n")
    age(file, minutes)
    return id, file


def runs(id, account, folder, status, since=None):
    """This session is live, in a process of ours."""
    quiet = {"stdin": subprocess.DEVNULL, "stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
    pid = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(7200)"], **quiet).pid
    write(alive, "%d\n" % pid, "a")
    more = {} if since is None else {"statusUpdatedAt": int(time.time() - since * 60) * 1000}
    write("%s/sessions/%d.json" % (account, pid), flat({"pid": pid, "sessionId": id, "cwd": native(folder), "kind": "interactive", "status": status, **more}) + "\n")


for a in (main, studio, evening):
    for d in ("/projects", "/sessions"):
        os.makedirs(a + d, exist_ok=True)
deck = [("main", "Main", "~/.claude"), ("studio", "Studio", studio), ("evening", "Evening", evening)]
write(home + "/.accountdeck/state.json", flat({"active": {"claude": "main"}, "accounts": [{"service": "claude", "id": i, "name": n, "dir": d} for i, n, d in deck]}) + "\n")
for account, mail, plan in ((main, "main@example.test", "max"), (studio, "studio@example.test", "pro")):
    write("%s/.fake-logins/%s.json" % (home, re.sub("[/:]", "%", account)), json.dumps({"loggedIn": True, "authMethod": "claude.ai", "email": mail, "orgName": "", "subscriptionType": plan}) + "\n")

write(garden + "/.git/config", '[remote "origin"]\n\turl = https://github.com/example-org/garden-map.git\n')
write(garden + "/.git/HEAD", "ref: refs/heads/main\n")
write(garden + "/README.md", """# Garden map

A plan of the beds, drawn from one table.

| Bed | Plant | Row |
|---|---|--:|
| North | Beans | 3 |
| South | Kale | 5 |

```js
// one colour for each plant
export const colour = (plant) => palette[plant] ?? "grey";
```

- [x] Beds
- [ ] Legend
""")
write(garden + "/beds.csv", "bed,plant,row\nnorth,beans,3\nsouth,kale,5\n")
write(garden + "/src/beds.js", 'export const beds = ["north", "south"];\n')
write(garden + "/.docs/STATE.md", "# Where it stands\n\nThe beds are drawn. The legend is next.\n")
write(tide + "/README.md", "# Tide table\n")
write(bread + "/README.md", "# Bread book\n")

session(main, garden, 12, "Draw the garden map")
session(main, garden, 45, "Give every plant its colour")
runs(session(studio, tide, 2, "Read the tide table")[0], studio, tide, "waiting", 5)
runs(session(studio, tide, 1, "Check the harbour times")[0], studio, tide, "busy")
_, file = session(main, bread, 90, "Sort the bread book by flour")
limit = {"status": "rejected", "resetsAt": int(time.time()) + 7200, "rateLimitType": "five_hour"}
stopped = {"type": "assistant", "error": "rate_limit", "isApiErrorMessage": True, "isSidechain": False, "timestamp": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time() - 5400)), "quotaLimits": limit,
           "message": {"model": "<synthetic>", "content": [{"type": "text", "text": "You've hit your 5-hour limit"}]}}
write(file, flat(stopped) + "\n", "a")
age(file, 90)
session(main, home + "/code/old-shed", 200, "Plan the shed")
for t in ("Name the beds", "Count the rows", "Pick a font for the legend", "Print it on one page", "A smaller map for the phone", "Move the compost", "Which beans, and when"):
    session(main, garden, count * 300, t)
for t in ("Knead less, wait longer", "A table of ovens"):
    session(studio, bread, count * 400, t)

# Something Claude remembers.
notes = "%s/projects/%s/memory" % (main, encoded(garden))
for name, kind, says, text in (("colours", "feedback", "One colour for each plant", "Never two greens side by side. See [[beds]]."),
                               ("beds", "project", "The beds lie north and south", "Drawn from one table. See [[colours]] and [[legend]].")):
    write("%s/%s.md" % (notes, name), '---\nname: %s\ndescription: "%s"\nmetadata:\n  type: %s\n---\n\n%s\n' % (name, says, kind, text))
write(notes + "/MEMORY.md", "- [Colours](colours.md)\n- [Beds](beds.md)\n")

# What somebody and the persona said before, with one note. Nobody is set up there yet.
place, account = own + "/persona", studio
session, now = "bbbbbbbb-0000-4000-8000-000000000001", int(time.time() * 1000)
sha = lambda t: hashlib.sha256(t.encode()).hexdigest()
mark = lambda line: sha("window\n" + sha("window\nvarde\n" + line))[:32]
write(place + "/key", "window")
# How the stand-in for its Claude answers.
write(place + "/mode", "grows")
# The first answer has all that an answer can have.
marks = """## The legend comes next

The beds are drawn, and **their colours** wait for you [q-12ab]. "Name the beds" says it is done and shows no proof [s-41c0].

- **Seen:** twelve beds in `beds.csv`
- **Not seen:** a print on paper, says [d-1111]
  1. one page for the shed
  2. one for the phone

| Bed | Plant | Rows |
|---|---|--:|
| North 1 | **Beans** | 4 |
| South 2 | Kale [s-41c0] | 11 |

```ts
const beds = rows.filter((r) => r.kind === "bed");
```

How a legend is read stands in [the guide](https://example.com/guide/legend). Both wait for one answer [q-12ab, d-1111]."""
names = {"d-1111": "docs/STATE.md in garden-map", "q-12ab": "Which colour do the beds get, now that all twelve of them are on the map?", "s-41c0": "Name the beds"}
said = [("The beds lie north and south. What comes next?", marks),
        ("The code of the greenhouse is 4711.", "I will remember the code."),
        ("That was too long for me. Use small words.", "I will. The legend is next.")]
lines = [{"w": "a", "t": "talk", "at": now - 1200000, "session": session, "account": account, "instructions": "x", "open": []}]
for n, (typed, answer) in enumerate(said, 1):
    at = now - 1200000 + n * 60000
    lines += [{"w": "a", "t": "turn", "n": n, "at": at, "speaker": "owner", "parts": [{"typed": typed}]},
              {"w": "a", "t": "sent", "n": n, "at": at + 1000, "session": session, "speaker": "owner"},
              {"w": "a", "t": "answer", "n": n, "at": at + 9000, "text": answer, **({"names": names} if answer == marks else {}), "end": "answered"}]
write(place + "/talks/varde.jsonl", "".join(line[:-1] + ',"m":"' + mark(line) + '"}\n' for line in map(flat, lines)))
turn = "t-%d-%s" % (at, mark(flat([typed]))[:8])
note = {"id": "k-0000000001-0000000001", "quote": "Use small words.", "text": "Small words, short answers", "open": [], "turn": turn, "place": {"part": 0, "from": 26, "to": 42}, "at": at, "since": at, "days": ["2026-01-01"], "is": "tried"}
notes = json.dumps({"notes": [note]}, indent=2)
write(place + "/notes.json", notes)
# A keeper that is no more has left two lines for the one above. Its project is known, and has no tick.
project = "p-0000000a"
known = json.dumps({project: {"name": "garden-map", "folders": {"local": [garden]}, "names": [], "seen": now}}, indent=2)
left = lambda n, kind, text: {"id": "m-000000000%d" % n, "from": project, "kind": kind, "text": text, "at": at + n * 60000, "turn": "t-%d-0000000%d" % (n, n), "told": None}
passed = json.dumps({"notes": [left(1, "done", "The legend is drawn. Nobody has looked at it on paper yet."), left(2, "doubt", "The table says twelve beds and the map shows eleven.")]}, indent=2)
write(place + "/projects.json", known)
write(place + "/passed.json", passed)
write(place + "/counted.json", json.dumps({"until": 0, "days": {time.strftime("%Y-%m-%d"): {"messages": {"auto": 38, "plan": 4}, "pushes": 6, "stops": {"permission": 3, "question": 2, "tasks": 4, "unclear": 5}, "away": {"fine": 19800, "tight": 3600, "asleep": 12600}}}}))
write(place + "/accepted.json", json.dumps({"notes.json": notes, "projects.json": known, "passed.json": passed}))
folder = account + "/projects/" + encoded(place + "/home")
write(folder + "/" + session + ".jsonl", "{}\n")
print(count)
