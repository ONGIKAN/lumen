#!/usr/bin/env python3
# 轻量测量包装：本机没有 /usr/bin/time -v（GNU time 未安装），用 /proc 等价采集。
#
# 用法：bench/measure.py --tag <名称> -- <命令...>
# 输出（stdout 末行）：
#   tag=... wall_s=... peak_rss_kb=... exit=... procs=...
#
# 口径与局限（必须随数字一起披露）：
#   - wall_s：time.monotonic() 包住子进程树的等待时间（墙钟）。
#   - peak_rss_kb：轮询窗口内，根进程及其所有后代进程 /proc/<pid>/status 的
#     VmHWM（该进程历史峰值驻留集）取最大值。VmHWM 是单进程高水位，
#     不是进程树同一时刻的 RSS 求和；先于首次轮询退出的子进程采不到，
#     因此本数字是"树内单进程峰值"的下界，不等同于 `/usr/bin/time -v` 的
#     递归 Peak resident set size。
#   - 轮询间隔 50 ms；测量时若机器上另有 cargo/rustc 在跑，数字会被污染，
#     脚本在采集时顺手记录当前 cargo/rustc 进程数到 procs= 字段。
import os
import re
import subprocess
import sys
import time


def children(pid):
    try:
        with open(f"/proc/{pid}/task/{pid}/children") as f:
            return [int(x) for x in f.read().split()]
    except (FileNotFoundError, PermissionError):
        return []


def walk(pid, acc):
    acc.append(pid)
    for c in children(pid):
        walk(c, acc)


def vmhwm(pid):
    try:
        with open(f"/proc/{pid}/status") as f:
            for line in f:
                if line.startswith("VmHWM:"):
                    return int(line.split()[1])
    except (FileNotFoundError, PermissionError):
        pass
    return 0


def concurrent_cargo():
    n = 0
    for pid in os.listdir("/proc"):
        if not pid.isdigit():
            continue
        try:
            with open(f"/proc/{pid}/cmdline", "rb") as f:
                cmd = f.read().replace(b"\0", b" ").decode(errors="replace")
        except (FileNotFoundError, PermissionError):
            continue
        if re.search(r"cargo|rustc", cmd):
            n += 1
    return n


def main():
    argv = sys.argv[1:]
    tag = ""
    if argv[0] == "--tag":
        tag = argv[1]
        argv = argv[2:]
    if argv[0] == "--":
        argv = argv[1:]
    if not argv:
        print("用法: measure.py --tag <名称> -- <命令...>", file=sys.stderr)
        return 2

    started = time.monotonic()
    proc = subprocess.Popen(argv)
    peak = 0
    while proc.poll() is None:
        pids = []
        walk(proc.pid, pids)
        for p in pids:
            peak = max(peak, vmhwm(p))
        time.sleep(0.05)
    rc = proc.returncode
    wall = time.monotonic() - started
    print(f"tag={tag} wall_s={wall:.3f} peak_rss_kb={peak} exit={rc} "
          f"procs={concurrent_cargo()}")
    return rc


if __name__ == "__main__":
    sys.exit(main())
