"""Starts each side as a program of its own, measures it from outside and compares the answers.

python drive.py speed|find|rules|forget  name=command ...     (a command's parts are parted by |)"""

import json
import os
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

import psutil

from data import FACTS, entries

HERE = Path(__file__).parent
WORDS = json.loads((HERE / "words.json").read_text(encoding="utf-8"))


def say(what, **k):
    print("MEMORY", what, json.dumps(k, ensure_ascii=False), flush=True)


class Side:
    def __init__(self, command, file):
        self.start = time.perf_counter()
        self.p = subprocess.Popen([*command, file], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8")
        self.most, self.over = 0, False
        self.watch = threading.Thread(target=self._watch, daemon=True)
        self.watch.start()

    def _watch(self):
        try:
            p = psutil.Process(self.p.pid)
            while not self.over:
                # Windows starts a venv's Python through a small program: count both.
                self.most = max(self.most, sum(x.memory_info().rss for x in [p, *p.children(recursive=True)]))
                time.sleep(0.01)
        except psutil.Error:
            pass

    def ask(self, **q):
        t = time.perf_counter()
        self.p.stdin.write(json.dumps(q, ensure_ascii=False) + "\n")
        self.p.stdin.flush()
        out = json.loads(self.p.stdout.readline())
        return out, (time.perf_counter() - t) * 1000

    def end(self):
        time.sleep(0.05)
        self.over = True
        self.p.stdin.close()
        self.p.wait(20)
        self.watch.join(2)
        return round(self.most / 1e6, 1)


def loaded(command, count, dir_):
    lines, file = Path(dir_) / f"{count}.jsonl", str(Path(dir_) / "m.sqlite")
    lines.write_text("\n".join(json.dumps(e, ensure_ascii=False) for e in entries(count)), encoding="utf-8")
    s = Side(command, file)
    _, ms = s.ask(op="load", file=str(lines))
    s.end()
    return file, round(ms)


def middle(all_):
    all_ = sorted(all_)
    return {"p50": round(statistics.median(all_), 1), "p95": round(all_[int(len(all_) * 0.95)], 1), "most": round(all_[-1], 1)}


def speed(sides):
    for count in (1000, 20000):
        for name, command in sides.items():
            with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as d:
                file, load = loaded(command, count, d)
                size = os.path.getsize(file)
                starts = []
                for _ in range(10):
                    s = Side(command, file)
                    s.ask(op="about")
                    starts.append((time.perf_counter() - s.start) * 1000)
                    idle = s.end()
                s = Side(command, file)
                times = {"prepare": [], "prepare_as_designed": [], "save": [], "recall": []}
                for i in range(50):
                    question = FACTS[i % len(FACTS)][3]
                    times["prepare"].append(s.ask(op="prepare", text=question)[1])
                    times["prepare_as_designed"].append(s.ask(op="prepare", text=question, how="words")[1])
                    times["save"].append(s.ask(op="save", turn=i, owner=f"What about the map, please? {i}", persona="The map is fine. " * 20)[1])
                    times["recall"].append(s.ask(op="recall", text=" ".join(WORDS[i % len(WORDS)]), k=8)[1])
                say("speed", side=name, entries=count, about=s.ask(op="about")[0], load_ms=load, file_mb=round(size / 1e6, 1), start_ms=middle(starts), mb_after_start=idle, **{f"{k}_ms": middle(v) for k, v in times.items()}, mb_most=s.end())


def table(hits):
    """How many of each kind were among the first 8."""
    out = {k: [0, 0] for k in ("same", "part", "meaning", "cross")}
    for (kind, *_), hit in zip(FACTS, hits):
        out[kind][0] += hit
        out[kind][1] += 1
    return {k: f"{a}/{b}" for k, (a, b) in out.items()} | {"all": f"{sum(hits)}/{len(hits)}"}


def find(sides):
    for count in (1000, 20000):
        ids = {e["fact"]: e["id"] for e in entries(count) if "fact" in e}
        answers = {}
        with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as d:
            for name, command in sides.items():
                file, _ = loaded(command, count, d)
                s = Side(command, file)
                for asked, texts in (("question", [f[3] for f in FACTS]), ("model_words", [" ".join(w) for w in WORDS])):
                    for how in ("words", "stems", "grams"):
                        for rank in ("words", "old", "sum"):
                            got = [s.ask(op="recall", text=t, how=how, rank=rank, k=8) for t in texts]
                            answers[name, asked, how, rank] = [g[0]["ids"] for g in got]
                            if name == "rust":
                                hits = [ids[i] in g[0]["ids"] for i, g in enumerate(got)]
                                say("find", entries=count, asked=asked, how=how, rank=rank, first8=table(hits), ms=middle([g[1] for g in got]), missed=[i + 1 for i, h in enumerate(hits) if not h] if how == "stems" else None)
                if name == "rust":
                    say("short", entries=count, ci=s.ask(op="short", text="CI"), pr=s.ask(op="short", text="PR"))
                s.end()
                for f in Path(d).glob("m.sqlite*"):
                    f.unlink()
        if len(sides) > 1:
            pairs = [(a, b) for (n, *k), v in answers.items() if n == "rust" for a, b in zip(v, answers["python", *k])]
            say("same_answers", entries=count, the_same=sum(a == b for a, b in pairs), of=len(pairs))


def forget(sides):
    """How often a made-up word, and its first three letters as the index keeps them, stand in the raw bytes of the
    file and of what lies beside it: before it is said, while it is known, and after it is forgotten."""
    for count in (1000, 20000):
        for name, command in sides.items():
            with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as d:
                file, _ = loaded(command, count, d)

                def seen():
                    raw = {f.name: f.read_bytes() for f in Path(d).glob("m.sqlite*")}
                    return {n: [b.count(b"qzxjvwkq"), b.count(b"qzx")] for n, b in raw.items()}

                s = Side(command, file)
                before = seen()
                for i in range(60):
                    s.ask(op="save", turn=1000 + i, owner="The secret word is qzxjvwkq." if i in (5, 30) else f"The map, please {i}", persona="Fine. " * 20)
                known = seen()
                s.ask(op="forget", ids=["t-1005-owner", "t-1030-owner"])
                after = seen()
                s.end()
                say("forget", side=name, entries=count, before=before, known=known, after=after, closed=seen())


def rules(sides):
    wanted = json.loads((HERE / "rules.json").read_text(encoding="utf-8"))
    for name, command in sides.items():
        with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as d:
            s = Side(command, str(Path(d) / "m.sqlite"))
            out, ms = s.ask(op="rules", cases=wanted["cases"])
            s.end()
            other = [(a, b) for a, b in zip(out["out"], wanted["out"]) if a != b]
            say("rules", side=name, the_same=len(wanted["out"]) - len(other), of=len(wanted["out"]), other=[a["name"] for a, _ in other], ms=round(ms))
            if name == "rust":
                for a, b in other[:5]:
                    print("got   ", json.dumps(a, ensure_ascii=False)[:1500], "\nwanted", json.dumps(b, ensure_ascii=False)[:1500])


if __name__ == "__main__":
    {"speed": speed, "find": find, "rules": rules, "forget": forget}[sys.argv[1]]({n: c.split("|") for n, c in (a.split("=", 1) for a in sys.argv[2:])})
