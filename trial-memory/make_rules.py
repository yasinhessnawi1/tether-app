"""python make_rules.py <src of persona-core> : asks the real stores and writes rules.json."""
import json, os, subprocess, sys, tempfile
from cases import CASES
here = os.path.dirname(os.path.abspath(__file__))
q = json.dumps({"op": "rules", "cases": CASES}) + "\n"
with tempfile.TemporaryDirectory() as d:
    out = subprocess.run([sys.executable, os.path.join(here, "py/engine.py"), os.path.join(d, "m.sqlite")], input=q, text=True, capture_output=True, env={**os.environ, "PYTHONPATH": sys.argv[1]}, encoding="utf-8")
sys.stderr.write(out.stderr[-3000:])
a = json.loads(out.stdout)["out"]
if len(sys.argv) > 2:
    json.dump({"cases": CASES, "out": a}, open(sys.argv[2], "w", encoding="utf-8"), ensure_ascii=False, separators=(",", ":"))
else:
    b = json.load(open(os.path.join(here, "rules.json"), encoding="utf-8"))["out"]
    same = [x["name"] for x, y in zip(a, b) if x == y]
    print(len(same), "of", len(b), "the same; other:", [x["name"] for x, y in zip(a, b) if x != y])
