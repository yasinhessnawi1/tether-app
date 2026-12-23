"""The licence texts of every library built into the program, from `cargo metadata` on stdin
and, for the page, `pnpm licenses list --prod --json` in the file named as argument."""
import json, os, sys

m = json.load(sys.stdin)
pkgs = {p["id"]: p for p in m["packages"]}
nodes = {n["id"]: n for n in m["resolve"]["nodes"]}
root = m["resolve"]["root"]
seen, todo = set(), [root]
while todo:
    i = todo.pop()
    if i in seen:
        continue
    seen.add(i)
    # not what only builds or tests it
    todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
texts, bare = {}, []
for i in sorted(seen - {root}, key=lambda i: (pkgs[i]["name"], pkgs[i]["version"])):
    p = pkgs[i]
    name = f'{p["name"]} {p["version"]} ({p["license"] or "see its text"})'
    folder = os.path.dirname(p["manifest_path"])
    files = [f for f in sorted(os.listdir(folder)) if f.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE")) and os.path.isfile(os.path.join(folder, f))]
    if not files:
        bare.append(f'{name}  {p["repository"] or ""}'.rstrip())
    for f in files:
        with open(os.path.join(folder, f), encoding="utf-8", errors="replace") as h:
            texts.setdefault(h.read().strip(), []).append(name)
def folder_of(name, folder):
    files = [f for f in sorted(os.listdir(folder)) if f.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE")) and os.path.isfile(os.path.join(folder, f))]
    if not files:
        bare.append(name)
    for f in files:
        with open(os.path.join(folder, f), encoding="utf-8", errors="replace") as h:
            texts.setdefault(h.read().strip(), []).append(name)
for path in sys.argv[1:]:
    with open(path, encoding="utf-8") as h:
        for licence, libs in sorted(json.load(h).items()):
            for lib in libs:
                for folder in lib["paths"]:
                    folder_of(f'{lib["name"]} ({licence}, npm)', folder)
print("Tether contains these libraries, under the licences below.")
print("The source of each is at https://crates.io/crates/<name>/<version>, or https://www.npmjs.com/package/<name> for those marked npm.")
print("It is also built with the Rust standard library (MIT OR Apache-2.0) and musl libc (MIT).")
if bare:
    print("\nNo licence file in the package itself; the licence is the one named:\n  " + "\n  ".join(bare))
for text, names in texts.items():
    print("\n" + "=" * 80 + "\n" + "\n".join(dict.fromkeys(names)) + "\n" + "-" * 80 + "\n" + text)
