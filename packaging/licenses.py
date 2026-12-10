"""Write out the licenses of the Rust libraries that are in the program."""

import json
import pathlib
import subprocess
import sys

TARGET = sys.argv[1] if len(sys.argv) > 1 else "x86_64-unknown-linux-gnu"
NAMES = ("license", "licence", "copying", "notice", "copyright", "unlicense", "ofl")

out = subprocess.run(
    ["cargo", "metadata", "--format-version=1", "--locked", f"--filter-platform={TARGET}"],
    check=True, capture_output=True, text=True,
).stdout
meta = json.loads(out)
packages = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}

# Those the program is built from, without what only its tests use.
used, todo = set(), [meta["resolve"]["root"]]
while todo:
    at = todo.pop()
    if at in used:
        continue
    used.add(at)
    for dep in nodes[at]["deps"]:
        if any(k["kind"] != "dev" for k in dep["dep_kinds"]):
            todo.append(dep["pkg"])
used.discard(meta["resolve"]["root"])

texts, without = {}, []
for package in sorted((packages[i] for i in used), key=lambda p: (p["name"], p["version"])):
    name = f"{package['name']} {package['version']} ({package['license'] or 'see below'})"
    folder = pathlib.Path(package["manifest_path"]).parent
    files = [f for f in sorted(folder.iterdir()) if f.name.lower().startswith(NAMES)]
    files = [g for f in files for g in (sorted(f.iterdir()) if f.is_dir() else [f])]
    files = [f for f in files if f.is_file() and f.suffix.lower() not in (".rs", ".toml", ".json")]
    for f in files:
        texts.setdefault(f.read_text("utf-8", errors="replace").strip(), []).append(name)
    if not files:
        without.append(f"{name}: {package['repository'] or 'no address'}; {', '.join(package['authors'])}")

write = sys.stdout.write
write(f"The {len(used)} Rust libraries in this program, and their licenses.\n")
for text, names in sorted(texts.items(), key=lambda t: t[1]):
    write(f"\n{'=' * 78}\n" + "\n".join(dict.fromkeys(names)) + f"\n{'-' * 78}\n{text}\n")
write(f"\n{'=' * 78}\nThese give their license by name only:\n\n" + "\n".join(without) + "\n")
