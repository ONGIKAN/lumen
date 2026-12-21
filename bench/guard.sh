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
# 用法：
#   ./bench/guard.sh                 # 对照基线，默认容差 25%，exit 0 通过 / exit 1 超阈值
#   ./bench/guard.sh --tolerance 60  # 放宽容差（CI runner 噪声大时用，见 ci.yml 注释）
#   ./bench/guard.sh --update        # 本机实测重写 baseline.json（含机器信息与方差标签）
#   ./bench/guard.sh --json <path>   # 另写机器可读 JSON（九内核读数 + 总体判定），供留档与次日比对
#
# 选项：
#   --tolerance <pct>   慢于基线多少百分比判失败（默认 25；硬门槛，不因高方差自动放宽）
#   --rounds <N>        子轮个数（默认 5）；每子轮重复 --repeats 次取最小
#   --repeats <M>       每个子轮内的重复次数（默认 3）
#   --baseline <path>   基线文件路径（默认 bench/baseline.json）
#   --update            重写基线，不做对照
#   --json <path>       对照模式下把九内核 {名字, 实测 ms, 基线 ms, 比值, 是否超阈值} 与总体判定
#                       写成 JSON；退出码、--tolerance / --update 语义均不变。
#
# 退出码：0 通过；1 超阈值或校验和漂移；2 环境/构建硬错误（不是性能问题）。
# 说明：测量复用 v2 内核自带的内部 clock() 计时（输出末列毫秒），不改既有测量逻辑；
#       护栏只做稳健采样、中位数比较与校验和核对，不替代 BENCH.md 的跨语言对测。
set -u
cd "$(dirname "$0")/.." || exit 2

# ---------- 参数 ----------
TOLERANCE=25
ROUNDS=5
REPEATS=3
BASELINE="bench/baseline.json"
UPDATE=0
JSON_PATH=""
while [ $# -gt 0 ]; do
  case "$1" in
    --tolerance) TOLERANCE="$2"; shift 2;;
    --rounds)    ROUNDS="$2"; shift 2;;
    --repeats)   REPEATS="$2"; shift 2;;
    --baseline)  BASELINE="$2"; shift 2;;
    --update)    UPDATE=1; shift;;
    --json)      JSON_PATH="$2"; shift 2;;
    -h|--help)
      sed -n '2,28p' "$0"; exit 0;;
    *) echo "guard.sh: 未知参数 $1（用 --help 查看用法）" >&2; exit 2;;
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

# ---------- 采集每内核样本：N 子轮 × M 次，子轮取最小，再对最小取中位数 ----------
echo "== 每内核 ${ROUNDS} 子轮 × ${REPEATS} 次（子轮最小→中位数），容差 ${TOLERANCE}%"
declare -A MEDIAN CHECKSUM SAMPLES BLOCK_MINS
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
  "schema": 2,
  "tool": "bench/guard.sh",
  "note": "本机实测基线；跨机器不可直接比较，换机器后请重跑 --update。高方差标签由本轮样本方差计算，不等于放宽门槛。",
  "generated_at": "$NOW",
  "machine": {
    "os": "$OS",
    "cores": $CORES,
    "rustc": "$RUSTC",
    "lumen_binary": "$LUMEN",
    "lumen_version": "$LVER"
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
      ukernels="$ukernels{\"name\":\"$k\",\"median_ms\":${MEDIAN[$k]},\"baseline_ms\":null,\"ratio\":null,\"pct_over\":null,\"over_threshold\":false,\"checksum\":\"${CHECKSUM[$k]}\",\"checksum_drift\":false}"
    done
    cat > "$JSON_PATH" <<EOF
{
  "schema": 1,
  "tool": "bench/guard.sh",
  "generated_at": "$NOW",
  "mode": "update",
  "baseline_file": "$BASELINE",
  "tolerance_pct": $TOLERANCE,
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

fail=0
fail_list=""
# --json 留档用的每内核记录（与屏幕打印同一份读数，不改判定口径）
declare -a J_NAME J_CUR J_BASE J_PCT J_OVER J_DRIFT J_CS
for k in $KERNELS; do
  base_cs="$(jq -r ".kernels.\"$k\".checksum" "$BASELINE")"
  base_ms="$(jq -r ".kernels.\"$k\".median_ms" "$BASELINE")"
  cur_ms="${MEDIAN[$k]}"

  # 校验和核对：漂移说明正确性回归，直接判失败
  if [ "$base_cs" != "${CHECKSUM[$k]}" ]; then
    printf "  %-8s 校验和漂移：期望 %s，实际 %s\n" "$k" "$base_cs" "${CHECKSUM[$k]}"
    J_NAME+=("$k"); J_CUR+=("$cur_ms"); J_BASE+=("$base_ms"); J_PCT+=("null")
    J_OVER+=(1); J_DRIFT+=(1); J_CS+=("${CHECKSUM[$k]}")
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
  J_OVER+=("$over"); J_DRIFT+=(0); J_CS+=("${CHECKSUM[$k]}")
done

# ---------- --json 留档：九内核读数 + 总体判定（不影响退出码与屏幕判定） ----------
if [ -n "$JSON_PATH" ]; then
  mkdir -p "$(dirname "$JSON_PATH")" || exit 2
  J_NOW="$(date +%Y-%m-%dT%H:%M:%S%:z)"
  J_OVERALL="pass"; J_EXIT=0
  [ "$fail" -eq 1 ] && { J_OVERALL="fail"; J_EXIT=1; }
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
    jkernels="$jkernels{\"name\":\"${J_NAME[$i]}\",\"median_ms\":${J_CUR[$i]},\"baseline_ms\":${J_BASE[$i]},\"ratio\":${ratio},\"pct_over\":${pct_json},\"over_threshold\":$([ "${J_OVER[$i]}" -eq 1 ] && echo true || echo false),\"checksum\":\"${J_CS[$i]}\",\"checksum_drift\":$([ "${J_DRIFT[$i]}" -eq 1 ] && echo true || echo false)}"
  done
  cat > "$JSON_PATH" <<EOF
{
  "schema": 1,
  "tool": "bench/guard.sh",
  "generated_at": "$J_NOW",
  "mode": "compare",
  "baseline_file": "$BASELINE",
  "tolerance_pct": $TOLERANCE,
  "overall": "$J_OVERALL",
  "exit_code": $J_EXIT,
  "kernels": [$jkernels]
}
EOF
  echo "== 护栏 JSON 已写入 $JSON_PATH（总体：$J_OVERALL）"
fi

if [ "$fail" -eq 0 ]; then
  echo "== 通过：全部用例在容差 ${TOLERANCE}% 内"
  exit 0
else
  echo "== 失败：${fail_list# }"
  exit 1
fi
