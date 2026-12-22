#!/bin/bash
# S25 复核：v0.6.0 与 v0.12.0 在同一会话、同一机器、交替 A/B 上跑九个 bench 内核。
# 用法：在仓库根执行 ./dev/artifacts/2026-12-22/ab-v060-vs-v012.sh
# 前提：.work/w10-ab 下已有 o_<k>.bin（v0.6.0 编译）与 n_<k>.bin（v0.12.0 编译）
set -u
cd "$(dirname "$0")/../.." || exit 1
cd .work/w10-ab || exit 1
python3 - <<'EOF'
import subprocess, statistics
kernels="fib loop sieve arr float map sort struct matmul".split()
print(f"{'kernel':10}{'v0.6.0':>10}{'v0.12.0':>10}{'delta%':>9}{'min060':>9}{'min012':>9}")
for k in kernels:
    a=[];b=[]
    for trial in range(5):
        for tag,arr in (("o",a),("n",b)):
            out=subprocess.run([f"./{tag}_{k}.bin"],capture_output=True,text=True).stdout.split()
            arr.append(float(out[-1]))
    m0,m1=statistics.median(a),statistics.median(b)
    print(f"{k:10}{m0:10.3f}{m1:10.3f}{(m1-m0)/m0*100:+9.1f}{min(a):9.3f}{min(b):9.3f}")
EOF
