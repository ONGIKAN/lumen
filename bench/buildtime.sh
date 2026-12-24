#!/bin/bash
# 构建耗时基线：量 lumen 自身 release 全量构建与增量构建的墙钟时间，与基线对照。
#
# 背景：现有护栏（bench/guard.sh）只守运行时九内核的执行耗时，构建耗时一直无人看。
# 编译器/依赖改动把 release 构建拖慢一倍时，验收链没有任何读数能发现。本脚本补这一档。
#
# 测量口径（两次都是 cargo build --release --offline 的墙钟时间，秒，3 位小数）：
#   全量构建：`touch src/*.rs` 让本包全部源文件失效，再构建，量本包全量重编链路。
#             原先打算用 `cargo clean -p lumen` 删产物再编；实测本机离线状态下
#             clean -p 解析不到工作区包（Cargo.lock 里 mach2 在 registry 索引缺失，
#             离线 resolve 失败，`Removed 0 files`，rlib 并未删除），不可重复，故弃用。
#             局限：touch 只改 mtime、旧产物就地覆盖，不真正删 target；依赖（cranelift-*
#             等）产物复用缓存，全新检出首次构建（含依赖编译）会比本基线长。
#   增量构建：`touch src/main.rs` 让本包一个源文件失效，再构建。只量本包单文件失效
#             后的重编链路；依赖未动，不参与增量读数。
#
# 为什么默认容差 50% 而不是护栏的 25%：
#   运行时内核是短任务、稳态采样（子轮最小→中位数），噪声收得进几个百分点；构建耗时
#   是长任务，噪声来源多且量级大：本机 /home/user 是 10T 网络盘（IO 慢、缓存冷热
#   影响明显），机器共享、可能有其他 agent 并行 cargo build，codegen 阶段对 CPU 争用
#   敏感。25% 是给稳态运行时读数标定的，套到构建耗时上会误报不断；50% 只用来兜住
#   "明显变慢"（例如全量重编翻一倍），不掩盖真回归。容差不是降噪手段：
#   真要看变慢，先保证基线与对照在同一负载档下量（先 --update 再立刻对照）。
#
# 用法：
#   ./bench/buildtime.sh                 # 对照基线 bench/build_baseline.json
#   ./bench/buildtime.sh --update        # 本机实测重写基线，不做对照
#   ./bench/buildtime.sh --json <path>   # 另写机器可读 JSON（读数 + 总体判定 + 状态块）
#   ./bench/buildtime.sh --tolerance 60  # 放宽容差百分比（默认 50）
#   ./bench/buildtime.sh --strict-state  # 状态指纹不一致时直接 exit 2，不进耗时判定
#
# 选项：
#   --tolerance <pct>   慢于基线多少百分比判失败（默认 50；见上方口径说明）
#   --baseline <path>   基线文件路径（默认 bench/build_baseline.json）
#   --update            重写基线，不做对照
#   --json <path>       对照/更新模式下把读数、比值、状态块写成 JSON
#   --strict-state      状态指纹与基线不一致时 exit 2（默认只响亮告警，继续判定）
#
# 退出码：0 通过；1 慢于基线超阈值；2 环境/构建/状态硬错误（不是耗时问题）。
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT" || exit 2

# 自导 PATH：cron / 干净 shell 里 $HOME/.cargo/bin 可能不在 PATH，裸调拿不到 rustc，
# 指纹留空会误报"不可比"。CARGO_HOME 优先，兜底 $HOME/.cargo/bin。
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$HOME/.cargo/bin:$PATH"

# ---------- 参数 ----------
TOLERANCE=50
BASELINE_ARG="bench/build_baseline.json"
UPDATE=0
JSON_ARG=""
STRICT_STATE=0
while [ $# -gt 0 ]; do
  case "$1" in
    --tolerance) TOLERANCE="$2"; shift 2;;
    --baseline)  BASELINE_ARG="$2"; shift 2;;
    --update)    UPDATE=1; shift;;
    --json)      JSON_ARG="$2"; shift 2;;
    --strict-state) STRICT_STATE=1; shift;;
    -h|--help)   sed -n '2,40p' "$0"; exit 0;;
    *) echo "buildtime.sh: 未知参数 $1（用 --help 查看用法）" >&2; exit 2;;
  esac
done

# 内部读写用绝对路径；对外（屏幕消息、留档 JSON）一律记仓库根相对路径，
# 避免作者 worktree 绝对路径合并进主仓后悬空。测量阶段会 cd 到 lumen/，
# 不允许基线/JSON 落到 lumen/ 下。
case "$BASELINE_ARG" in /*) BASELINE_ABS="$BASELINE_ARG";; *) BASELINE_ABS="$ROOT/$BASELINE_ARG";; esac
BASELINE_REL="${BASELINE_ABS#$ROOT/}"
JSON_ABS=""
if [ -n "$JSON_ARG" ]; then
  case "$JSON_ARG" in /*) JSON_ABS="$JSON_ARG";; *) JSON_ABS="$ROOT/$JSON_ARG";; esac
fi
JSON_REL="${JSON_ABS#$ROOT/}"

# 与 bench/guard.sh 同口径：缺 jq 属于环境硬错误，明确报警，不许静默跳过。
if ! command -v jq >/dev/null 2>&1; then
  echo "buildtime.sh: 缺少必需工具 jq（解析 $BASELINE_REL）" >&2
  exit 2
fi

# 对照模式基线必须先于测量存在（否则白跑两轮构建）。
if [ "$UPDATE" -eq 0 ] && [ ! -f "$BASELINE_ABS" ]; then
  echo "buildtime.sh: 基线 $BASELINE_REL 不存在；先跑 ./bench/buildtime.sh --update" >&2
  exit 2
fi

# 非空闲判定阈值与 guard.sh 对齐：4 核机器上 1m loadavg > 2.0 视为有并行负载。
LOAD_IDLE_MAX=2.0

# ---------- 机器状态指纹 ----------
FP_OS="$(uname -srm)"
FP_NPROC="$(nproc 2>/dev/null || echo 0)"
FP_CPU_MODEL="$(grep -m1 'model name' /proc/cpuinfo 2>/dev/null | cut -d: -f2 | xargs)"
# rustc 版本：优先 rustc 直接读；取不到用 cargo --version 反推（cargo 与 rustc 同版本号
# 发布）；再取不到是环境硬错误，明确报警退出，不许留空指纹去误报"不可比"。
FP_RUSTC=""
if command -v rustc >/dev/null 2>&1; then
  FP_RUSTC="$(rustc --version 2>/dev/null | awk '{print $2}')"
fi
if [ -z "$FP_RUSTC" ] && command -v cargo >/dev/null 2>&1; then
  FP_RUSTC="$(cargo --version 2>/dev/null | awk '{print $2}')"
fi
if [ -z "$FP_RUSTC" ]; then
  echo "buildtime.sh: 取不到 rustc 版本（rustc/cargo 均不在 PATH），无法建机器指纹" >&2
  exit 2
fi
# rustc 大版本取 "1.100"（major.minor）；patch 号（1.100.1 的末段）不影响指纹可比性。
FP_RUSTC_MAJOR="$(echo "$FP_RUSTC" | awk -F. '{print $1"."$2}')"
read -r FP_LA1 FP_LA5 FP_LA15 _ < /proc/loadavg

# 墙钟计时：time_cmd <命令...>；命令失败时脚本按退出码退出，读数不写入基线。
measure() {
  local t0 t1
  t0="$(date +%s.%N)"
  "$@"
  local rc=$?
  t1="$(date +%s.%N)"
  awk -v a="$t1" -v b="$t0" -v rc="$rc" 'BEGIN{printf "%.3f %d", a-b, rc}'
}

# ---------- 两次测量 ----------
echo "== 全量构建：touch src/*.rs → cargo build --release --offline"
cd "$ROOT/lumen" || exit 2
touch src/*.rs
full_out="$(measure cargo build --release --offline)" || { echo "buildtime.sh: 全量构建失败" >&2; exit 2; }
FULL_SECS="${full_out%% *}"; FULL_RC="${full_out##* }"
if [ "$FULL_RC" -ne 0 ]; then
  echo "buildtime.sh: 全量构建退出码 $FULL_RC" >&2; exit 2
fi
echo "   全量构建 ${FULL_SECS}s"

echo "== 增量构建：touch src/main.rs → cargo build --release --offline"
touch src/main.rs
inc_out="$(measure cargo build --release --offline)" || { echo "buildtime.sh: 增量构建失败" >&2; exit 2; }
INC_SECS="${inc_out%% *}"; INC_RC="${inc_out##* }"
if [ "$INC_RC" -ne 0 ]; then
  echo "buildtime.sh: 增量构建退出码 $INC_RC" >&2; exit 2
fi
echo "   增量构建 ${INC_SECS}s"

NOW="$(date +%Y-%m-%dT%H:%M:%S%:z)"

# ---------- 更新模式 ----------
if [ "$UPDATE" -eq 1 ]; then
  # 负载档 --update 会记出脏基线（与 guard.sh 同一纪律）：响亮警告，但不阻断写盘。
  if awk -v la="$FP_LA1" -v lim="$LOAD_IDLE_MAX" 'BEGIN{exit !(la>lim)}'; then
    echo "buildtime.sh: ⚠ 机器状态非空闲（loadavg 1m=$FP_LA1 > $LOAD_IDLE_MAX），此刻 --update 会记出受邻居负载抬高的基线：" >&2
    echo "  建议空载后重跑 --update；基线与对照须在同一负载档下量才可比。" >&2
  fi

  mkdir -p "$(dirname "$BASELINE_ABS")"
  cat > "$BASELINE_ABS" <<EOF
{
  "schema": 1,
  "tool": "bench/buildtime.sh",
  "note": "本机实测构建耗时基线；跨机器不可直接比较，换机器/核数/rustc 大版本后请重跑 --update。绝对值受磁盘类型与并行负载影响，仅作同机同档对照。录制负载档见 fingerprint.loadavg_*；若非空闲档（1m > 2.0）录得，读数被邻居负载抬高，须空载后重录 --update。",
  "generated_at": "$NOW",
  "machine": {
    "os": "$FP_OS",
    "nproc": $FP_NPROC,
    "cpu_model": "$FP_CPU_MODEL",
    "rustc": "$FP_RUSTC"
  },
  "caliber": {
    "full": "touch src/*.rs 后 cargo build --release --offline（墙钟秒；本包全量重编，依赖产物复用 target 缓存）",
    "incremental": "touch src/main.rs 后 cargo build --release --offline（墙钟秒；仅本包单文件失效）"
  },
  "tolerance_pct_default": $TOLERANCE,
  "fingerprint": {
    "nproc": $FP_NPROC,
    "cpu_model": "$FP_CPU_MODEL",
    "rustc": "$FP_RUSTC",
    "rustc_major": "$FP_RUSTC_MAJOR",
    "loadavg_1": $FP_LA1,
    "loadavg_5": $FP_LA5,
    "loadavg_15": $FP_LA15
  },
  "timings": {
    "full_seconds": $FULL_SECS,
    "incremental_seconds": $INC_SECS
  }
}
EOF
  echo "== 构建耗时基线已写入 $BASELINE_REL（$FP_OS, $FP_NPROC 核, rustc $FP_RUSTC）"

  if [ -n "$JSON_ABS" ]; then
    mkdir -p "$(dirname "$JSON_ABS")" || exit 2
    cat > "$JSON_ABS" <<EOF
{
  "schema": 1,
  "tool": "bench/buildtime.sh",
  "generated_at": "$NOW",
  "mode": "update",
  "baseline_file": "$BASELINE_REL",
  "tolerance_pct": $TOLERANCE,
  "state": {
    "cpu_model": "$FP_CPU_MODEL",
    "nproc": $FP_NPROC,
    "rustc": "$FP_RUSTC",
    "state_mismatch": false,
    "state_reasons": []
  },
  "overall": "updated",
  "exit_code": 0,
  "timings": {"full_seconds": $FULL_SECS, "incremental_seconds": $INC_SECS, "full_pct": null, "incremental_pct": null}
}
EOF
    echo "== 构建耗时 JSON 已写入 $JSON_REL（更新模式）"
  fi
  exit 0
fi

# ---------- 对照模式 ----------
base_nproc="$(jq -r '.fingerprint.nproc // empty' "$BASELINE_ABS")"
base_cpu="$(jq -r '.fingerprint.cpu_model // empty' "$BASELINE_ABS")"
base_rustc_major="$(jq -r '.fingerprint.rustc_major // empty' "$BASELINE_ABS")"
base_full="$(jq -r '.timings.full_seconds // empty' "$BASELINE_ABS")"
base_inc="$(jq -r '.timings.incremental_seconds // empty' "$BASELINE_ABS")"

state_ok=1
state_reasons=()
if [ -z "$base_cpu" ]; then
  state_ok=0
  state_reasons+=("该基线无机器状态指纹，不可比，请空载重录 --update")
else
  if [ "$base_cpu" != "$FP_CPU_MODEL" ]; then
    state_ok=0
    state_reasons+=("CPU 型号与基线不同（基线：$base_cpu；本次：$FP_CPU_MODEL）")
  fi
  if [ -n "$base_nproc" ] && [ "$base_nproc" != "$FP_NPROC" ]; then
    state_ok=0
    state_reasons+=("核数与基线不同（基线 $base_nproc；本次 $FP_NPROC）")
  fi
  if [ -n "$base_rustc_major" ] && [ "$base_rustc_major" != "$FP_RUSTC_MAJOR" ]; then
    state_ok=0
    state_reasons+=("rustc 大版本与基线不同（基线 $base_rustc_major；本次 $FP_RUSTC_MAJOR）")
  fi
fi

if [ "$state_ok" -eq 0 ]; then
  echo "buildtime.sh: ⚠ 机器状态与基线不可比——本次读数与基线不可比，结论仅供参考：" >&2
  for r in "${state_reasons[@]}"; do echo "  - $r" >&2; done
  echo "  当前指纹：cpu_model=$FP_CPU_MODEL，nproc=$FP_NPROC，rustc=$FP_RUSTC，loadavg=$FP_LA1/$FP_LA5/$FP_LA15" >&2
  echo "  基线指纹：cpu_model=$base_cpu，nproc=$base_nproc，rustc_major=$base_rustc_major" >&2
  if [ "$STRICT_STATE" -eq 1 ]; then
    echo "  （--strict-state：状态不一致，退出 2，不进耗时判定。）" >&2
    exit 2
  fi
fi

# 百分比与超阈值判定（负值表示更快）
full_pct="$(awk -v c="$FULL_SECS" -v b="$base_full" 'BEGIN{printf "%.1f",(c-b)/b*100}')"
inc_pct="$(awk -v c="$INC_SECS" -v b="$base_inc" 'BEGIN{printf "%.1f",(c-b)/b*100}')"
full_over="$(awk -v p="$full_pct" -v t="$TOLERANCE" 'BEGIN{print (p>t)?1:0}')"
inc_over="$(awk -v p="$inc_pct" -v t="$TOLERANCE" 'BEGIN{print (p>t)?1:0}')"

fail=0; fail_list=""
printf "  %-12s %10s  基线 %10s  %+8s\n" "全量" "${FULL_SECS}s" "${base_full}s" "${full_pct}%"
if [ "$full_over" -eq 1 ]; then
  echo "  ✗ 全量构建超阈值 ${TOLERANCE}%"
  fail=1; fail_list="$fail_list full(+${full_pct}%)"
fi
printf "  %-12s %10s  基线 %10s  %+8s\n" "增量" "${INC_SECS}s" "${base_inc}s" "${inc_pct}%"
if [ "$inc_over" -eq 1 ]; then
  echo "  ✗ 增量构建超阈值 ${TOLERANCE}%"
  fail=1; fail_list="$fail_list inc(+${inc_pct}%)"
fi

if [ -n "$JSON_ABS" ]; then
  mkdir -p "$(dirname "$JSON_ABS")" || exit 2
  jreasons=""
  for r in "${state_reasons[@]}"; do
    [ -n "$jreasons" ] && jreasons="$jreasons,"
    jreasons="$jreasons\"$r\""
  done
  overall="pass"; [ "$fail" -eq 1 ] && overall="fail"
  cat > "$JSON_ABS" <<EOF
{
  "schema": 1,
  "tool": "bench/buildtime.sh",
  "generated_at": "$NOW",
  "mode": "compare",
  "baseline_file": "$BASELINE_REL",
  "tolerance_pct": $TOLERANCE,
  "state": {
    "cpu_model": "$FP_CPU_MODEL",
    "nproc": $FP_NPROC,
    "rustc": "$FP_RUSTC",
    "state_mismatch": $([ "$state_ok" -eq 0 ] && echo true || echo false),
    "state_reasons": [$jreasons]
  },
  "overall": "$overall",
  "exit_code": $fail,
  "timings": {"full_seconds": $FULL_SECS, "incremental_seconds": $INC_SECS, "full_pct": $full_pct, "incremental_pct": $inc_pct, "full_over_threshold": $full_over, "incremental_over_threshold": $inc_over}
}
EOF
  echo "== 构建耗时 JSON 已写入 $JSON_REL（总体：$overall）"
fi

if [ "$fail" -eq 0 ]; then
  if [ "$state_ok" -eq 0 ]; then
    echo "== 通过（注意：机器状态与基线不可比，结论仅供参考；详见上方告警）"
  else
    echo "== 通过：两次构建均在容差 ${TOLERANCE}% 内"
  fi
  exit 0
else
  echo "== 失败：${fail_list# }"
  exit 1
fi
