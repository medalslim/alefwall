"""Writes dist/LIBRARIES.txt: the licences of all libraries inside the finished programs.

Usage: python tools/licences.py. Reads only what cargo has already downloaded."""
import json, pathlib, re, subprocess

root = pathlib.Path(__file__).resolve().parent.parent
OURS = ["alefwall", "alefwall-counter", "alefwall-recovery", "alefwall-service", "alefwall-tray"]
TARGET = "x86_64-pc-windows-msvc"
# For libraries under this licence that come without its text.
MIT = """Copyright (c) {by}

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""


def cargo(*arguments):
    done = subprocess.run(["cargo", *arguments, "--offline", "--locked"], cwd=root, stdout=subprocess.PIPE, check=True)
    return done.stdout.decode("utf-8")


wanted = set()
for program in OURS:
    # Libraries inside the program, without tools that only help to build it.
    tree = cargo("tree", "-p", program, "-e", "normal", "--target", TARGET, "--prefix", "none", "--format", "{p}")
    wanted |= {tuple(line.split()[:2]) for line in tree.splitlines() if line}
packages = {(p["name"], "v" + p["version"]): p for p in json.loads(cargo("metadata", "--format-version", "1", "--filter-platform", TARGET))["packages"]}

def licence_files(key):
    folder = pathlib.Path(packages[key]["manifest_path"]).parent
    return [f for f in sorted(folder.rglob("*")) if f.is_file() and re.match(r"(licen[cs]e|copying|notice|unlicense)", f.name, re.I) and f.suffix.lower() in ("", ".md", ".txt", ".mit", ".apache")]


texts, parts, missing = {}, [], []
wanted = [key for key in wanted if packages[key]["source"]]
# Those without a text come last, because they may need one of the others'.
for key in sorted(wanted, key=lambda key: (not licence_files(key), key)):
    package, files = packages[key], licence_files(key)
    same = []
    for file in files:
        text = file.read_text("utf-8", "replace").replace("\r\n", "\n").strip()
        same.append(texts.setdefault(text, len(texts) + 1))
    by = ", ".join(re.sub(r"\s*<.*?>", "", a) for a in package["authors"])
    if not files:
        missing.append(package["name"])
        text = MIT.format(by=by or "the authors of " + package["name"])
        if "MIT" not in package["license"]:
            # Another library's copy of the same general text.
            title = {"Apache-2.0": "Apache License", "BSL-1.0": "Boost Software License"}[package["license"]]
            text = next(t for t in texts if title in t[:200])
        same.append(texts.setdefault(text, len(texts) + 1))
    where = ", ".join(str(n) for n in dict.fromkeys(same))
    parts.append(f"{package['name']} {package['version']}\n  Licence: {package['license'] or 'see text'}\n" + (f"  By: {by}\n" if by else "") + (f"  From: {package['repository']}\n" if package["repository"] else "") + f"  Texts: {where}\n")

lines = ["Libraries in Alefwall, and their licences", "", "The Rust standard library, by the Rust project: MIT or Apache-2.0.", "", *sorted(parts, key=str.lower)]
for text, number in texts.items():
    lines += ["=" * 80, f"Text {number}", "", text, ""]
(root / "dist").mkdir(exist_ok=True)
(root / "dist/LIBRARIES.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
print(len(parts), "libraries,", len(texts), "texts. Standard text used for:", ", ".join(missing) or "none")
