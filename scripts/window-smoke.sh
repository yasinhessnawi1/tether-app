#!/bin/sh
# The checks inside the real window (src/smoke.ts), on a made-up home with stand-ins for claude,
# ssh, gh and the clipboard. It opens windows and takes the focus: made for GitHub's Mac.
#
#   sh scripts/window-smoke.sh <tether> <new folder for logs and pictures> [runs]
#
# Runs, all by default: `ui` the panels and the viewer, `look` real keys and clicks and the
# pictures, in three parts that also go alone, each with a time of its own and a home as new:
# `look-hands`, `look-pictures`, `look-page`; `keep` a quit that leaves terminals running, and the next start that finds them,
# `tab` a web page in a tab and what of this computer it gets, `weight`
# five starts with 400 sessions, and what they cost in memory, load and time. With another tether in
# TETHER_BEFORE each start has one of that by its side: two Macs of GitHub are not equally fast.
#
# Nothing of the person who runs it is read, no real claude starts, no host is contacted. A Tether
# that is open already is left alone. Pictures show the app's own window; only on GitHub's Mac also
# the whole screen, every ten seconds.
set -eu
app=$1 out=$2
runs=$(for r in ${3:-ui look keep tab weight}; do [ "$r" = look ] && echo look-hands look-pictures look-page || echo "$r"; done)
case "$app" in /*) ;; *) app=$PWD/$app ;; esac
here=$(cd "$(dirname "$0")" && pwd -P)
bins=$(cd "$here/../src-tauri/tests/fixtures/bin" && pwd -P)
mkdir -p "$out"
out=$(cd "$out" && pwd -P)
fx=$(cd "$(mktemp -d /tmp/tw.XXXXXX)" && pwd -P)
home=$fx/h
alive=
trap 'for p in $alive; do kill "$p" 2>/dev/null || :; done; rm -rf "$fx"' EXIT
trap 'exit 1' INT TERM

# ---------------------------------------------------------------- the made-up home
mkdir -p "$home/.local/bin" "$home/.fake-logins" "$fx/bin" "$fx/tmp" "$fx/scratch" "$fx/hand" "$out/pictures"
cp "$bins/claude" "$bins/persona-claude" "$home/.local/bin/"
cp "$bins/ssh" "$bins/pbcopy" "$bins/gh" "$fx/bin/"
main=$home/.claude studio=$home/.accountdeck/claude/claude-studio evening=$home/.accountdeck/claude/claude-evening
for a in "$main" "$studio" "$evening"; do mkdir -p "$a/projects" "$a/sessions"; done
cat > "$home/.accountdeck/state.json" <<END
{"active":{"claude":"main"},"accounts":[
{"service":"claude","id":"main","name":"Main","dir":"~/.claude"},
{"service":"claude","id":"studio","name":"Studio","dir":"$studio"},
{"service":"claude","id":"evening","name":"Evening","dir":"$evening"}]}
END
login() { echo "{\"loggedIn\": true, \"authMethod\": \"claude.ai\", \"email\": \"$2\", \"orgName\": \"\", \"subscriptionType\": \"$3\"}" > "$home/.fake-logins/$(printf %s "$1" | tr / %).json"; }
login "$main" main@example.test max
login "$studio" studio@example.test pro

garden=$home/code/garden-map tide=$home/code/tide-table bread=$home/code/bread-book
mkdir -p "$garden/src" "$garden/.docs" "$garden/.git" "$tide" "$bread"
printf '[remote "origin"]\n\turl = https://github.com/example-org/garden-map.git\n' > "$garden/.git/config"
echo 'ref: refs/heads/main' > "$garden/.git/HEAD"
printf '# Garden map\n\nA plan of the beds, drawn from one table.\n\n| Bed | Plant | Row |\n|---|---|--:|\n| North | Beans | 3 |\n| South | Kale | 5 |\n\n```js\n// one colour for each plant\nexport const colour = (plant) => palette[plant] ?? "grey";\n```\n\n- [x] Beds\n- [ ] Legend\n' > "$garden/README.md"
printf 'bed,plant,row\nnorth,beans,3\nsouth,kale,5\n' > "$garden/beds.csv"
printf 'export const beds = ["north", "south"];\n' > "$garden/src/beds.js"
printf '# Where it stands\n\nThe beds are drawn. The legend is next.\n' > "$garden/.docs/STATE.md"
# A real repository, whose other side has workflows and more branches.
(
  cd "$garden"
  export GIT_AUTHOR_NAME=Test GIT_AUTHOR_EMAIL=test@example.test GIT_COMMITTER_NAME=Test GIT_COMMITTER_EMAIL=test@example.test
  git init -q && git add . && git commit -qm "The beds"
  # A second folder of it, that the card names by itself.
  git worktree add -q -b new-beds "$home/trees/new-beds"
  export GIT_INDEX_FILE=$home/far-index
  git read-tree HEAD
  flow() { git update-index --add --cacheinfo "100644,$(printf "$2" | git hash-object -w --stdin),.github/workflows/$1"; }
  flow test.yml 'on:\n  pull_request:\n  push:\n    branches: [main]\njobs: {}\n'
  flow live.yml 'on:\n  push:\n    branches: [live]\njobs: {}\n'
  flow preview.yml 'on: pull_request\njobs:\n  a:\n    environment: preview\n'
  flow print.yml 'on: workflow_dispatch\njobs: {}\n'
  far=$(git commit-tree "$(git write-tree)" -p HEAD -m "Workflows")
  for b in main live site; do git update-ref "refs/remotes/origin/$b" "$far"; done
  git symbolic-ref refs/remotes/origin/HEAD refs/remotes/origin/main
)
printf '# Tide table\n' > "$tide/README.md"
printf '# Bread book\n' > "$bread/README.md"

n=0
# session <account> <folder> <minutes ago> <title>: sets $id and $file
session() {
  n=$((n + 1))
  id=$(printf 'aaaaaaaa-0000-4000-8000-%012d' $n)
  file=$1/projects/$(printf %s "$2" | sed 's/[^A-Za-z0-9]/-/g')/$id.jsonl
  mkdir -p "$(dirname "$file")"
  printf '{"type":"user","message":{"role":"user","content":"%s"},"cwd":"%s","gitBranch":"main"}\n{"type":"ai-title","aiTitle":"%s"}\n' "$4" "$2" "$4" > "$file"
  age "$file" "$3"
}
age() { touch -t "$(date -v-"$2"M +%Y%m%d%H%M.%S)" "$1"; }
# runs <account> <folder> <status> [<minutes since>]: the session made last is live, in a process of ours
runs() {
  sleep 3600 & alive="$alive $!"
  echo "{\"pid\":$!,\"sessionId\":\"$id\",\"cwd\":\"$2\",\"kind\":\"interactive\",\"status\":\"$3\"${4:+,\"statusUpdatedAt\":$((($(date +%s) - $4 * 60) * 1000))}}" > "$1/sessions/$!.json"
}
session "$main" "$garden" 12 "Draw the garden map"
session "$main" "$garden" 45 "Give every plant its colour"
session "$studio" "$tide" 2 "Read the tide table"; runs "$studio" "$tide" waiting 5
session "$studio" "$tide" 1 "Check the harbour times"; runs "$studio" "$tide" busy
session "$main" "$bread" 90 "Sort the bread book by flour"
cat >> "$file" <<END
{"type":"assistant","error":"rate_limit","isApiErrorMessage":true,"isSidechain":false,"timestamp":"$(date -u -v-90M +%Y-%m-%dT%H:%M:%SZ)","quotaLimits":{"status":"rejected","resetsAt":$(($(date +%s) + 7200)),"rateLimitType":"five_hour"},"message":{"model":"<synthetic>","content":[{"type":"text","text":"You've hit your 5-hour limit"}]}}
END
age "$file" 90
session "$main" "$home/code/old-shed" 200 "Plan the shed"
for t in "Name the beds" "Count the rows" "Pick a font for the legend" "Print it on one page" "A smaller map for the phone" "Move the compost" "Which beans, and when"; do
  session "$main" "$garden" $((n * 300)) "$t"
done
for t in "Knead less, wait longer" "A table of ovens"; do session "$studio" "$bread" $((n * 400)) "$t"; done
# note <file> <kind> <what it says> <text>: something Claude remembers
notes=$main/projects/$(printf %s "$garden" | sed 's/[^A-Za-z0-9]/-/g')/memory
mkdir -p "$notes"
note() { printf -- '---\nname: %s\ndescription: "%s"\nmetadata:\n  type: %s\n---\n\n%s\n' "$1" "$3" "$2" "$4" > "$notes/$1.md"; }
note colours feedback "One colour for each plant" "Never two greens side by side. See [[beds]]."
note beds project "The beds lie north and south" "Drawn from one table. See [[colours]] and [[legend]]."
printf -- '- [Colours](colours.md)\n- [Beds](beds.md)\n' > "$notes/MEMORY.md"
# What somebody and the persona said before, with one note. Nobody is set up there yet.
python3 - "$home" "$studio" "$garden" <<'END'
import hashlib, json, os, re, struct, sys, time, zlib
home, account, garden = sys.argv[1:]
place = home + "/Library/Application Support/tether/persona"
session, now = "bbbbbbbb-0000-4000-8000-000000000001", int(time.time() * 1000)
sha = lambda t: hashlib.sha256(t.encode()).hexdigest()
mark = lambda line: sha("window\n" + sha("window\nvarde\n" + line))[:32]
flat = lambda v: json.dumps(v, separators=(",", ":"))
os.makedirs(place + "/talks")
open(place + "/key", "w").write("window")
# How the stand-in for its Claude answers.
open(place + "/mode", "w").write("grows")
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
# With the first message came a picture: twelve beds on a lawn.
shown = "0a1b2c3d4e5f60718293a4b5.png"
bed = lambda x, y: x % 80 > 12 and y % 66 > 12
dots = b"".join(b"\0" + b"".join(bytes((122, 84, 48) if bed(x, y) else (96, 150, 84)) for x in range(332)) for y in range(210))
chunk = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
os.makedirs(place + "/pictures")
open(place + "/pictures/" + shown, "wb").write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 332, 210, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(dots)) + chunk(b"IEND", b""))
for n, (typed, answer) in enumerate(said, 1):
    at = now - 1200000 + n * 60000
    lines += [{"w": "a", "t": "turn", "n": n, "at": at, "speaker": "owner", "parts": [{"typed": typed}] + [{"picture": shown}] * (n == 1)},
              {"w": "a", "t": "sent", "n": n, "at": at + 1000, "session": session, "speaker": "owner"},
              {"w": "a", "t": "answer", "n": n, "at": at + 9000, "text": answer, **({"names": names} if answer == marks else {}), "end": "answered"}]
with open(place + "/talks/varde.jsonl", "w") as f:
    for line in map(flat, lines):
        f.write(line[:-1] + ',"m":"' + mark(line) + '"}\n')
turn = "t-%d-%s" % (at, mark(flat([typed]))[:8])
note = {"id": "k-0000000001-0000000001", "quote": "Use small words.", "text": "Small words, short answers", "open": [], "turn": turn, "place": {"part": 0, "from": 26, "to": 42}, "at": at, "since": at, "days": ["2026-01-01"], "is": "tried"}
notes = json.dumps({"notes": [note]}, indent=2)
open(place + "/notes.json", "w").write(notes)
# A keeper that is no more has left two lines for the one above. Its project is known, and has no tick.
project = "p-0000000a"
known = json.dumps({project: {"name": "garden-map", "folders": {"local": [garden]}, "names": [], "seen": now}}, indent=2)
left = lambda n, kind, text: {"id": "m-000000000%d" % n, "from": project, "kind": kind, "text": text, "at": at + n * 60000, "turn": "t-%d-0000000%d" % (n, n), "told": None}
passed = json.dumps({"notes": [left(1, "done", "The legend is drawn. Nobody has looked at it on paper yet."), left(2, "doubt", "The table says twelve beds and the map shows eleven.")]}, indent=2)
open(place + "/projects.json", "w").write(known)
# What an earlier right let through, and one that waited.
line = lambda n, what, **more: json.dumps({"at": at + n * 60000, "project": project, "what": what, "repo": "example-org/garden-map", "branch": "", "commit": "", "of": "", "folder": garden, "session": "s", **more}) + "\n"
open(os.path.dirname(place) + "/let-through.jsonl", "w").write(line(1, "push", branch="legend", commit="4f1d2c3b5a69788796a5b4c3d2e1f00112233445") + line(2, "merge", branch="main", commit="4f1d2c3b5a69788796a5b4c3d2e1f00112233445", of="#12") + line(3, "unmarked", of="make deploy-dev"))
open(place + "/passed.json", "w").write(passed)
open(place + "/counted.json", "w").write(json.dumps({"until": 0, "days": {time.strftime("%Y-%m-%d"): {"messages": {"auto": 38, "plan": 4}, "pushes": 6, "stops": {"permission": 3, "question": 2, "tasks": 4, "unclear": 5}, "away": {"fine": 19800, "tight": 3600, "asleep": 12600}}}}))
open(place + "/accepted.json", "w").write(json.dumps({"notes.json": notes, "projects.json": known, "passed.json": passed}))
folder = account + "/projects/" + re.sub("[^A-Za-z0-9]", "-", place + "/home")
os.makedirs(folder)
open(folder + "/" + session + ".jsonl", "w").write("{}\n")
END
echo "made-up home: $n sessions"
# A web page for a tab. Its title says how wide it finds itself, which its size on screen changes.
mkdir "$fx/web"
printf '<!doctype html><title>page</title><body style="font:16px sans-serif"><h1>A page of the garden</h1><p>Beans, kale and herbs.</p><script>const say = () => (document.title = "inside " + innerWidth); addEventListener("resize", say); say();</script>' > "$fx/web/index.html"

cp -Rp "$home" "$fx/new-home"

# ---------------------------------------------------------------- the runs
# run <name> <checks> <last line> [name=value...]: one start of the window
run() {
  name=$1 checks=$2 last=$3
  shift 3
  log=$out/$name.log
  echo "--- $name"
  code=0
  # The hand has to know which app is this one: the process id stays the same through both exec.
  sh -c 'echo $$ > "$0"; exec "$@"' "$fx/pid" \
    env -i HOME="$home" USER="${USER:-tester}" LOGNAME="${USER:-tester}" SHELL=/bin/sh SHLVL=1 LANG=en_US.UTF-8 TMPDIR="$fx/tmp" \
    PATH="$fx/bin:/usr/bin:/bin:/usr/sbin:/sbin" TETHER_SMOKE="$checks" TETHER_CLAUDE_BIN="$home/.local/bin/claude" \
    TETHER_SMOKE_CLAUDE_MARK="FAKE CLAUDE ready" TETHER_SMOKE_EXPECT_SESSIONS=$n TETHER_SMOKE_CWD="$garden" \
    TETHER_SMOKE_FILE="$garden/README.md" TETHER_SMOKE_FILE_TEXT="Garden map" TETHER_SMOKE_SCRATCH="$fx/scratch" TETHER_SMOKE_APP="$app" "$@" \
    "$app" > "$log" 2>&1 || code=$?
  cat "$log"
  [ "$code" -eq 0 ] || { echo "$name: ended with $code"; bad=1; }
  # An app that ends early and in peace has not looked at everything.
  grep -qF "$last" "$log" || { echo "$name: it did not get to the end, there is no \"$last\""; bad=1; }
  # A thread that dies does not end the app, and no check sees it.
  if grep 'panicked at' "$log"; then echo "$name: something broke down in the background"; bad=1; fi
}
# Keys and clicks as the page asks for them: <n>.do holds the lines, <n>.end says "ok", or what went wrong.
hand() {
  while :; do
    for f in "$fx"/hand/*.do; do
      [ -s "$f" ] || continue
      if osascript -l JavaScript "$here/window-hand.js" "$f" "$(cat "$fx/pid")" > "$f.said" 2>&1; then echo "ok $(cat "$f.said")" > "$f.tmp"; else cat "$f.said" > "$f.tmp"; fi
      rm "$f"
      mv "$f.tmp" "${f%.do}.end"
    done
    sleep 0.05
  done
}

# Asked by the page: the memory of its process in MB, and the seconds of the processor that it and the
# app have used. The process of a page belongs to nobody it could be asked for, so it is told by its age.
outside() {
  app_pid=$(cat "$fx/pid")
  page=$(ps -axo pid=,comm= | awk '/WebKit.WebContent/ { print $1 }' | sort -n | while read -r p; do grep -qx "$p" "$fx/before" || echo "$p"; done)
  mb=0 s=0
  for p in $page; do
    m=$(sudo -n footprint "$p" 2>/dev/null | sed -n 's/.*[Ff]ootprint: *\([0-9.]*\) *\([KMG]\)B.*/\1 \2/p' | head -1 | awk '{ print $1 * ($2 == "G" ? 1024 : $2 == "K" ? 1 / 1024 : 1) }')
    [ -n "$m" ] || m=$(ps -o rss= -p "$p" | awk '{ print $1 / 1024 }')
    mb=$(echo "$mb ${m:-0}" | awk '{ print $1 + $2 }')
  done
  s=$(for p in $app_pid $page; do ps -o time= -p "$p"; done | awk -F: '{ t = 0; for (i = 1; i <= NF; i++) t = t * 60 + $i; all += t } END { print all + 0 }')
  echo "$mb $s"
}
watcher() {
  while :; do
    for f in "$fx"/hand/*.ask; do
      [ -s "$f" ] || continue
      outside > "$f.tmp"
      rm "$f"
      mv "$f.tmp" "${f%.ask}.end"
    done
    sleep 0.1
  done
}

bad=0
passed="smoke: done, 0 failed"
for r in $runs; do
  case "$r" in
    ui) mkdir -p "$fx/scratch/frames/.docs/dashboard" "$fx/scratch/frames/held/.docs/dashboard" "$fx/scratch/frames/more-pk/.docs/dashboard" "$fx/scratch/frames/more-pn/.docs/dashboard"
      run ui ui,viewer,hostile "$passed" TETHER_SMOKE_TIMEOUT_MS=600000 ;;
    look-*)
      part=${r#look-}
      # Nothing of the runs before it, so that it finds the same whether it goes alone or after them.
      rm -rf "$home" "$fx"/hand/* "$fx"/scratch/*
      cp -Rp "$fx/new-home" "$home"
      if [ -z "${port:-}" ]; then
        hand & alive="$alive $!"
        if [ -n "${GITHUB_ACTIONS:-}" ]; then
          # The system asks there about the network for GitHub's own program, in the middle of the window, and takes
          # the clicks meant for what lies below.
          (while :; do killall UserNotificationCenter 2>/dev/null || :; sleep 1; done) & alive="$alive $!"
          (i=0; while sleep 10; do i=$((i + 1)); screencapture -x "$out/screen-$i.png"; done) & alive="$alive $!"
        fi
        port=$((20000 + $$ % 20000))
        python3 -m http.server $port --bind 127.0.0.1 --directory "$fx/web" > "$out/web.log" 2>&1 & alive="$alive $!"
      fi
      run "$r" look "$passed" TETHER_SMOKE_PART="$part" TETHER_SMOKE_SCREEN="${GITHUB_ACTIONS:+1}" TETHER_SMOKE_PAGE="http://127.0.0.1:$port/" TETHER_SMOKE_HAND="$fx/hand" TETHER_SMOKE_PICTURES="$fx/scratch" TETHER_SMOKE_TIMEOUT_MS=600000
      # Everything can run here: what is skipped was not looked at.
      if grep ' skipped (' "$out/$r.log"; then echo "$r: something was left out"; bad=1; fi
      made=0
      for f in "$fx"/scratch/*.b64; do
        [ -s "$f" ] && base64 -D -i "$f" -o "$out/pictures/$(basename "$f" .b64).png" && made=$((made + 1))
      done
      grep -q "smoke: every picture ok ($made)" "$out/$r.log" || { echo "$r: $made pictures are here, the page made another number"; bad=1; } ;;
    keep) run keep keep "smoke: something to keep ok"; run kept kept "$passed" ;;
    tab)
      own="$home/Library/Application Support/tether"
      mkdir -p "$fx/tab" "$own"
      cp "$here"/page/* "$fx/tab/"
      cp "$here"/page/seen.* "$garden/"
      cp "$here"/page/seen.* "$own/"
      openssl req -x509 -newkey rsa:2048 -nodes -days 30 -keyout "$fx/key.pem" -out "$fx/cert.pem" -config "$here/page-cert.cnf" 2> /dev/null
      at=$((40000 + $$ % 10000)) tls=
      # Only on a Mac that is thrown away afterwards. Where it may not be trusted, https is left out, and the check says so.
      if [ -n "${GITHUB_ACTIONS:-}" ] && perl -e 'alarm 20; exec @ARGV' sudo -n security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain "$fx/cert.pem"; then
        tls=https://localhost:$((at + 1))/
      fi
      python3 "$here/page-server.py" "$fx/tab" $at $((at + 1)) "$fx/cert.pem" "$fx/key.pem" > "$out/tab-web.log" 2>&1 & alive="$alive $!"
      run tab tab "$passed" TETHER_SMOKE_PAGE="http://localhost:$at/" TETHER_SMOKE_PAGE_TLS="$tls" TETHER_SMOKE_OWN="$own" TETHER_SMOKE_TIMEOUT_MS=330000
      rm -f "$garden"/seen.* "$own"/seen.* ;;
    weight)
      for i in $(seq 385); do session "$main" "$garden" $((i + 100)) "Weigh the harvest of row $i"; done
      watcher & alive="$alive $!"
      now=$app
      weigh() {
        rm -f "$fx"/hand/*
        # The long session of the start before this one is short again.
        find "$main/projects" -size +1000k | while read -r f; do head -2 "$f" > "$fx/w"; cat "$fx/w" > "$f"; age "$f" 101; done
        ps -axo pid=,comm= | awk '/WebKit.WebContent/ { print $1 }' > "$fx/before"
        run "$1" weight "$passed" TETHER_SMOKE_HAND="$fx/hand"
        app=$now
      }
      for i in 1 2 3 4 5; do
        # By turns first and second.
        [ $((i % 2)) = 0 ] && weigh "weight-$i"
        [ -z "${TETHER_BEFORE:-}" ] || { app=$TETHER_BEFORE; weigh "before-$i"; }
        [ $((i % 2)) = 0 ] || weigh "weight-$i"
      done
      {
        echo "The middle of five starts, then all five"
        for v in ${TETHER_BEFORE:+before} weight; do
        [ "$v" = weight ] || echo "before:"
        [ -z "${TETHER_BEFORE:-}" ] || [ "$v" = before ] || echo "now:"
        for w in start redraw rows places paint memory load hidden lines lines-corrected correction page load-page; do
          sed -n "s/.*smoke: weight $w ok (\\([-0-9.]*\\) \\(.*\\))\$/\\1 \\2/p" "$out/$v"-?.log | sort -n > "$fx/w"
          echo "$w: $(sed -n 3p "$fx/w") [$(cut -d' ' -f1 "$fx/w" | tr '\n' ' ')]"
        done
        done
      } | tee "$out/weight.txt" ;;
    *) echo "unknown run: $r" >&2; exit 2 ;;
  esac
done
ls -l "$out/pictures"
[ "$bad" -eq 0 ] && echo "window smoke: ok"
exit $bad
