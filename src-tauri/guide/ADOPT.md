# The small `.docs` standard

For a Claude session: the owner gave you this file so that you bring your project's `.docs` into this shape and then carry on with your work. Do it now, in one go. It is one file; everything you need is in it.

## Why

The owner follows their projects through `.docs` and its dashboard, not through the code. The old workflow had grown until a session read tens of thousands of words before starting. What helped was the independent check, the evidence, and a true status page. What held Claude back was being told each step. So:

- **How you work is up to you.** Use your judgement, improvise, choose the order. General-purpose agents are the default; use a special one only where it clearly helps.
- **What counts as done is not.** It is shown to work, and the proof is written down. What is untested is listed as untested.
- **The dashboard is the same thing as the notes.** One script checks the files and builds the page from them, so neither can drift.

## The shape

| File | Holds | At most |
|---|---|---|
| `README.md` | `## Goal`, `## Never` (each rule with its reason and what keeps it), `## How we work` | 700 words |
| `STATE.md` | `Updated: YYYY-MM-DD`, then `## Now`, `## Needs you`, `## Working on`, `## Done lately`, `## Not verified`. Rewritten, never added to | 600 |
| `ROADMAP.md` | `## Now`, `## Next`, `## Later`, `## Done`: one line each, in the owner's words | 1,500 |
| `DECISIONS.md` | What still holds, one line each with a date and the reason | 2,000 |
| `MAINTENANCE.md` | Known limits: what is wrong, what it does to the owner, when it can go | 1,500 |
| `specs/<name>.md` | Only for big or risky work: `## Goal`, `## Done when` (tick boxes), `## Must not` | 1,200 each |
| `reference/` | Optional. Facts worth looking up: data, results tables, settings, options that were rejected and why | |
| `archive/` | Everything settled or replaced. Nobody has to read it | |
| `dashboard/` | `index.html` (built), `artifact-url.txt` (its address), `published.txt` | |
| `docs.py` | The check and the builder, below | |

A new session reads `README.md` and `STATE.md`, then starts. The rest is opened when needed.

The lines the script reads:

```
- **Name**: text                                       roadmap, limits
- **Name** (2026-12-22): text. Proof: what showed it   finished parts; proof and date are required
- **What was decided** (2026-12-22): why               decisions
- [ ] Something that can be seen to be true            specs
- [x] Something that is true. Proof: what showed it
```

If only the month is known, `(2026-12)` will do. An empty part says `Nothing.`, and a finished project says so under `## Now`. The first line under `## Now` is the headline of the dashboard, so write it for the owner: one plain sentence. Each line under `Needs you` says what to do and what happens if they do nothing.

## How to adopt it

**Stop and tell the owner instead of changing anything** if one of these is true:

- the project has criteria that are frozen, or published work points into `.docs`;
- it must be delivered within days;
- its own rules forbid it. They win over this guide.

1. **Look first.** Work in the main checkout, not in a worktree. Find out who else writes in `.docs` (`ListAgents`, recent file times) and tell those sessions what you are about to do. Fetch, and compare with the newest commit on the remote: a checkout can be far behind, and notes written from it would be wrong. Do not pull or switch branch for this. See which scripts, hooks, skills and dashboards read these files, and in what format.
2. **Make it possible to undo.** If neither the project nor `.docs` itself keeps a history of these files, run `git init` in `.docs` and commit everything as it is. This stays on the machine: add no remote. Unless the project tracks `.docs` on purpose, add `.docs/` to `.git/info/exclude`: it covers every worktree and cannot disappear with a pull, as a line in `.gitignore` can.
3. **Install the script.** Take it out of this file with the command under "The script".
4. **Move, never delete.** Copy the old guides, prompts, logs, closed registers and finished specs into `archive/`, keeping their names, and check that they arrived before removing the originals. A file that a script or published work reads stays where it is. An ordinary link to it is updated instead.
   Facts worth looking up go to `reference/`, not to the archive.
5. **Write the five files from what is true now.** Check claims against the code and the real system; do not copy old sentences on trust. If you cannot confirm something, put it under `Not verified`. Never invent a date or a proof: the date of the commit will do, and if only an old document claims it, write `Proof: claimed in <file>, not checked` and list it under `Not verified`.
6. **Sort the old rules.** For each "never", "always" and "must": can a test, a hook, a deny rule or CI keep it? Then propose that, and say so in `README.md`. Does it need judgement? Keep it as one plain sentence with its reason. Does it only describe a step, or the code, or an old model's mistake? Archive it. Rules that protect people, money, private data, production or evidence always stay.
7. **Shorten what every session loads.** Without a `CLAUDE.md` no session finds `.docs`, so make one if there is none. It should say little more than: read `.docs/README.md` and `.docs/STATE.md`, end each piece of work as described there, and the few facts the code does not show, such as the exact test command. Show the owner before changing a `CLAUDE.md` that other people use.
8. **Check and build:** `python3 .docs/docs.py`. Fix what it says until it ends with `ok`.
9. **Ask for one fresh look.** A general-purpose agent, given only the new files and the archive, answers: what is wrong, what important thing got lost, what can a new session not find? Fix it.
10. **Publish the page,** commit in `.docs`, and tell the owner in a few lines: what moved, what they must decide, and the words needed to start before and after.

Then go on with the work you had.

### If the notes live somewhere else

Look at whether the project's git tracks the folder (`git ls-files docs | head`).

- **It does not track it**, so `docs/` is the same private folder under another name. Keep the name, since scripts and sessions use it, and read `docs` wherever this guide says `.docs`. Then add a link, so that Tether finds it: `ln -s docs .docs`, and put `.docs` (without a slash) in `.git/info/exclude`.
- **It tracks it**, so others may read it. Make `.docs` beside it for the owner's own view: goal, state, roadmap, decisions, limits. Leave `docs/` where it is and link to it instead of copying.

### If the project already has a dashboard

Do not replace it, and do not change its address: the owner knows it. It probably reads registers in an exact format. List the files it reads in `dashboard/keep.txt`, one name per line, and leave their format alone; the script then only watches their length. Use `python3 .docs/docs.py check` instead of the full build, keep the old dashboard's own check passing, and tell the owner that a simpler page is available if they want it.

### Publishing

Publish `dashboard/index.html` as a private Claude artifact, using the owner's account that should see it. Save the address in `dashboard/artifact-url.txt`, the address alone on one line, so that Tether's Dashboard button finds it. Then run `python3 .docs/docs.py published`. Always publish to the same address again. Never share it: only the owner does that. Leave secrets, customer data and private details about people out of the files, since the page shows them.

## Every day after

At the end of each piece of work:

1. Rewrite `STATE.md`. Move finished lines on the roadmap and tick what is proven in the spec.
2. Run `python3 .docs/docs.py`. If it says a file is too long, move what is settled to `archive/`. Do not raise the limit.
3. Publish if it says the page online is older, then commit in `.docs`.

If the project has a check command, let it run `docs.py check` too, so that a false or missing status fails like a broken test. Before something big is called done, a fresh agent looks at the result without being told what to expect. It never approves its own work, and it never counts as the owner's yes.

If this standard gets in the way of good work, say so to the owner. It is meant to shrink.

## The script

Save this guide's path in `G`, stand in the project folder, and run:

```sh
G=/path/to/ADOPT.md
mkdir -p .docs/specs .docs/archive .docs/dashboard
python3 -c "import sys;t=open(sys.argv[1],encoding='utf-8').read();open('.docs/docs.py','w',encoding='utf-8').write(t.split('<!-- docs.py -->\n\`\`\`python\n')[1].split('\n\`\`\`\n<!-- end -->')[0]+'\n')" "$G"
```

<!-- docs.py -->
```python
#!/usr/bin/env python3
"""Checks .docs and builds its dashboard. Python 3.9+, nothing to install.

  python3 .docs/docs.py            check, then build dashboard/index.html
  python3 .docs/docs.py check      check only
  python3 .docs/docs.py published  note that the built page is the one online

Exit 0: fine (warnings are allowed). Exit 1: something must be fixed; the old page stays.
The page is only ever made from the files, so it cannot say anything they do not.
"""
import datetime, hashlib, html, re, subprocess, sys
from pathlib import Path

DOCS = Path(__file__).resolve().parent
OUT = DOCS / "dashboard" / "index.html"
MARK = DOCS / "dashboard" / "published.txt"
# File: the most words it may hold. What no longer matters today moves to archive/.
LIMITS = {"README.md": 700, "STATE.md": 600, "ROADMAP.md": 1500, "DECISIONS.md": 2000, "MAINTENANCE.md": 1500}
SPEC_LIMIT = 1200
STATE_PARTS = ["Now", "Needs you", "Working on", "Done lately", "Not verified"]
ROAD_PARTS = ["Now", "Next", "Later", "Done"]
SECRET = re.compile(r"gh[pousr]_[A-Za-z0-9]{30}|github_pat_\w{30}|sk-[A-Za-z0-9_-]{32}|AKIA[A-Z0-9]{16}|-----BEGIN [A-Z ]*PRIVATE KEY|xox[abp]-\w{10}"
                    r"|(?i:password|passwd|secret|api[_-]?key|token)(?:\s*=\s*[^\s<*]{6}|\s*:\s*(?=\S*\d)[^\s<*]{8})")
DAY = r"\d{4}-\d\d-\d\d"
MONTH_OR_DAY = r"\d{4}-\d\d(?:-\d\d)?"

errors, warnings = [], []


def read(name):
    p = DOCS / name
    if not p.is_file():
        errors.append(f"{name} is missing")
        return ""
    return p.read_text(encoding="utf-8")


def parts(text, name, known=None):
    """{heading: body} of the ## headings; the text above the first one is under ''."""
    out, at = {"": []}, ""
    for line in text.splitlines():
        m = re.match(r"## +(.+?)\s*$", line)
        if m:
            at = m[1]
            if at in out:
                errors.append(f"{name}: the heading '## {at}' is there twice")
            elif known and at not in known:
                errors.append(f"{name}: '## {at}' is not one of its headings ({', '.join(known)}), so the page would not show it")
            out[at] = []
        else:
            out[at].append(line)
    return {k: "\n".join(v).strip() for k, v in out.items()}


def items(name, part, body):
    """The '- ' items of a part. Any other line is an error, never skipped in silence."""
    out = []
    for line in body.splitlines():
        if line.startswith("- "):
            out.append(line[2:].strip())
        elif line.startswith("  ") and line.strip() and out:
            out[-1] += " " + line.strip()
        elif line.strip() and line.strip() != "Nothing.":
            errors.append(f"{name}, {part}: not an item ('- ' at the start): {line.strip()[:70]}")
    return out


def named(name, part, item):
    m = re.match(r"\*\*(.+?)\*\*\s*(?:\((" + MONTH_OR_DAY + r")\))?\s*:\s+(.*)", item)
    if not m:
        errors.append(f"{name}, {part}: needs '**Name**: text' or '**Name** (YYYY-MM-DD, or YYYY-MM): text': {item[:70]}")
        return None
    return {"name": m[1], "day": real_day(f"{name}, {m[1][:40]}", m[2] or ""), "text": m[3][:1].upper() + m[3][1:]}


def real_day(where, day):
    try:
        if day and datetime.date.fromisoformat(day if len(day) > 7 else day + "-01") > datetime.date.today() + datetime.timedelta(days=1):
            errors.append(f"{where}: {day} is in the future")
        return day
    except ValueError:
        errors.append(f"{where}: {day} is not a date")
        return ""


def group(name, part, body):
    return [n for n in (named(name, part, i) for i in items(name, part, body)) if n]


def need(name, got, wanted):
    for w in wanted:
        if w not in got:
            errors.append(f"{name}: the heading '## {w}' is missing")
        elif not got[w].strip():
            errors.append(f"{name}, {w}: empty. Write it, or 'Nothing.' where nothing is an answer")
    return [(w, got.get(w, "")) for w in wanted]


def proof(where, text):
    if not re.search(r"Proof:\s*\w.{3}", text):
        errors.append(f"{where}: counted as done, but has no 'Proof:' that says what showed it")


def load():
    keep_file = DOCS / "dashboard" / "keep.txt"  # files that must stay in a format of their own
    keep = set(keep_file.read_text(encoding="utf-8").split()) if keep_file.is_file() else set()
    d = {"specs": [], "decisions": [], "limits": []}
    raw = {n: read(n) for n in LIMITS}
    for n, limit in LIMITS.items():
        words = len(raw[n].split())
        if words > limit:
            (warnings if n in keep else errors).append(f"{n} has {words} words, the limit is {limit}: move what is settled to archive/")
    d["words"] = sum(len(raw[n].split()) for n in ("README.md", "STATE.md"))

    title = re.search(r"^# +(.+)$", raw["README.md"], re.M)
    d["title"] = title[1].strip() if title else DOCS.parent.name
    readme = parts(raw["README.md"], "README.md")
    d["goal"] = dict(need("README.md", readme, ["Goal", "Never", "How we work"]))["Goal"]

    state = parts(raw["STATE.md"], "STATE.md", STATE_PARTS)
    m = re.search(r"^Updated: (" + DAY + ")", state[""], re.M)
    d["updated"] = real_day("STATE.md", m[1]) if m else ""
    if not m:
        errors.append("STATE.md: needs a line 'Updated: YYYY-MM-DD' above the first heading")
    d["state"] = {}
    for part, body in need("STATE.md", state, STATE_PARTS):
        d["state"][part] = body if part == "Now" else items("STATE.md", part, body)

    for i in d["state"]["Done lately"]:
        proof("STATE.md, " + i[:40], i)
    if d["state"]["Now"].strip() == "Nothing.":
        errors.append("STATE.md, Now: this is the headline of the page: say where the project stands")

    d["road"] = {}
    if "ROADMAP.md" not in keep:
        for part, body in need("ROADMAP.md", parts(raw["ROADMAP.md"], "ROADMAP.md", ROAD_PARTS), ROAD_PARTS):
            d["road"][part] = group("ROADMAP.md", part, body)
        for i in d["road"]["Done"]:
            proof("ROADMAP.md, " + i["name"], i["text"])
            if not i["day"]:
                errors.append(f"ROADMAP.md, {i['name']}: done, but without a (YYYY-MM-DD) or (YYYY-MM)")
    if "DECISIONS.md" not in keep:
        for part, body in parts(raw["DECISIONS.md"], "DECISIONS.md").items():
            if part:
                d["decisions"] += group("DECISIONS.md", part, body)
            elif re.search(r"^- ", body, re.M):
                errors.append("DECISIONS.md: items above the first '## ' heading would not be shown")
        for i in d["decisions"]:
            if not i["day"]:
                errors.append(f"DECISIONS.md, {i['name'][:50]}: needs a (YYYY-MM-DD) or (YYYY-MM)")
        d["decisions"].sort(key=lambda i: i["day"], reverse=True)
    if "MAINTENANCE.md" not in keep:
        for part, body in parts(raw["MAINTENANCE.md"], "MAINTENANCE.md").items():
            if part:
                d["limits"] += group("MAINTENANCE.md", part, body)
            elif re.search(r"^- ", body, re.M):
                errors.append("MAINTENANCE.md: items above the first '## ' heading would not be shown")

    old = 0
    for f in sorted([*DOCS.glob("specs/*.md"), *DOCS.glob("specs/*/spec.md")]):
        name, text = str(f.relative_to(DOCS).as_posix()), f.read_text(encoding="utf-8")
        p = parts(text, name)
        if "Done when" not in p and "Goal" not in p:
            old += 1
            continue
        if len(text.split()) > SPEC_LIMIT:
            errors.append(f"{name} has {len(text.split())} words, the limit is {SPEC_LIMIT}")
        need(name, p, ["Goal", "Done when", "Must not"])
        marks = []
        for i in items(name, "Done when", p.get("Done when", "")):
            m = re.match(r"\[([ x])\] (.+)", i)
            if not m:
                errors.append(f"{name}, Done when: needs '- [ ] ' or '- [x] ': {i[:60]}")
                continue
            if m[1] == "x":
                proof(f"{name}, {m[2][:40]}", m[2])
            marks.append((m[1] == "x", m[2]))
        head = re.search(r"^# +(.+)$", text, re.M)
        d["specs"].append({"name": head[1] if head else f.stem, "goal": p.get("Goal", ""), "marks": marks})
    if old:
        warnings.append(f"{old} specs are in an older shape and are not on the page")

    for f in sorted([*DOCS.glob("*.md"), *DOCS.glob("specs/*.md")]):
        text = re.sub(r"(?s)```.*?```|`[^`\n]*`", "", f.read_text(encoding="utf-8"))
        for link in re.findall(r"\]\(([^)#\s]+)", text):
            if not re.match(r"[a-z]+:", link) and not (f.parent / link).exists():
                errors.append(f"{f.name}: the link {link} leads nowhere")
    for f in DOCS.glob("*.md"):
        if f.name not in LIMITS:
            warnings.append(f"{f.name} is not one of the five files: does it belong in specs/, reference/ or archive/?")
    if d["updated"]:
        try:
            last = subprocess.run(["git", "-C", str(DOCS.parent), "log", "--all", "-1", "--format=%cs"],
                                  capture_output=True, text=True, timeout=20).stdout.strip()
        except (OSError, subprocess.SubprocessError):
            last = ""
        if last > d["updated"]:
            warnings.append(f"STATE.md is from {d['updated']}, but the code changed on {last}")
    return d


def rich(text):
    """Escaped text with **bold**, `code` and web links. A link to a file shows as its words."""
    t = html.escape(text, quote=True)
    t = re.sub(r"`([^`]+)`", r"<code>\1</code>", t)
    t = re.sub(r"\*\*(.+?)\*\*", r"<b>\1</b>", t)
    t = re.sub(r"\[([^\]]+)\]\((https://[^)\s]+)\)", r'<a href="\2">\1</a>', t)
    return re.sub(r"\[([^\]]+)\]\([^)]*\)", r"\1", t)


def split_proof(text):
    a, _, b = text.partition("Proof:")
    return rich(a.strip()) + (f"<small>Proof: {rich(b.strip())}</small>" if b else "")


def bullets(rows, empty):
    return "<ul>" + "".join(f"<li>{split_proof(r)}</li>" for r in rows) + "</ul>" if rows else f"<p>{empty}</p>"


def page(d):
    s, road = d["state"], d["road"]
    when = datetime.date.fromisoformat(d["updated"])
    day = f"{when.day} {when:%B %Y}"
    first, _, rest = s["Now"].partition("\n")
    cards = lambda part: "".join(
        f"<li><b>{rich(i['name'])}</b>{'<time>' + i['day'] + '</time>' if i['day'] else ''}<span>{split_proof(i['text'])}</span></li>" for i in road.get(part, []))
    lanes = "".join(f'<section class="lane {p.lower()}"><h3>{p} <i>{len(road[p])}</i></h3><ul>{cards(p)}</ul></section>' for p in ("Now", "Next", "Later") if road.get(p))
    done = road.get("Done", [])
    total = sum(len(v) for v in road.values())
    track = "".join(f'<i class="{p.lower()}" title="{html.escape(i["name"], quote=True)}"></i>' for p in ("Done", "Now", "Next", "Later") for i in road.get(p, []))
    specs = ""
    for x in d["specs"]:
        n, of = sum(1 for k, _ in x["marks"] if k), len(x["marks"])
        rows = "".join(f'<li class="{"yes" if k else "no"}">{split_proof(t)}</li>' for k, t in x["marks"])
        specs += f'<article><h3>{rich(x["name"])}</h3><p>{rich(x["goal"])}</p><p class="bar"><i style="width:{100 * n // max(of, 1)}%"></i></p><p>{n} of {of} shown to work</p><ul>{rows}</ul></article>'
    lines = lambda rows: "".join(f"<li>{'<time>' + i['day'] + '</time>' if i['day'] else ''}<div><b>{rich(i['name'])}.</b> {split_proof(i['text'])}</div></li>" for i in rows)
    t = html.escape(d["title"])
    band = lambda cls, head, body: f'<section class="band {cls}"><h2>{head}</h2>{body}</section>' if body else ""
    return f"""<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>{t} overview</title>
<meta name="claude:search" content="A project overview: what needs a decision, what is being worked on, the roadmap, open work with proof, decisions and known limits. Built from the project's own notes. Also called a project dashboard or status page.">
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Libre+Franklin:wght@400;600;800&display=swap">
<style>
:root{{color-scheme:light dark;--bg:light-dark(#ffe3dc,#1c1512);--ink:light-dark(#1a1817,#fbe9e3);--soft:light-dark(#5d4a45,#cdb5ad);--teal:light-dark(#0d7680,#5fc4cd);--claret:light-dark(#990f3d,#ff8fae);--line:light-dark(#dcb5aa,#4a3831);--card:light-dark(#fff3ef,#2a1f1b);--field:#0a5b63}}
:root[data-theme=light]{{color-scheme:light}}:root[data-theme=dark]{{color-scheme:dark}}
*{{box-sizing:border-box;min-width:0}}
body{{margin:0;background:var(--bg);color:var(--ink);font:16px/1.5 "Libre Franklin",system-ui,sans-serif;overflow-x:clip}}
.band{{padding:clamp(24px,4vw,52px) max(5vw,16px)}}
h1,h2,h3,p,ul{{margin:0}}ul{{padding:0;list-style:none}}
h1{{font-size:clamp(28px,4.4vw,48px);line-height:1.08;font-weight:800;max-width:24ch;text-wrap:balance}}
h2{{font-size:26px;line-height:1.15;font-weight:800;margin-bottom:16px}}h3{{font-size:18px;line-height:1.3}}h3 i{{font-style:normal;color:var(--soft);font-weight:400}}
code{{font-size:.9em;overflow-wrap:anywhere}}a{{color:var(--teal)}}
small{{display:block;color:var(--soft);font-size:14px;margin-top:3px}}time{{color:var(--soft);font-size:14px;white-space:nowrap;font-variant-numeric:tabular-nums}}
.top{{display:grid;gap:18px}}.top p{{max-width:68ch}}.who{{display:flex;flex-wrap:wrap;gap:4px 18px;color:var(--soft)}}.who b{{color:var(--ink)}}
.track{{display:flex;gap:4px;height:44px;margin-top:8px}}.track i{{flex:1;background:var(--line)}}.track .done{{background:var(--teal)}}.track .now{{background:var(--claret)}}
.you{{background:var(--field);color:#fff}}.you li{{font-size:18px;padding:14px 0;border-top:1px solid #ffffff55;max-width:75ch}}.you small{{color:#d9eef0}}.you a{{color:#fff}}
.two{{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(300px,100%),1fr));gap:32px}}
.two li,.lane li{{padding:10px 0;border-top:1px solid var(--line)}}
.lanes{{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(280px,100%),1fr));gap:28px}}.lane span{{display:block}}.lane time{{margin-left:8px}}.lane h3{{padding-bottom:8px}}.lane.now h3{{color:var(--claret)}}
.specs{{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(320px,100%),1fr));gap:20px}}article{{background:var(--card);padding:20px;display:grid;gap:10px;align-content:start}}
.bar{{height:10px;background:var(--line)}}.bar i{{display:block;height:100%;background:var(--teal)}}
article li{{padding:6px 0 6px 26px;position:relative}}article li::before{{content:"";position:absolute;left:0;top:11px;width:13px;height:13px;border:2px solid var(--soft)}}article li.yes::before{{background:var(--teal);border-color:var(--teal)}}
.list li{{display:grid;grid-template-columns:104px 1fr;padding:10px 0;border-top:1px solid var(--line);max-width:920px}}.list li>div:only-child{{grid-column:1/-1}}
@media(max-width:560px){{.list li{{grid-template-columns:1fr}}}}
</style></head><body>
<header class="band top"><p class="who"><b>{t}</b><span>Updated {day}</span></p><h1>{rich(first.strip())}</h1>
{f"<p>{rich(rest.strip())}</p>" if rest.strip() else ""}
{f'<div><p>{len(done)} of {total} parts are done, {len(road["Now"])} in work.</p><div class="track" role="img" aria-label="{len(done)} of {total} parts done">{track}</div></div>' if total else ""}</header>
{band("you", "Needs you", bullets(s["Needs you"], "Nothing right now."))}
<section class="band two"><div><h2>Working on</h2>{bullets(s["Working on"], "Nothing right now.")}</div><div><h2>Done lately</h2>{bullets(s["Done lately"], "Nothing yet.")}</div><div><h2>Not verified yet</h2>{bullets(s["Not verified"], "Nothing open.")}</div></section>
{band("", "What comes next", f'<div class="lanes">{lanes}</div>' if lanes else "")}
{band("", "Big work, and what is shown to work", f'<div class="specs">{specs}</div>' if specs else "")}
{band("", "Finished", f'<ul class="list">{lines(done)}</ul>' if done else "")}
{band("", "Decisions that hold", f'<ul class="list">{lines(d["decisions"])}</ul>' if d["decisions"] else "")}
{band("", "Known limits", f'<ul class="list">{lines(d["limits"])}</ul>' if d["limits"] else "")}
{band("", "The goal", f'<p style="max-width:68ch">{rich(d["goal"])}</p><small>Built from the project&#39;s own notes. A new session reads {d["words"]} words to start.</small>')}
</body></html>
"""


def main():
    what = sys.argv[1] if len(sys.argv) > 1 else "build"
    if what not in ("build", "check", "published"):
        print(__doc__)
        return 2
    if what == "published":
        MARK.write_text(hashlib.sha256(OUT.read_bytes()).hexdigest() + "\n")
        print("noted: the page online is the one built here")
        return 0
    d = load()
    text = "" if errors else page(d)
    for f in sorted(DOCS.glob("*.md")) + sorted(DOCS.glob("specs/**/*.md")):
        if SECRET.search(f.read_text(encoding="utf-8", errors="replace")):
            errors.append(f"{f.relative_to(DOCS)} holds something that looks like a key or token: take it out")
    for w in warnings:
        print("note:  " + w)
    for e in errors:
        print("FIX:   " + e)
    if errors:
        return 1
    if what == "build":
        OUT.parent.mkdir(exist_ok=True)
        OUT.write_text(text, encoding="utf-8")
    now = hashlib.sha256(text.encode()).hexdigest()
    if not MARK.is_file() or MARK.read_text().strip() != now:
        print("note:  the page online is older than these files: publish dashboard/index.html")
    print(f"ok:    {d['words']} words to start, {len(d['decisions'])} decisions, {len(d['specs'])} specs")
    return 0


if __name__ == "__main__":
    sys.exit(main())
```
<!-- end -->
