"""Writes dist/LIBRARIES.txt: the licences of all libraries inside the finished programs.

Usage: python tools/licences.py. Reads only what cargo has already downloaded."""
import json, pathlib, re, subprocess

root = pathlib.Path(__file__).resolve().parent.parent
OURS = ["alefwall", "alefwall-counter", "alefwall-recovery"]
TARGET = "x86_64-pc-windows-msvc"


def cargo(*arguments):
    done = subprocess.run(["cargo", *arguments, "--offline", "--locked"], cwd=root, stdout=subprocess.PIPE, check=True)
    return done.stdout.decode("utf-8")


wanted = set()
for program in OURS:
    # Libraries inside the program, without tools that only help to build it.
    tree = cargo("tree", "-p", program, "-e", "normal", "--target", TARGET, "--prefix", "none", "--format", "{p}")
    wanted |= {tuple(line.split()[:2]) for line in tree.splitlines() if line}
packages = {(p["name"], "v" + p["version"]): p for p in json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", TARGET))["packages"]}

texts, parts, missing = {}, [], []
for key in sorted(wanted):
    package = packages[key]
    if package["source"] is None:
        continue
    folder = pathlib.Path(package["manifest_path"]).parent
    files = [f for f in sorted(folder.rglob("*")) if f.is_file() and re.match(r"(licen[cs]e|copying|notice|unlicense)", f.name, re.I) and f.suffix.lower() in ("", ".md", ".txt", ".mit", ".apache")]
    same = []
    for file in files:
        text = file.read_text("utf-8", "replace").replace("\r\n", "\n").strip()
        same.append(texts.setdefault(text, len(texts) + 1))
    if not files:
        missing.append(package["name"])
    where = ", ".join(str(n) for n in dict.fromkeys(same)) or "none in the library; see its licence's usual text"
    by = ", ".join(re.sub(r"\s*<.*?>", "", a) for a in package["authors"])
    parts.append(f"{package['name']} {package['version']}\n  Licence: {package['license'] or 'see text'}\n" + (f"  By: {by}\n" if by else "") + (f"  From: {package['repository']}\n" if package["repository"] else "") + f"  Texts: {where}\n")

lines = ["Libraries in Alefwall, and their licences", "", "The Rust standard library, by the Rust project: MIT or Apache-2.0.", "", *parts]
for text, number in texts.items():
    lines += ["=" * 80, f"Text {number}", "", text, ""]
(root / "dist").mkdir(exist_ok=True)
(root / "dist/LIBRARIES.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
print(len(parts), "libraries,", len(texts), "texts; no text of their own:", ", ".join(missing) or "none")
