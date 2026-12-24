#!/bin/bash
# 护栏基线重录前的 A/B 复核（2026-12-24，Wave-12）：
# 同一台机器、同一会话、交替 A/B，比 v0.14.0 编译器与 v0.15.0（本轮 HEAD）编出的九内核。
# 目的：判定 bench/guard.sh 报的 arr +207% / struct +305% 是代码回归还是换了宿主机的量测伪影。
# 前提：.work/w12ab-bin 下已有 o_<k>（v0.14.0 编译）与 n_<k>（v0.15.0 编译）九个内核。
set -u
cd "$(dirname "$0")/../../.work/w12ab-bin" || exit 1
python3 - <<'PY'
import subprocess, statistics
kernels="fib loop sieve arr float map sort struct matmul".split()
print(f"{'kernel':10}{'v0.14.0':>10}{'v0.15.0':>10}{'delta%':>9}{'min_old':>9}{'min_new':>9}")
for k in kernels:
    a=[];b=[]
    for t in range(5):
        for tag,arr in (("o",a),("n",b)):
            out=subprocess.run([f"./{tag}_{k}"],capture_output=True,text=True).stdout.split()
            arr.append(float(out[-1]))
    m0,m1=statistics.median(a),statistics.median(b)
    print(f"{k:10}{m0:10.3f}{m1:10.3f}{(m1-m0)/m0*100:+9.1f}{min(a):9.3f}{min(b):9.3f}")
PY
