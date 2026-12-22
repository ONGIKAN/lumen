#!/bin/bash
# 性能护栏：用 bench/v2 的九个 Lumen 内核做采样，与 baseline.json 基线比较。
#
# 判定口径（高方差稳健口径，2026-12-19 起；见 bench/BENCH.md「护栏判定口径」一节）：
#   每个内核跑 N 个子轮（--rounds），每子轮重复 M 次（--repeats），取该子轮 M 次
#   的最小值；再对 N 个子轮最小值取中位数作为本内核护栏读数。
#   - 子轮最小值：剔除落在单个子轮内的孤立上行尖刺（一次慢读数不影响本块取值）；
#   - 子轮最小值的中位数：抵抗某个子轮整段被瞬态拖慢，是对已去尖刺最小值的稳健中心倾向。
#   这套口径只在「采样 / 取中心值」层面降噪，不靠放宽 --tolerance 来变绿。
#
# 机器状态指纹（2026-12-22 起；见 bench/BENCH.md「机器状态指纹与基线可比性」一节）：
#   基线若在编译负载档记的，访存敏感内核会被拖慢数倍，读数与基线不可比。每次运行
#   现编现跑固定带宽探针（bench/probe_bw.c），连同 CPU 型号 / 核数 / loadavg /
#   steal 一起记入基线；对照模式下比对，不一致就响亮告警，不再静默通过。
#
# 用法：
#   ./bench/guard.sh                 # 对照基线，默认容差 25%，exit 0 通过 / exit 1 超阈值
#   ./bench/guard.sh --tolerance 60  # 放宽容差（CI runner 噪声大时用，见 ci.yml 注释）
#   ./bench/guard.sh --update        # 本机实测重写 baseline.json（含机器信息与方差标签）
#   ./bench/guard.sh --json <path>   # 另写机器可读 JSON（九内核读数 + 总体判定 + 状态块）
#
# 选项：
#   --tolerance <pct>   慢于基线多少百分比判失败（默认 25；硬门槛，不因高方差自动放宽）
#   --rounds <N>        子轮个数（默认 7）；每子轮重复 --repeats 次取最小
#   --repeats <M>       每个子轮内的重复次数（默认 3）
#   --baseline <path>   基线文件路径（默认 bench/baseline.json）
#   --update            重写基线，不做对照
#   --json <path>       对照模式下把九内核 {名字, 实测 ms, 基线 ms, 比值, 是否超阈值, cv_pct}
#                       与总体判定写成 JSON；退出码、--tolerance / --update 语义均不变。
#                       cv_pct = 各子轮最小值的标准差 ÷ 中位数 × 100（保留 1 位小数），
#                       只做方差标注，不参与判定、不改门槛。注意与基线里 pooled 样本的
#                       cv_pct 口径不同：基线那项是标准差/均值，这里是标准差/中位数。
#   --strict-state      状态指纹与基线不一致时直接 exit 2，不进性能判定（默认只告警）。
#
# 退出码：0 通过；1 超阈值或校验和漂移；2 环境/构建/状态硬错误（不是性能问题）。
# 说明：测量复用 v2 内核自带的内部 clock() 计时（输出末列毫秒），不改既有测量逻辑；
#       护栏只做稳健采样、中位数比较、校验和核对与状态指纹比对，不替代 BENCH.md 的跨语言对测。
set -u
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT" || exit 2

# ---------- 参数 ----------
TOLERANCE=25
# 2026-12-22 总管定：默认子轮数 5 → 7。本机 arr/struct/float 的 CV 常有 10~20%，
# 5 子轮取中位数的中心值不稳（struct 曾 5.875/7.194/8.046 三连跳）；7 子轮 × 3 次稳态下
# 同一内核重复采样的中位数漂移收进 1~3%，护栏判定才有意义。基线也按 7×3 录，口径一致。
ROUNDS=7
REPEATS=3
BASELINE="bench/baseline.json"
UPDATE=0
JSON_PATH=""
STRICT_STATE=0
while [ $# -gt 0 ]; do
  case "$1" in
    --tolerance) TOLERANCE="$2"; shift 2;;
    --rounds)    ROUNDS="$2"; shift 2;;
    --repeats)   REPEATS="$2"; shift 2;;
    --baseline)  BASELINE="$2"; shift 2;;
    --update)    UPDATE=1; shift;;
    --json)      JSON_PATH="$2"; shift 2;;
    --strict-state) STRICT_STATE=1; shift;;
    -h|--help)
      sed -n '2,37p' "$0"; exit 0;;
    *) echo "guard.sh: 未知参数 $1（用 --help 查看用法）" >&2; exit 2;;
  esac
done

# 状态指纹判定阈值（依据本机实测样本标定，标定数据见 bench/BENCH.md）：
#   STATE_PROBE_TOL_PCT：探针读数相对基线的允许偏差百分比；
#   LOAD_IDLE_MAX：1 分钟 loadavg 上限，超过即视为非空闲。
#
# 2026-12-22 总管裁定（合并验收时实测，理由与数据见 dev/waves/2026-12-22.md §七）：
#   本机 L3 = 320 MiB，8 MiB 探针是**缓存驻留**的，它测不出访存带宽争用（4 个 memchurn
#   并发时读数 1.01~1.02 ms，与空载 1.05 ms 无差别），反而对"上一次负载留下的页/缓存状态"
#   敏感：同一天空载复跑出现过 1.096 → 1.991（+82%）的漂移，把正常读数误判成"不可比"。
#   所以它只作为**内存状态粗指标**保留（带宽=100%），真正的负载判定交给 loadavg
#   （真实事故档 loadavg 4.2~5.3，空载 0.33，区分度足够）与 CPU 型号/核数。
#   LOAD_IDLE_MAX 取 2.0 而不是 1.0：护栏**自己**要编九个内核，一次运行期间 1m loadavg
#   会被自己顶到 0.9~1.1（实测），把阈值钉在 1.0 会让"空闲机器 + 正在跑护栏"这种正常情形
#   反复告警。真实事故档（4 个 cargo build 并发）的 loadavg 是 4.2~5.3，2.0 仍能一刀切开。
STATE_PROBE_TOL_PCT=100
LOAD_IDLE_MAX=2.0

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

# ---------- 机器状态指纹：探针现编现跑 + CPU/load/steal ----------
# 采集失败属于环境硬错误（缺 cc、探针编译/运行失败），exit 2，不静默继续。
FP_PROBE_MS=""; FP_CPU_MODEL=""; FP_NPROC=""; FP_LA1=""; FP_LA5=""; FP_LA15=""; FP_STEAL="0"
FP_OUT="$(mktemp)" || exit 2
if ! "$ROOT/scripts/state-fingerprint.sh" "$TMPDIR_BUILD/state" > "$FP_OUT" 2>"$TMPDIR_BUILD/state.err"; then
  echo "guard.sh: 机器状态指纹采集失败：" >&2
  sed -n '1,5p' "$TMPDIR_BUILD/state.err" >&2
  exit 2
fi
while IFS='=' read -r k v; do
  case "$k" in
    probe_ms)   FP_PROBE_MS="$v";;
    cpu_model)  FP_CPU_MODEL="$v";;
    nproc)      FP_NPROC="$v";;
    loadavg_1)  FP_LA1="$v";;
    loadavg_5)  FP_LA5="$v";;
    loadavg_15) FP_LA15="$v";;
    steal)      FP_STEAL="${v:-0}";;
  esac
done < "$FP_OUT"
rm -f "$FP_OUT"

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

# ---------- 跑一次：输出校验和字符串与毫秒 ----------
run_once() {
  local bin="$1"
  local out
  out="$("$bin" 2>/dev/null)" || return 1
  # 末列是内核内部计时（毫秒），首列是校验和（原样保留字符串，避免浮点解析差异）
  echo "$out" | awk '{print $1"\t"$NF}'
}

# 中位数：sort -n 后取中间；偶数个取中间两值的均值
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

# 子轮最小值的 CV%（仅 --json 留档标注；不参与判定、不改门槛）：
# cv_pct = stddev(各子轮最小值) / median(各子轮最小值) × 100，保留 1 位小数。
# 标准差取总体口径（sqrt(var/n)），与 classify() 里 pooled 样本的方差口径一致；
# 分母是中位数（稳健中心倾向），不是均值。
cv_block() {
  local mins="$1"
  awk -v s="$mins" 'BEGIN{
    n=split(s,a," ");
    if(n==0){printf "0.0"; exit}
    for(i=1;i<=n;i++)x[i]=a[i]+0;
    for(i=1;i<=n;i++)for(j=i+1;j<=n;j++)if(x[j]<x[i]){t=x[i];x[i]=x[j];x[j]=t}
    med=(n%2?x[(n+1)/2]:(x[n/2]+x[n/2+1])/2);
    mean=0; for(i=1;i<=n;i++)mean+=x[i]; mean/=n;
    var=0; for(i=1;i<=n;i++)var+=(x[i]-mean)*(x[i]-mean);
    sd=sqrt(var/n);
    cv=(med>0?sd/med*100:0);
    printf "%.1f", cv
  }'
}

# ---------- 采集每内核样本：N 子轮 × M 次，子轮取最小，再对最小取中位数 ----------
echo "== 每内核 ${ROUNDS} 子轮 × ${REPEATS} 次（子轮最小→中位数），容差 ${TOLERANCE}%"
declare -A MEDIAN CHECKSUM SAMPLES BLOCK_MINS CVJSON
for k in $KERNELS; do
  local_samples=()
  local_block_mins=()
  local_cs=""
  for ((r=0; r<ROUNDS; r++)); do
    local_block=()
    for ((m=0; m<REPEATS; m++)); do
      line="$(run_once "$TMPDIR_BUILD/$k")" || { echo "guard.sh: $k 运行失败" >&2; exit 2; }
      cs="${line%%	*}"; ms="${line##*	}"
      local_cs="$cs"
      local_samples+=("$ms")
      local_block+=("$ms")
    done
    # 子轮内取最小，剔除孤立尖刺
    bmin="$(printf '%s\n' "${local_block[@]}" | sort -n | head -1)"
    local_block_mins+=("$bmin")
  done
  CHECKSUM[$k]="$local_cs"
  SAMPLES[$k]="${local_samples[*]}"
  BLOCK_MINS[$k]="${local_block_mins[*]}"
  MEDIAN[$k]="$(median "${local_block_mins[@]}")"
  CVJSON[$k]="$(cv_block "${local_block_mins[*]}")"
done

# 从一组毫秒样本计算方差标签（CV% 与上抬带 band%，供报告/基线标注，不用于放宽门槛）。
# 阈值依据本轮 pooled 60 次/内核实测：高方差 = band≥20% 或 >25% 上抬样本占比≥25%。
classify() { # 输出 "cv% band% share_over25% high(0/1)"
  local samples="$1"
  awk -v s="$samples" 'BEGIN{
    n=split(s,a," ");
    mn=1e30; mean=0;
    for(i=1;i<=n;i++){v=a[i]+0; mean+=v; if(v<mn)mn=v}
    mean/=n;
    var=0; over=0;
    for(i=1;i<=n;i++){v=a[i]+0; var+=(v-mean)*(v-mean); if(v>1.25*mn)over++}
    sd=sqrt(var/n); cv=(mean>0?sd/mean*100:0);
    # 上抬带用中位数口径更稳：对样本排序取中位数，再算 (med-min)/min
    for(i=1;i<=n;i++)x[i]=a[i]+0;
    for(i=1;i<=n;i++)for(j=i+1;j<=n;j++)if(x[j]<x[i]){t=x[i];x[i]=x[j];x[j]=t}
    med=(n%2?x[(n+1)/2]:(x[n/2]+x[n/2+1])/2);
    band=(mn>0?(med-mn)/mn*100:0);
    share=over/n*100;
    high=(band>=20||share>=25)?1:0;
    printf "%.2f %.2f %.2f %d", cv, band, share, high
  }'
}

# ---------- 两种模式 ----------
if [ "$UPDATE" -eq 1 ]; then
  # 采集机器信息
  OS="$(uname -srm)"
  CORES="$(nproc)"
  RUSTC="$(rustc --version 2>/dev/null | awk '{print $2}')"
  LVER="$("$LUMEN" version 2>/dev/null | awk '{print $2}')"
  NOW="$(date +%Y-%m-%dT%H:%M:%S%:z)"

  # 更新前先核当前机器状态：非空闲时响亮警告（不阻断写盘；按 BENCH.md 重录协议空载后再录）。
  update_idle=1
  update_reasons=()
  if awk -v la="$FP_LA1" -v lim="$LOAD_IDLE_MAX" 'BEGIN{exit !(la>lim)}'; then
    update_idle=0
    update_reasons+=("当前非空闲（loadavg 1m=$FP_LA1 > $LOAD_IDLE_MAX）")
  fi
  if [ "$update_idle" -eq 0 ]; then
    echo "guard.sh: ⚠ 机器状态非空闲，此刻 --update 会记出脏基线：" >&2
    for r in "${update_reasons[@]}"; do echo "  - $r" >&2; done
    echo "  请按 bench/BENCH.md「基线重录协议」确认空载后再跑 --update。" >&2
  fi

  # 组装 kernels JSON
  kjson=""
  for k in $KERNELS; do
    read -r CV BAND SHARE HIGH < <(classify "${SAMPLES[$k]}")
    [ -n "$kjson" ] && kjson="$kjson,"
    kjson="$kjson\"$k\":{\"checksum\":\"${CHECKSUM[$k]}\",\"median_ms\":${MEDIAN[$k]},\"rounds\":$ROUNDS,\"repeats\":$REPEATS,\"cv_pct\":${CV},\"band_pct\":${BAND},\"share_over25_pct\":${SHARE},\"high_variance\":${HIGH},\"samples_ms\":[$(echo "${SAMPLES[$k]}" | awk '{for(i=1;i<=NF;i++){printf (i>1?",":"")$i}}')]}"
  done

  mkdir -p "$(dirname "$BASELINE")"
  cat > "$BASELINE" <<EOF
{
  "schema": 3,
  "tool": "bench/guard.sh",
  "note": "本机实测基线；跨机器不可直接比较，换机器后请重跑 --update。高方差标签由本轮样本方差计算，不等于放宽门槛。基线可比性以 fingerprint 状态指纹为准。",
  "generated_at": "$NOW",
  "machine": {
    "os": "$OS",
    "cores": $CORES,
    "rustc": "$RUSTC",
    "lumen_binary": "$LUMEN",
    "lumen_version": "$LVER"
  },
  "fingerprint": {
    "probe_ms": $FP_PROBE_MS,
    "cpu_model": "$FP_CPU_MODEL",
    "nproc": $FP_NPROC,
    "loadavg_1": $FP_LA1,
    "loadavg_5": $FP_LA5,
    "loadavg_15": $FP_LA15,
    "steal": $FP_STEAL,
    "probe_at": "$NOW"
  },
  "rounds": $ROUNDS,
  "repeats": $REPEATS,
  "tolerance_pct_default": $TOLERANCE,
  "caliber": "N 子轮 × M 次取子轮最小，再对最小取中位数",
  "kernels": {$kjson}
}
EOF
  echo "== 基线已写入 $BASELINE（$OS, $CORES 核, rustc $RUSTC）"

  # --json 留档（更新模式）：无对照基线，baseline/比值/超阈值字段写 null / false。
  if [ -n "$JSON_PATH" ]; then
    mkdir -p "$(dirname "$JSON_PATH")" || exit 2
    ukernels=""
    for k in $KERNELS; do
      [ -n "$ukernels" ] && ukernels="$ukernels,"
      ukernels="$ukernels{\"name\":\"$k\",\"median_ms\":${MEDIAN[$k]},\"baseline_ms\":null,\"ratio\":null,\"pct_over\":null,\"over_threshold\":false,\"checksum\":\"${CHECKSUM[$k]}\",\"checksum_drift\":false,\"cv_pct\":${CVJSON[$k]}}"
    done
    cat > "$JSON_PATH" <<EOF
{
  "schema": 1,
  "tool": "bench/guard.sh",
  "generated_at": "$NOW",
  "mode": "update",
  "baseline_file": "$BASELINE",
  "tolerance_pct": $TOLERANCE,
  "state": {
    "probe_ms": $FP_PROBE_MS,
    "cpu_model": "$FP_CPU_MODEL",
    "nproc": $FP_NPROC,
    "loadavg_1": $FP_LA1,
    "loadavg_5": $FP_LA5,
    "loadavg_15": $FP_LA15,
    "steal": $FP_STEAL,
    "baseline_fingerprint_present": true,
    "state_mismatch": false,
    "state_reasons": []
  },
  "overall": "updated",
  "exit_code": 0,
  "kernels": [$ukernels]
}
EOF
    echo "== 护栏 JSON 已写入 $JSON_PATH（更新模式）"
  fi
  exit 0
fi

# ---------- 对照模式 ----------
if [ ! -f "$BASELINE" ]; then
  echo "guard.sh: 基线 $BASELINE 不存在；先跑 ./bench/guard.sh --update" >&2
  exit 2
fi

# 口径一致性核对（只告警到 stderr，不放宽门槛、不改退出码）：基线采样子轮数 / 次数 /
# 所用二进制必须与本次一致；不一致时中位数性能读数可能不可比，亮红提示留档。
base_rounds="$(jq -r '.rounds // empty' "$BASELINE")"
base_repeats="$(jq -r '.repeats // empty' "$BASELINE")"
base_bin="$(jq -r '.machine.lumen_binary // empty' "$BASELINE")"
if [ -n "$base_rounds" ] && [ "$base_rounds" != "$ROUNDS" ]; then
  echo "guard.sh: 口径警告：基线子轮数 $base_rounds ≠ 当前 $ROUNDS（中位数口径可能不可比）" >&2
fi
if [ -n "$base_repeats" ] && [ "$base_repeats" != "$REPEATS" ]; then
  echo "guard.sh: 口径警告：基线每子轮次数 $base_repeats ≠ 当前 $REPEATS" >&2
fi
if [ -n "$base_bin" ] && [ "$base_bin" != "$LUMEN" ]; then
  echo "guard.sh: 口径警告：基线基于 $base_bin，本次使用 $LUMEN（release/debug 口径可能不可比）" >&2
fi

# ---------- 状态指纹比对 ----------
base_fp_probe="$(jq -r '.fingerprint.probe_ms // empty' "$BASELINE")"
base_fp_cpu="$(jq -r '.fingerprint.cpu_model // empty' "$BASELINE")"
base_fp_nproc="$(jq -r '.fingerprint.nproc // empty' "$BASELINE")"
base_fp_la1="$(jq -r '.fingerprint.loadavg_1 // empty' "$BASELINE")"
base_fp_steal="$(jq -r '.fingerprint.steal // empty' "$BASELINE")"

state_ok=1
state_reasons=()
if [ -z "$base_fp_probe" ]; then
  # 旧基线：没有指纹字段。读进来不许崩、不许直接判失败，但必须明确提示不可比。
  state_ok=0
  state_reasons+=("该基线无机器状态指纹，不可比，请空载重录")
else
  # 探针读数偏差（与基线同机同口径；偏差超阈值说明机器带宽争用状态不同）
  probe_pct="$(awk -v c="$FP_PROBE_MS" -v b="$base_fp_probe" 'BEGIN{printf "%.1f",(c-b)/b*100}')"
  if awk -v p="$probe_pct" -v t="$STATE_PROBE_TOL_PCT" 'BEGIN{exit !(p>t || p<-t)}'; then
    state_ok=0
    state_reasons+=("探针读数 $FP_PROBE_MS ms 偏离基线 $base_fp_probe ms（$probe_pct%，容差 $STATE_PROBE_TOL_PCT%）")
  fi
  # 当前机器是否非空闲
  if awk -v la="$FP_LA1" -v lim="$LOAD_IDLE_MAX" 'BEGIN{exit !(la>lim)}'; then
    state_ok=0
    state_reasons+=("当前机器非空闲（loadavg 1m=$FP_LA1，上限 $LOAD_IDLE_MAX）")
  fi
  # CPU 型号 / 核数变化（跨机器不可比）
  if [ -n "$base_fp_cpu" ] && [ "$base_fp_cpu" != "$FP_CPU_MODEL" ]; then
    state_ok=0
    state_reasons+=("CPU 型号与基线不同（基线：$base_fp_cpu；本次：$FP_CPU_MODEL）")
  fi
  if [ -n "$base_fp_nproc" ] && [ "$base_fp_nproc" != "$FP_NPROC" ]; then
    state_ok=0
    state_reasons+=("核数与基线不同（基线 $base_fp_nproc；本次 $FP_NPROC）")
  fi
fi

if [ "$state_ok" -eq 0 ]; then
  echo "guard.sh: ⚠ 机器状态与基线不可比——本次读数与基线不可比，结论仅供参考：" >&2
  for r in "${state_reasons[@]}"; do echo "  - $r" >&2; done
  echo "  当前指纹：probe_ms=$FP_PROBE_MS，cpu_model=$FP_CPU_MODEL，nproc=$FP_NPROC，loadavg=$FP_LA1/$FP_LA5/$FP_LA15，steal=$FP_STEAL" >&2
  if [ -n "$base_fp_probe" ]; then
    echo "  基线指纹：probe_ms=$base_fp_probe，cpu_model=$base_fp_cpu，nproc=$base_fp_nproc，loadavg 1m=$base_fp_la1，steal=$base_fp_steal" >&2
  fi
  if [ "$STRICT_STATE" -eq 1 ]; then
    echo "  （--strict-state：状态不一致，退出 2，不进性能判定。）" >&2
    exit 2
  fi
fi

fail=0
fail_list=""
# --json 留档用的每内核记录（与屏幕打印同一份读数，不改判定口径）
declare -a J_NAME J_CUR J_BASE J_PCT J_OVER J_DRIFT J_CS J_CV
for k in $KERNELS; do
  base_cs="$(jq -r ".kernels.\"$k\".checksum" "$BASELINE")"
  base_ms="$(jq -r ".kernels.\"$k\".median_ms" "$BASELINE")"
  cur_ms="${MEDIAN[$k]}"

  # 校验和核对：漂移说明正确性回归，直接判失败
  if [ "$base_cs" != "${CHECKSUM[$k]}" ]; then
    printf "  %-8s 校验和漂移：期望 %s，实际 %s\n" "$k" "$base_cs" "${CHECKSUM[$k]}"
    J_NAME+=("$k"); J_CUR+=("$cur_ms"); J_BASE+=("$base_ms"); J_PCT+=("null")
    J_OVER+=(1); J_DRIFT+=(1); J_CS+=("${CHECKSUM[$k]}"); J_CV+=("${CVJSON[$k]}")
    fail=1; fail_list="$fail_list $k(校验和漂移)"; continue
  fi

  # 慢于基线的百分比（负值表示更快）
  pct="$(awk -v c="$cur_ms" -v b="$base_ms" 'BEGIN{printf "%.1f",(c-b)/b*100}')"
  over="$(awk -v p="$pct" -v t="$TOLERANCE" 'BEGIN{print (p>t)?1:0}')"

  # 方差标签：优先用基线留存样本分类（记录期的 pooled 数据，更稳）；基线无样本时
  # 才退回本轮样本。本轮 CV/上抬带仍随结果打印，做交叉印证；标签不降低失败门槛。
  read -r CV BAND SHARE HIGH < <(classify "${SAMPLES[$k]}")
  base_samples="$(jq -r ".kernels.\"$k\".samples_ms // [] | join(\" \")" "$BASELINE")"
  base_high="$(jq -r ".kernels.\"$k\".high_variance // empty" "$BASELINE")"
  HIGH_B="$HIGH"
  if [ -n "$base_samples" ]; then
    read -r _ _ _ BH < <(classify "$base_samples")
    HIGH_B="$BH"
  elif [ -n "$base_high" ]; then
    HIGH_B="$base_high"
  fi
  tag=""
  [ "$HIGH_B" -eq 1 ] && tag="[高方差]"
  if [ "$over" -eq 1 ]; then
    printf "  %-8s %8.3f ms  基线 %8.3f ms  %+6.1f%%  %s ✗ 超阈值 %s%%（CV %s%%，上抬带 %s%%）\n" \
      "$k" "$cur_ms" "$base_ms" "$pct" "$tag" "$TOLERANCE" "$CV" "$BAND"
    fail=1; fail_list="$fail_list $k(+${pct}%)"
  else
    printf "  %-8s %8.3f ms  基线 %8.3f ms  %+6.1f%%  ✓ %s（CV %s%%，上抬带 %s%%）\n" \
      "$k" "$cur_ms" "$base_ms" "$pct" "$tag" "$CV" "$BAND"
  fi
  J_NAME+=("$k"); J_CUR+=("$cur_ms"); J_BASE+=("$base_ms"); J_PCT+=("$pct")
  J_OVER+=("$over"); J_DRIFT+=(0); J_CS+=("${CHECKSUM[$k]}"); J_CV+=("${CVJSON[$k]}")
done

# ---------- --json 留档：九内核读数 + 总体判定 + 状态块（不影响退出码与屏幕判定） ----------
if [ -n "$JSON_PATH" ]; then
  mkdir -p "$(dirname "$JSON_PATH")" || exit 2
  J_NOW="$(date +%Y-%m-%dT%H:%M:%S%:z)"
  J_OVERALL="pass"; J_EXIT=0
  [ "$fail" -eq 1 ] && { J_OVERALL="fail"; J_EXIT=1; }
  # 状态块：基线是否带指纹、本次是否状态不可比、不可比原因列表，供 CI 归档比对。
  fp_present="false"; [ -n "$base_fp_probe" ] && fp_present="true"
  fp_mismatch="false"; [ "$state_ok" -eq 0 ] && fp_mismatch="true"
  jreasons=""
  for r in "${state_reasons[@]}"; do
    [ -n "$jreasons" ] && jreasons="$jreasons,"
    jreasons="$jreasons\"$r\""
  done
  jkernels=""
  for ((i=0; i<${#J_NAME[@]}; i++)); do
    [ -n "$jkernels" ] && jkernels="$jkernels,"
    # 比值 = 实测 / 基线；基线缺失（漂移分支）写 null
    if [ "${J_DRIFT[$i]}" -eq 1 ]; then
      ratio="null"; pct_json="null"
    else
      ratio="$(awk -v c="${J_CUR[$i]}" -v b="${J_BASE[$i]}" 'BEGIN{printf "%.3f",(b>0?c/b:0)}')"
      pct_json="${J_PCT[$i]}"
    fi
    jkernels="$jkernels{\"name\":\"${J_NAME[$i]}\",\"median_ms\":${J_CUR[$i]},\"baseline_ms\":${J_BASE[$i]},\"ratio\":${ratio},\"pct_over\":${pct_json},\"over_threshold\":$([ "${J_OVER[$i]}" -eq 1 ] && echo true || echo false),\"checksum\":\"${J_CS[$i]}\",\"checksum_drift\":$([ "${J_DRIFT[$i]}" -eq 1 ] && echo true || echo false),\"cv_pct\":${J_CV[$i]}}"
  done
  cat > "$JSON_PATH" <<EOF
{
  "schema": 1,
  "tool": "bench/guard.sh",
  "generated_at": "$J_NOW",
  "mode": "compare",
  "baseline_file": "$BASELINE",
  "tolerance_pct": $TOLERANCE,
  "state": {
    "probe_ms": $FP_PROBE_MS,
    "cpu_model": "$FP_CPU_MODEL",
    "nproc": $FP_NPROC,
    "loadavg_1": $FP_LA1,
    "loadavg_5": $FP_LA5,
    "loadavg_15": $FP_LA15,
    "steal": $FP_STEAL,
    "baseline_fingerprint_present": $fp_present,
    "state_mismatch": $fp_mismatch,
    "state_reasons": [$jreasons]
  },
  "overall": "$J_OVERALL",
  "exit_code": $J_EXIT,
  "kernels": [$jkernels]
}
EOF
  echo "== 护栏 JSON 已写入 $JSON_PATH（总体：$J_OVERALL）"
fi

if [ "$fail" -eq 0 ]; then
  if [ "$state_ok" -eq 0 ]; then
    echo "== 通过（注意：机器状态与基线不可比，结论仅供参考；详见上方告警）"
  else
    echo "== 通过：全部用例在容差 ${TOLERANCE}% 内"
  fi
  exit 0
else
  echo "== 失败：${fail_list# }"
  exit 1
fi
