#!/bin/bash
# 性能护栏：用 bench/v2 的九个 Lumen 内核跑 N 轮取中位数，与 baseline.json 基线比较。
#
# 用法：
#   ./bench/guard.sh                 # 对照基线，默认容差 25%，exit 0 通过 / exit 1 超阈值
#   ./bench/guard.sh --tolerance 60  # 放宽容差（CI runner 噪声大时用，见 ci.yml 注释）
#   ./bench/guard.sh --update        # 本机实测重写 baseline.json（含机器信息）
#
# 选项：
#   --tolerance <pct>   慢于基线多少百分比判失败（默认 25）
#   --rounds <N>        每个内核跑多少轮取中位数（默认 7）
#   --baseline <path>   基线文件路径（默认 bench/baseline.json）
#   --update            重写基线，不做对照
#
# 退出码：0 通过；1 超阈值或校验和漂移；2 环境/构建硬错误（不是性能问题）。
# 说明：测量复用 v2 内核自带的内部 clock() 计时（输出末列毫秒），不改既有测量逻辑；
#       护栏只做中位数比较与校验和核对，不替代 BENCH.md 的跨语言对测。
set -u
cd "$(dirname "$0")/.." || exit 2

# ---------- 参数 ----------
TOLERANCE=25
ROUNDS=7
BASELINE="bench/baseline.json"
UPDATE=0
while [ $# -gt 0 ]; do
  case "$1" in
    --tolerance) TOLERANCE="$2"; shift 2;;
    --rounds)    ROUNDS="$2"; shift 2;;
    --baseline)  BASELINE="$2"; shift 2;;
    --update)    UPDATE=1; shift;;
    *) echo "guard.sh: 未知参数 $1" >&2; exit 2;;
  esac
done

# 九个内核（与 bench/v2/run.sh 一致；内部自计时，输出：校验和 <毫秒>）
KERNELS="fib loop sieve arr float map sort struct matmul"

# ---------- 前置依赖：jq 解析基线 JSON；缺失属于环境硬错误（exit 2） ----------
if ! command -v jq >/dev/null 2>&1; then
  echo "guard.sh: 缺少必需工具 jq（解析 bench/baseline.json）" >&2
  exit 2
fi

# ---------- 定位 lumen 二进制 ----------
LUMEN=""
for cand in ./lumen/target/release/lumen ./lumen/target/debug/lumen; do
  if [ -x "$cand" ]; then LUMEN="$cand"; break; fi
done
if [ -z "$LUMEN" ]; then
  echo "guard.sh: 找不到 lumen 可执行文件（release / debug 都没有）" >&2
  exit 2
fi

TMPDIR_BUILD="$(mktemp -d /tmp/lumen-guard.XXXXXX)" || exit 2
trap 'rm -rf "$TMPDIR_BUILD"' EXIT

# ---------- 构建内核（一次） ----------
echo "== 构建基准内核（$LUMEN）"
for k in $KERNELS; do
  src="bench/v2/$k.lm"
  if [ ! -f "$src" ]; then
    echo "guard.sh: 缺少内核源码 $src" >&2; exit 2
  fi
  if ! "$LUMEN" build "$src" -o "$TMPDIR_BUILD/$k" >/dev/null 2>"$TMPDIR_BUILD/$k.err"; then
    echo "guard.sh: 内核 $k 构建失败：" >&2
    sed -n '1,5p' "$TMPDIR_BUILD/$k.err" >&2
    exit 2
  fi
done

# ---------- 跑一轮：输出校验和字符串与毫秒 ----------
run_once() {
  local bin="$1"
  local out
  out="$("$bin" 2>/dev/null)" || return 1
  # 末列是内核内部计时（毫秒），首列是校验和（原样保留字符串，避免浮点解析差异）
  echo "$out" | awk '{print $1"\t"$NF}'
}

# 中位数：sort -n 后取中间；偶数轮取中间两值的均值
median() {
  local vals=("$@") n mid
  n=${#vals[@]}
  [ "$n" -eq 0 ] && { echo "0"; return; }
  mapfile -t sorted < <(printf '%s\n' "${vals[@]}" | sort -n)
  mid=$((n/2))
  if [ $((n % 2)) -eq 1 ]; then
    echo "${sorted[$mid]}"
  else
    awk -v a="${sorted[$mid-1]}" -v b="${sorted[$mid]}" 'BEGIN{printf "%.3f",(a+b)/2}'
  fi
}

# ---------- 采集每内核样本 ----------
echo "== 每内核 $ROUNDS 轮，取中位数（容差 ${TOLERANCE}%）"
declare -A MEDIAN CHECKSUM SAMPLES
for k in $KERNELS; do
  local_samples=()
  local_cs=""
  for ((r=0; r<ROUNDS; r++)); do
    line="$(run_once "$TMPDIR_BUILD/$k")" || { echo "guard.sh: $k 运行失败" >&2; exit 2; }
    cs="${line%%	*}"; ms="${line##*	}"
    local_cs="$cs"
    local_samples+=("$ms")
  done
  CHECKSUM[$k]="$local_cs"
  SAMPLES[$k]="${local_samples[*]}"
  MEDIAN[$k]="$(median "${local_samples[@]}")"
done

# ---------- 两种模式 ----------
if [ "$UPDATE" -eq 1 ]; then
  # 采集机器信息
  OS="$(uname -srm)"
  CORES="$(nproc)"
  RUSTC="$(rustc --version 2>/dev/null | awk '{print $2}')"
  LVER="$("$LUMEN" version 2>/dev/null | awk '{print $2}')"
  NOW="$(date +%Y-%m-%dT%H:%M:%S%:z)"

  # 组装 kernels JSON
  kjson=""
  for k in $KERNELS; do
    [ -n "$kjson" ] && kjson="$kjson,"
    kjson="$kjson\"$k\":{\"checksum\":\"${CHECKSUM[$k]}\",\"median_ms\":${MEDIAN[$k]},\"rounds\":$ROUNDS,\"samples_ms\":[$(echo "${SAMPLES[$k]}" | awk '{for(i=1;i<=NF;i++){printf (i>1?",":"")$i}}')]}"
  done

  mkdir -p "$(dirname "$BASELINE")"
  cat > "$BASELINE" <<EOF
{
  "schema": 1,
  "tool": "bench/guard.sh",
  "note": "本机实测基线；跨机器不可直接比较，换机器后请重跑 --update。",
  "generated_at": "$NOW",
  "machine": {
    "os": "$OS",
    "cores": $CORES,
    "rustc": "$RUSTC",
    "lumen_binary": "$LUMEN",
    "lumen_version": "$LVER"
  },
  "rounds": $ROUNDS,
  "tolerance_pct_default": $TOLERANCE,
  "kernels": {$kjson}
}
EOF
  echo "== 基线已写入 $BASELINE（$OS, $CORES 核, rustc $RUSTC）"
  exit 0
fi

# ---------- 对照模式 ----------
if [ ! -f "$BASELINE" ]; then
  echo "guard.sh: 基线 $BASELINE 不存在；先跑 ./bench/guard.sh --update" >&2
  exit 2
fi

fail=0
fail_list=""
for k in $KERNELS; do
  base_cs="$(jq -r ".kernels.\"$k\".checksum" "$BASELINE")"
  base_ms="$(jq -r ".kernels.\"$k\".median_ms" "$BASELINE")"
  cur_ms="${MEDIAN[$k]}"

  # 校验和核对：漂移说明正确性回归，直接判失败
  if [ "$base_cs" != "${CHECKSUM[$k]}" ]; then
    printf "  %-8s 校验和漂移：期望 %s，实际 %s\n" "$k" "$base_cs" "${CHECKSUM[$k]}"
    fail=1; fail_list="$fail_list $k(校验和漂移)"; continue
  fi

  # 慢于基线的百分比（负值表示更快）
  pct="$(awk -v c="$cur_ms" -v b="$base_ms" 'BEGIN{printf "%.1f",(c-b)/b*100}')"
  over="$(awk -v p="$pct" -v t="$TOLERANCE" 'BEGIN{print (p>t)?1:0}')"
  if [ "$over" -eq 1 ]; then
    printf "  %-8s %8.3f ms  基线 %8.3f ms  %+6.1f%%  ✗ 超阈值 %s%%\n" \
      "$k" "$cur_ms" "$base_ms" "$pct" "$TOLERANCE"
    fail=1; fail_list="$fail_list $k(+${pct}%)"
  else
    printf "  %-8s %8.3f ms  基线 %8.3f ms  %+6.1f%%  ✓\n" \
      "$k" "$cur_ms" "$base_ms" "$pct"
  fi
done

if [ "$fail" -eq 0 ]; then
  echo "== 通过：全部用例在容差 ${TOLERANCE}% 内"
  exit 0
else
  echo "== 失败：${fail_list# }"
  exit 1
fi
