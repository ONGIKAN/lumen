# Wave-6 护栏 A/B 方案（干净基线树 vs 合并树）

> 阶段二在**静默期**照本文件一步步执行。阶段一（白天、4 核被三个 Rust 包占满）禁止采性能数字。
> 纪律来源：`dev/ORG.md`「护栏基线的纪律」、`bench/BENCH.md`「护栏判定口径」、`bench/guard.sh`。
> 本文件只规定 A/B 对照流程与 `--update` 触发条件；净构建/增量构建耗时、`mm.lm` 峰值 RSS 的采集口径见阶段二报告。

## 0. 参与方与路径

| 角色 | 路径 | 说明 |
|---|---|---|
| 干净基线树 | `/home/user/Doubao/chats/38459291799475202/.work/w6base` | 未打本轮补丁的基线 commit，由总管准备好后保持不动 |
| 合并树 | `/home/user/Doubao/chats/38459291799475202/.work/w6sys` | 本轮合并后的工作树（本 worktree） |
| 基线文件 | `bench/baseline.json` | 本机实测基线；阶段一**不改数值** |

九内核（与 `bench/guard.sh` 一致）：`fib loop sieve arr float map sort struct matmul`，源码在 `bench/v2/<k>.lm`。

## 1. 前置条件（不满足就不开跑）

1. **静默期**：三个 Rust 包已编译结束、审查已结束；采集时机器上没有其它 `cargo`/`rustc`/`cc` 进程。
2. 两树 checkout 一致或明确：先记录各自 HEAD 与工作树状态：

```bash
BASE=/home/user/Doubao/chats/38459291799475202/.work/w6base
MERGED=/home/user/Doubao/chats/38459291799475202/.work/w6sys

git -C "$BASE" rev-parse HEAD;    git -C "$BASE" status --porcelain
git -C "$MERGED" rev-parse HEAD; git -C "$MERGED" status --porcelain
uname -srm; nproc; uptime
```

3. 工具链：两树用同一 `rustc` 版本（`rustc --version` 两边一致才允许对照）。
4. 采样口径固定：每内核 **N=5 个子轮，每子轮 M=3 次，子轮内取最小，再对 5 个最小取中位数**
   （与 `guard.sh` 默认 `--rounds 5 --repeats 3` 一致，数字才能与 `baseline.json` 口径对齐）。

## 2. 第一步：干净树先复跑基线（红灯归因）

按 `dev/ORG.md` 纪律第 1 条：护栏红灯先在干净基线树同机复跑同一内核，不要先改基线。

```bash
cd "$BASE"
export PATH=$HOME/.cargo/bin:$PATH
cargo build --release --offline   # 净构建耗时单独记录，不混入下面的 A/B
./bench/guard.sh
```

- 干净树自己也红 → 倾向归因于基线样本偏乐观或环境噪声，再进入第 3 步 A/B 确认。
- 干净树绿、合并树红 → 合并树可能引入回退，必须靠第 3 步交替 A/B 量化，不能直接 `--update`。
- 任何**校验和漂移**都是正确性回归：先修代码，不允许用 `--update` 覆盖（见第 5 节禁止事项）。

## 3. 第二步：交替 A/B 采样（各 ≥5 子轮）

### 3.1 编译两树的九内核二进制

```bash
for TREE in "$BASE" "$MERGED"; do
  bin="$TREE/lumen/target/release/lumen"
  [ -x "$bin" ] || { echo "缺 $bin"; exit 2; }
  for k in fib loop sieve arr float map sort struct matmul; do
    "$bin" build "$TREE/bench/v2/$k.lm" -o "/tmp/lumen-ab-$(basename "$TREE")-$k" || exit 2
  done
done
```

### 3.2 交替跑 5 个子轮（干净树 ↔ 合并树，错开时间漂移）

口径：每个内核在每个子轮内重复 3 次取最小；5 个子轮的最小再取中位数。
下面的循环把每轮每内核的最小读数写到 CSV，便于事后复核；中位数与比值在 3.3 汇总。

```bash
ROUNDS=5
REPEATS=3
CSV=/tmp/lumen-ab-samples.csv
: > "$CSV"

for r in $(seq 1 "$ROUNDS"); do
  for TREE in "$BASE" "$MERGED"; do
    tag=$(basename "$TREE")
    for k in fib loop sieve arr float map sort struct matmul; do
      best=""
      for m in $(seq 1 "$REPEATS"); do
        line=$("/tmp/lumen-ab-$tag-$k" 2>/dev/null)
        ms=$(echo "$line" | awk '{print $NF}')
        cs=$(echo "$line" | awk '{print $1}')
        [ -n "$ms" ] || { echo "$tag/$k 第 $m 次无读数"; exit 2; }
        if [ -z "$best" ] || [ "$(echo "$ms < $best" | bc)" -eq 1 ]; then best="$ms"; fi
      done
      echo "$r,$tag,$k,$best,$cs" >> "$CSV"
    done
  done
done
```

> 执行备注：
> - 每个子轮 3 次里取最小，剔除孤立上行尖刺；子轮之间交替，避免整段被瞬态拖慢。
> - 同一内核两树的校验和必须相同；不同即正确性回归，立即停手。
> - 采集时顺手记录 `procs`（机器上 cargo/rustc 进程数）；非 0 则本批数据作废重采。

### 3.3 汇总中位数与合并树/干净树比值

对 `$CSV` 按 `tag,k` 分组，取 5 个子轮最小值的中位数：

| 内核 | 干净树中位数 ms | 合并树中位数 ms | 合并/干净 | 判定 |
|---|---|---|---|---|
| fib | | | | |
| loop | | | | |
| sieve | | | | |
| arr | | | | |
| float | | | | |
| map | | | | |
| sort | | | | |
| struct | | | | |
| matmul | | | | |
| **几何平均** | | | | |

中位数算法与 `guard.sh` 一致：5 个值排序取第 3；几何平均 = 九项比值的几何平均。

## 4. 判定「合并树不明显慢于干净树」

**同时满足**以下三条，才算「合并树不明显慢于干净树」：

1. **逐项**：每个内核 `合并树中位数 / 干净树中位数 ≤ 1.25`（25%，与本地硬护栏默认容差同口径）；
2. **总体**：九内核几何平均 `合并/干净 ≤ 1.00`（合并树整体不得慢于干净树）；
3. 九个内核校验和与干净树逐一同值（无正确性漂移）。

### 4.1 触发 `--update` 的条件（全部满足）

1. 第 2 步干净树复跑已完成并归因；
2. 第 3 步 A/B 满足第 4 节三条判定；
3. 采样全程处于静默期，`procs=0`，机器负载已记录；
4. 执行重录（在**合并树**里跑，基线应反映本轮合并后的真实状态）：

```bash
cd "$MERGED"
./bench/guard.sh --update
```

5. 重录后**立刻复跑**一次硬护栏确认新基线自洽：

```bash
./bench/guard.sh
```

6. 按 `ORG.md` 纪律第 3 条，把「重录前后九内核数字 + A/B 中位数」写进当日 `dev/waves/<日期>.md`。

### 4.2 证据不足 → 不重录

出现任一情况，写「**不重录**」及理由，禁止凑数：

- 任一内核 `合并/干净 > 1.25`，或几何平均 `> 1.00`；
- 采样时机器非静默（有 cargo/rustc/cc 在跑），或读数被污染；
- 校验和漂移（先修代码，不属于基线问题）；
- 样本不足 5 子轮，或两树工具链/环境不一致。

## 5. 禁止事项（红线）

- **禁止用 `--tolerance` 放宽门槛让护栏变绿**；CI 上 60% 容差只是趋势观察，不算通过。
- 禁止白天非静默期采性能绝对值（4 核被并行编译占满，数字无效）。
- 禁止只跑一次或少于 5 子轮就录基线。
- 禁止手工编辑 `bench/baseline.json` 数值；重录只能走 `./bench/guard.sh --update`。
- 禁止用 `--update` 掩盖正确性回归（校验和漂移必须先修代码）。
- 阶段一禁止跑 `guard.sh`、禁止 `cargo clean`、禁止净构建计时；本方案的实测只在阶段二静默期进行。

## 6. 阶段二交付物（追加进同一份系统优化报告）

- 净构建耗时、增量构建耗时（两树分别记录，注明机器负载与工具链）；
- `bench/mm.lm` 峰值 RSS（用 `bench/measure.py` 采集，随数字披露其口径与局限）；
- 九内核 A/B 中位数对照表（第 3.3 节）与判定结论；
- 基线重录决定：`--update` 已执行 / 不重录（理由）；若重录，附重录前后九内核数字。
