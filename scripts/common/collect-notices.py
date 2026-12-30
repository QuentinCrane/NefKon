#!/usr/bin/env python3
"""Collect Cargo metadata notices and bundled epaint font licenses for a local package."""
import argparse, hashlib, json, pathlib, re, subprocess
parser=argparse.ArgumentParser()
parser.add_argument("--target",required=True)
parser.add_argument("--output",required=True,type=pathlib.Path)
parser.add_argument("--crate",default="nefkon")
args=parser.parse_args()
root=pathlib.Path(__file__).resolve().parents[2]
metadata=json.loads(subprocess.check_output(["cargo","metadata","--manifest-path",str(root/"Cargo.toml"),"--format-version","1","--locked","--filter-platform",args.target],text=True,encoding="utf-8"))
nodes={n["id"]:n["dependencies"] for n in metadata["resolve"]["nodes"]}
packages=metadata["packages"]
roots=[p["id"] for p in packages if p["name"]==args.crate and not p["source"]]
assert len(roots)==1
seen=set()
def visit(i):
    if i in seen: return
    seen.add(i)
    for dep in nodes[i]: visit(dep)
visit(roots[0])
items=sorted((p for p in packages if (p["source"] or p["name"]=="rawler") and p["id"] in seen),key=lambda p:(p["name"],p["version"]))
notices={}
lines=["NefKon | Third-party notices | "+args.target,
       "Includes build dependencies. NefKon's own license is undecided.",
       "Sources: https://crates.io/crates/<name>/<version> and matching Cargo.lock.",
       "RAW decoder rawler: LGPL-2.1. Redistribution requires corresponding source/relinking review."]
for p in items:
    d=pathlib.Path(p["manifest_path"]).parent
    lines.append(f'{p["name"]} {p["version"]} | {p["license"] or ""} | {p["repository"] or ""}')
    files=sorted(f for f in d.iterdir() if f.is_file() and re.match(r"^(LICEN[SC]E|COPYING|NOTICE|UNLICENSE|COPYRIGHT)",f.name,re.I))
    if p["name"]=="epaint_default_fonts":
        fonts=d/"fonts"
        names=("Hack-Regular.txt","OFL.txt","UFL.txt","emoji-icon-font-mit-license.txt")
        files.extend(fonts/n for n in names)
    for f in files:
        raw=f.read_bytes()
        key=hashlib.sha256(raw).hexdigest()
        if key not in notices: notices[key]=([],raw.decode("utf-8-sig",errors="replace"))
        notices[key][0].append(f'{p["name"]} {p["version"]} / {f.name}')
for names,text in notices.values():
    lines.extend(["","="*72,", ".join(names),text])
out="\n".join(lines)+"\n"
assert "GNU LESSER GENERAL PUBLIC LICENSE" in out
if args.crate=="nefkon":
    assert all(x in out for x in ("Hack-Regular.txt","OFL.txt","UFL.txt","emoji-icon-font-mit-license.txt"))
args.output.write_text(out,encoding="utf-8")
print(f"Inventory: {len(items)} packages, {len(notices)} distinct notices")
