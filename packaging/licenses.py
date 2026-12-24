#!/usr/bin/env python3
"""Write the license notices of every crate linked into the released binaries.

usage: licenses.py <target-triple> <output-file>
"""
import json
import pathlib
import subprocess
import sys

target, output = sys.argv[1], sys.argv[2]
meta = json.loads(
    subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target]
    )
)
packages = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
own = set(meta["workspace_members"])

# Normal dependencies only: build and dev dependencies are not shipped.
seen, todo = set(), [i for i in own if packages[i]["name"] in ("beanlens-app", "beanlens-cli")]
while todo:
    i = todo.pop()
    if i in seen:
        continue
    seen.add(i)
    todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]

texts, without = {}, []
crates = sorted((packages[i] for i in seen - own), key=lambda p: (p["name"], p["version"]))
for p in crates:
    name = f'{p["name"]} {p["version"]}'
    folder = pathlib.Path(p["manifest_path"]).parent
    files = sorted(
        f
        for f in folder.iterdir()
        if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE"))
    )
    if not files:
        without.append(p)
    for f in files:
        texts.setdefault(f.read_text(encoding="utf-8", errors="replace").strip(), []).append(f"{name} ({f.name})")

out = ["Third-party software in beanlens", "", f"Target: {target}", "", "== Packages =="]
out += [f'{p["name"]} {p["version"]}  {p["license"] or "see license file"}  {p["repository"] or ""}' for p in crates]
if without:
    out += ["", "== Packages that ship no license file =="]
    out += [f'{p["name"]} {p["version"]}  {p["license"]}  authors: {", ".join(p["authors"]) or "-"}' for p in without]
out += ["", "== License texts =="]
if without:
    mit = (
        "Permission is hereby granted, free of charge, to any person obtaining a copy of this software and\n"
        "associated documentation files (the \"Software\"), to deal in the Software without restriction, including\n"
        "without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell\n"
        "copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the\n"
        "following conditions:\n\n"
        "The above copyright notice and this permission notice shall be included in all copies or substantial\n"
        "portions of the Software.\n\n"
        "THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT\n"
        "LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO\n"
        "EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER\n"
        "IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR\n"
        "THE USE OR OTHER DEALINGS IN THE SOFTWARE."
    )
    apache = pathlib.Path(__file__).resolve().parent.parent.joinpath("LICENSE").read_text(encoding="utf-8").strip()
    texts.setdefault(mit, []).append("Standard MIT text, for the MIT packages above that ship no license file")
    texts.setdefault(apache, []).append("Apache-2.0 text, for the Apache-2.0 packages above that ship no license file")
for text, names in texts.items():
    out += ["", "-" * 72, *names, "-" * 72, text]
pathlib.Path(output).write_text("\n".join(out) + "\n", encoding="utf-8", newline="\n")
print(f"{len(crates)} packages, {len(without)} without a license file")
