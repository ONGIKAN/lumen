#!/usr/bin/env python3
"""从 lumen/src/rt.rs 抽出 C 运行时到 selfhost/rt.c（唯一真源是 rt.rs）。"""
import pathlib, re

here = pathlib.Path(__file__).parent
src = (here.parent / "lumen" / "src" / "rt.rs").read_text()
m = re.search(r'r##"(.*)"##', src, re.S)
(here / "rt.c").write_text(m.group(1))
print(f"rt.c: {m.group(1).count(chr(10))} 行")
