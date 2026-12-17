#!/usr/bin/env python3
# 压测指标采集：python3 tools/measure.py cold|leaf|types|all --reps 3
# 只测量、不修复、不优化。结果追加到 bench.json。
import argparse, json, pathlib, re, shutil, subprocess, sys, time, statistics

ROOT = pathlib.Path(__file__).resolve().parent.parent
LUMEN = ROOT.parent / "lumen" / "target" / "debug" / "lumen"
BUILD = ROOT / ".lumen-build"
OUT = ROOT / "bench.json"

def run_build():
    t = time.perf_counter()
    p = subprocess.run([str(LUMEN), "build", "--verbose"], cwd=ROOT,
                       capture_output=True, text=True)
    dt = time.perf_counter() - t
    txt = (p.stdout or "") + (p.stderr or "")
    m = re.search(r"模块 (\d+) 个：重编 (\d+)，命中缓存 (\d+)", txt)
    mods, re_, hit = (int(m.group(1)), int(m.group(2)), int(m.group(3))) if m else (None, None, None)
    return {"sec": round(dt, 3), "mods": mods, "rebuild": re_, "hit": hit,
            "rc": p.returncode, "err": "" if p.returncode == 0 else txt.strip()[-400:]}

def edit(path, old, new):
    p = ROOT / path
    s = p.read_text()
    if old not in s:
        raise SystemExit("pattern 不存在: %s" % path)
    p.write_text(s.replace(old, new, 1))

def cold():
    if BUILD.exists():
        shutil.rmtree(BUILD)
    return run_build()

def leaf(i=1):
    # 改叶子模块内部实现：gen130（不被任何模块依赖）里把一个常量 +1
    cands = sorted([q for q in (ROOT / "src").glob("gen[0-9][0-9].lm")])
    p = cands[-1]
    s = p.read_text()
    seed = re.search(r"local h = (\d+);", s).group(1)
    r = run_build()
    p.write_text(s.replace("local h = %s;" % seed, "local h = %d;" % (int(seed) + 1), 1))
    r2 = run_build()
    p.write_text(s)
    run_build()
    return r2

def types():
    # 改公共类型：Stat 增加一个字段（所有 gen 模块都用 Stat，看传播范围）
    p = ROOT / "src" / "types.lm"
    s = p.read_text()
    r = run_build()
    if "count: int, total: int, extra: int end" in s:
        raise SystemExit("已加过 extra")
    p.write_text(s.replace("count: int, total: int end", "count: int, total: int, extra: int end", 1))
    r2 = run_build()
    p.write_text(s)
    run_build()
    return r2

CASES = {"cold": cold, "leaf": leaf, "types": types}

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("case")
    ap.add_argument("--reps", type=int, default=3)
    a = ap.parse_args()
    cases = list(CASES) if a.case == "all" else [a.case]
    data = json.loads(OUT.read_text()) if OUT.exists() else {}
    for c in cases:
        rows = []
        for k in range(a.reps):
            rows.append(CASES[c]())
            print(c, k + 1, rows[-1], flush=True)
        secs = [r["sec"] for r in rows if r["rc"] == 0]
        data[c] = {
            "rows": rows,
            "median_sec": round(statistics.median(secs), 3) if secs else None,
            "min_sec": min(secs) if secs else None,
            "rebuild": [r["rebuild"] for r in rows],
            "mods": rows[-1]["mods"],
        }
        OUT.write_text(json.dumps(data, indent=2, ensure_ascii=False))
    print("written", OUT)

if __name__ == "__main__":
    main()