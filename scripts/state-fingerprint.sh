#!/bin/bash
# 机器状态指纹采集（bench/guard.sh 与 dev/verify-all.sh 共用）。
#
# 背景：基线若是在编译负载档记的，访存敏感内核会被拖慢数倍，护栏读数与基线不可比。
# 本脚本每次现编现跑一个固定内存带宽探针（bench/probe_bw.c，cc -O2），并采集
# CPU 型号 / 核数 / loadavg / steal，作为「本次运行机器状态」与基线指纹对照的依据。
#
# 用法：scripts/state-fingerprint.sh <build-dir>
#   build-dir：探针临时编译目录（脚本在其中生成 probe_bw 可执行文件与错误日志）
#
# 输出（stdout，key=value，每行一条）：
#   probe_ms=<墙钟毫秒（3 次最小）>  cpu_model=<...>  nproc=<n>
#   loadavg_1=<...>  loadavg_5=<...>  loadavg_15=<...>  steal=<jiffies>
#
# 退出码：0 正常；2 环境硬错误（缺 cc、探针源码缺失、编译失败、运行失败）。
set -u

BUILD_DIR="${1:?usage: state-fingerprint.sh <build-dir>}"
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

if ! command -v cc >/dev/null 2>&1; then
  echo "state-fingerprint: 缺少 cc（探针需 cc -O2 现编现跑）" >&2
  exit 2
fi

mkdir -p "$BUILD_DIR" || exit 2
probe_src="$ROOT_DIR/bench/probe_bw.c"
probe_bin="$BUILD_DIR/probe_bw"

if [ ! -f "$probe_src" ]; then
  echo "state-fingerprint: 缺少探针源码 $probe_src" >&2
  exit 2
fi

if ! cc -O2 -w "$probe_src" -o "$probe_bin" 2>"$BUILD_DIR/probe_bw.cc.err"; then
  echo "state-fingerprint: 探针编译失败：" >&2
  sed -n '1,5p' "$BUILD_DIR/probe_bw.cc.err" >&2
  exit 2
fi

probe_ms="$("$probe_bin" 2>"$BUILD_DIR/probe_bw.run.err")" || {
  echo "state-fingerprint: 探针运行失败：" >&2
  sed -n '1,5p' "$BUILD_DIR/probe_bw.run.err" >&2
  exit 2
}

cpu_model="$(grep -m1 'model name' /proc/cpuinfo 2>/dev/null | cut -d: -f2 | xargs)"
nproc_val="$(nproc 2>/dev/null || echo 0)"
read -r la1 la5 la15 _ < /proc/loadavg
# /proc/stat 的 cpu 行：$1=cpu $2=user $3=nice $4=system $5=idle $6=iowait
# $7=irq $8=softirq $9=steal $10=guest $11=guest_nice
steal="$(awk '/^cpu /{print $9; exit}' /proc/stat)"

echo "probe_ms=$probe_ms"
echo "cpu_model=$cpu_model"
echo "nproc=$nproc_val"
echo "loadavg_1=$la1"
echo "loadavg_5=$la5"
echo "loadavg_15=$la15"
echo "steal=$steal"
