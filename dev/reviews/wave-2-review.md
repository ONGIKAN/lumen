# Wave-2 审查报告：P1–P5 补丁独立复核

> 审查人：刻薄项目经理。方法：每个补丁在 `HEAD` 干净 worktree 上单独 `git apply --check` 后落地，自行复跑 `cargo build --release --offline`、`cargo test --offline`，再做点穴式复核；报告里的"已验证"一律不作为证据。
> 环境：云主机 4C7G，gcc 11.4.0，Python 3.12，cargo 全程 `--offline`。基线 HEAD `af39fd0`（v0.4.0 已合并推送）：`cargo test` 52 项全绿（18 checker / 10 fmt_inline / 2 grammar / 1 interp / 3 lsp_completion / 4 lsp_definition / 1 native / 3 new_project / 5 question / 1 robust / 2 rt_split / 2 stdlib）。
> 复核 worktree：`.work/rev2/p1..p5` 与合体树 `.work/rev2/all`，共享 target 缓存 `.work/rev2/shared-target`；审完已全部删除。
> 环境备忘：Rust 不在默认 PATH，每条命令先 `export PATH=$HOME/.cargo/bin:$PATH`；worktree 内 `lumen/target` 软链共享缓存以兼容 verify.sh / bootstrap.sh 写死的路径。

---

## 一、总体结论表

| 编号 | 工作包 | 评级 | 一句话理由 |
|---|---|---|---|
| P1 | 内建遮蔽统一（用户函数/extern 优先于 24 个内建） | **通过** | 自建探针双档对拍一致；52 项既有测试零改动、53 全绿；checker 仅 9 行重排非大手术；自举固定点仍成立；未遮蔽内建行为未退化。 |
| P2 | std 第二批 map / set / json | **通过** | 三示例三档（解释/编译/golden）逐字节一致；20 键扩容+删除压缩压力探针查得回、无泄漏；int[] 顶替 bool[] 的偏离在报告/源码注释/docs 三处披露。 |
| P3 | LSP rename + rangeFormatting | **通过** | 真实 stdio JSON-RPC 会话跑通：单文件 rename 编辑可执行、跨文件双 uri、四类拒绝名单回 `-32602`、range 外行字节零改动；既有 7 条 LSP 断言未改。 |
| P4 | `lumen.toml [deps]` + 增量 manifest | **通过** | 自建多工程目录验证命中/重编/损坏/版本不符/缺依赖五分支；老工程无 `[deps]` 输出逐字节不变；新源码无 unwrap/panic；既有测试零改动。 |
| P5 | 性能护栏 + 官网/文档同步 | **通过（合并前必须回改 3 处过时 LSP 表述）** | baseline 中位数与样本逐一吻合、本机重跑同量级；慢一倍与校验和漂移两条失败路径均真触发 exit 1；index.html 能力均可在仓库核实；但其 README/官网/ROADMAP 仍写"lsp 无重命名/范围格式化"，与 P3 矛盾。 |

**合体结论**：源码文件在五补丁间不相交；手工合并源码树后 `cargo build --release` 13.19s 成功，`cargo test` 85 项全绿（52+1+2+21+7），`verify.sh` 21/21，`bootstrap.sh` C1==C2（193025 字节 C）固定点成立。

---

## 二、逐份详审

### P1 — 内建遮蔽统一

#### 待核清单（报告自述 → 复核结果）

| # | 报告说法 | 结果 | 证据 |
|---|---|---|---|
| 1 | `cargo build --release --offline` 通过，warning 数不增 | ✅ | `Finished release profile [optimized] target(s) in 15.00s`；`warning: 'lumen' (lib) generated 8 warnings`，与基线一致。 |
| 2 | 52 项既有测试一条未删改，新增 1 项 `builtin_shadow`，合计 53 全绿 | ✅ | `cargo test --offline`：53 passed / 0 failed。`git diff HEAD -- lumen/tests/` 除新文件 `builtin_shadow.rs` 外零 diff；既有测试文件未被改动。 |
| 3 | 用户函数/extern 遮蔽内建后，解释档与 C 编译档逐字节一致（自建探针，非报告自带） | ✅ | 探针：用户 `len` 遮蔽内建 → 两档均 `42`；用户 `substr` 遮蔽内建返回 `"SHADOW"` 且 `has_error()=1`；未遮蔽内建 `ord/chr/parse_int` 解析仍正确。`lumen run` 与 `lumen build` 产物输出逐字节相同。 |
| 4 | 改了解析优先级后自举固定点仍成立 | ✅ | `./selfhost/bootstrap.sh`：`C1 == C2，固定点成立（193025 字节的 C）`；`FAST=1 ./verify.sh` 21/21 通过。 |
| 5 | checker 是"最小改动"，不是重排大手术 | ✅ | `checker.rs` 内建判定兜底移到用户函数/extern/闭包之后，实际改动 9 行；`codegen.rs` 在 push 快路径与内建 `builtin_c_name` 分支加 `!declared` 守卫，`try_while_push` 遇 push 遮蔽返回 false；`interp.rs` 删除开头内建优先抢先分支，兜底移到 extern 之后。 |
| 6 | 24 个内建名与自举源码 97 个函数/extern 名零重名碰撞 | ✅ | 逐一比对无重名；无碰撞意味着遮蔽规则落地不会误伤编译器自举。 |
| 7 | 未遮蔽内建行为未退化 | ✅ | 探针中 `ord("A")=65`、`chr(66)="B"`、`parse_int("7")=7` 两档正确；stdlib 5 项旧测试随 53 全绿。 |

#### 代码挑刺

- 输入路径无 `unwrap()/expect()/panic!` 新增；守卫为布尔判断回退，不炸。
- 报告 §6 自披露两项缺口，复核属实：① 闭包内局部绑定遮蔽未单测；② `sarr_scan_exp` 扫描路径未加遮蔽守卫（保守方向，宁可漏判遮蔽也不误伤）。均为下一轮补强项，不构成本轮打回理由。
- 文档：`Lumen-语法规格.md`、`docs/std.md` §4 改写与实现一致；未发现注释与代码背离。

#### 必须修的点（无阻断项；下一轮）

1. 补闭包局部遮蔽的单测与 `sarr_scan_exp` 守卫。
2. 确认闭包捕获变量在 lookup 链中的优先级与函数声明一致。

---

### P2 — std 第二批 map / set / json

#### 待核清单（报告自述 → 复核结果）

| # | 报告说法 | 结果 | 证据 |
|---|---|---|---|
| 1 | 52 项既有测试零改动，新增 2 项 `stdlib2`，合计 55 全绿 | ✅ | `cargo test --offline`：55 passed / 0 failed；`git diff HEAD -- lumen/src/` 为空——本包未动编译器代码。 |
| 2 | map_demo / set_demo / json_demo 三示例在解释档、编译档、golden expected 三向逐字节一致 | ✅ | 三示例分别走 `lumen run`、`lumen build` 产物、`*.out` expected，三向比对无差异；`FAST=1 ./verify.sh` 21/21。 |
| 3 | 哈希表扩容与删除压缩在 20 键以上压力下仍查得回 | ✅ | 自建探针：20 键装入 cap=4 表（扩容生效）后删偶数键，剩 10 个；奇数键 miss 0、偶数键无泄漏 leaked 0、`k7=7`；解释档与编译档结果一致。 |
| 4 | 边界行为：空集、union/inter、JSON 转义、奇数键对写错误槽 | ✅ | 空集 `len=0`；union=4 / inter=2；JSON 转义引号/反斜杠/换行正确往返；`json_obj` 奇数键对写错误槽返回 `{}`；两档一致。 |
| 5 | `used` 以 int[] 0/1 顶替 bool[] 的偏离已写入 docs 与报告，未隐瞒 | ✅ | 三处可核：报告 §4.1、`std/map.lm` 头部注释、`docs/std.md` §4（line 171）。根因：C 后端 `lm_idx_set` 缺 `T_BARR/T_SARR` 槽位写回分支，属编译器侧待补缺口，不是本包偷偷改实现。 |
| 6 | 既有测试未被删改 | ✅ | `lumen/tests/stdlib.rs` 零 diff；新增仅 `stdlib2.rs`。 |

#### 代码挑刺

- 探针未复现报告未声称的能力：`json_float` 的 NaN/Inf/科学计数法未断言、并发场景未测——报告 §5 已披露，不构成"未测包装成已验证"。
- 注意（合并时处理）：p2 工作树 `docs/std.md` 仍残留 wave-1 旧表述（substr 行"仅 C 编译档"、§4 旧撞墙点描述），该区域由 P1 改写，合并时以 P1 文本为准。

#### 必须修的点（无阻断项；下一轮）

1. 编译器侧补 `T_BARR/T_SARR` 槽位写回，让 map/set 可换回真实 bool[]。
2. json 模块补 NaN/Inf/科学计数法往返与键校验。

---

### P3 — LSP rename + rangeFormatting

#### 待核清单（报告自述 → 复核结果）

| # | 报告说法 | 结果 | 证据 |
|---|---|---|---|
| 1 | 52 项既有测试零改动，新增 16 rename + 5 format，合计 73 全绿 | ✅ | `cargo test --offline`：73 passed / 0 failed（`lsp_rename.rs` 16、`lsp_format.rs` 5）；`common/mod.rs` 仅加 capabilities 快照只读访问，既有 7 条 LSP 测试断言未改。 |
| 2 | 真实 stdio JSON-RPC 会话：initialize 回报 renameProvider / documentRangeFormattingProvider | ✅ | 自建 Python 驱动（Content-Length 帧，真实拉起 `lumen lsp` 子进程）：initialize 响应两能力均 `true`。 |
| 3 | 单文件 rename 的 WorkspaceEdit 可执行 | ✅ | `greet→hello` 返回 2 条 TextEdit；落盘应用后 `greet` 消失、`hello` 出现两处，结果正确。 |
| 4 | 跨文件 rename 真返回双 uri | ✅ | `helper→helper2` 返回 `a2.lm` + `b.lm` 双 uri，两边编辑均可执行。 |
| 5 | 拒绝名单真拒绝：关键字 / 内建 / main / 非法名 | ✅ | 关键字 `if`、内建 `print`、入口 `main`、非法 `1abc`、`foo bar` 全部回 `-32602`（InvalidParams）。 |
| 6 | rangeFormatting 不改到范围外字节 | ✅ | 格式化返回一条整行 TextEdit；range 外行 2..6 逐字节一致，文件行数 9 不变。 |
| 7 | 未打开文档 rename / rangeFormatting 返回 null | ✅ | live 驱动对未打开文档两请求均 `null`；不存在的名字返回 null。 |
| 8 | 冲突检测 / 解析失败 / 私有函数不跨文件改名 | ✅ | 由 16+5 条单测覆盖并随 cargo test 绿；此三条未在 live 会话复现（驱动卡在握手后帧解析，原因未定位），证据以单测为准。 |

#### 代码挑刺

- 已知局限（报告 §5 披露，复核属实）：闭包变量改名精度有限；非 ASCII 标识符、URL decode 未处理；无 hover / 全文档格式化。
- `serverInfo` 版本仍报 0.3.1（与 src VERSION 一致），已披露。
- 未发现输入路径 unwrap；请求缺字段走 null/错误响应，不 panic。

#### 必须修的点（无阻断项；下一轮）

1. 闭包捕获变量在 rename 链中的定位精度。
2. 非 ASCII 标识符的 UTF-8/UTF-16 位置换算补探针。

---

### P4 — `lumen.toml [deps]` + 增量 manifest

#### 待核清单（报告自述 → 复核结果）

| # | 报告说法 | 结果 | 证据 |
|---|---|---|---|
| 1 | 52 项既有测试零改动，新增 3 deps + 4 manifest，合计 59 全绿 | ✅ | `cargo test --offline`：59 passed / 0 failed；既有测试文件零 diff。 |
| 2 | `[deps]` 用真实多工程目录验证命中 | ✅ | 自建 `/tmp/w4probe4`：`std/math.lm` + `A/lumen.toml`（`[deps] std="../std"`）+ `A/src/main.lm` `import math.lm` 调 `gcd`。首次构建重编 2 / 命中 0；无改动二次构建重编 0 / 命中 2；改 main.lm 后重编 1 / 命中 1。`gcd(20,35)=5`、`gcd(-12,-18)=6`。 |
| 3 | manifest 命中真省掉 cc | ✅ | 命中分支直接复用缓存产物，不再走 C 编译；二次构建 0 重编印证。 |
| 4 | 损坏 / 版本不符 / 删 manifest 全量重建且不崩 | ✅ | 删 manifest、损坏 manifest（乱码）、版本不符（`version:99`）三种均全量重建重编 2 / 命中 0；进程正常退出无 panic。 |
| 5 | dep 目录不存在真报错退出 | ✅ | 依赖缺失 exit=1，消息带依赖名 `std`、原始路径 `../nope`、解析后路径 `./../nope`。 |
| 6 | 老工程（无 `[deps]`）行为逐字节不变 | ✅ | `demo/` 老工程输出与报告基线逐字节一致：`44 / 15 / n=7 / 3 / 出错: 除数为零 / 0 / 20`；二次构建命中 2 / 0。 |
| 7 | 自举与 verify 不退化 | ✅ | `verify.sh` 21/21；`bootstrap.sh` C1==C2 固定点成立。 |
| 8 | 新源码无输入路径 panic | ✅ | `manifest.rs / loader.rs / toml.rs` 通读无 `unwrap()/expect()/panic!`；manifest 容错：缺失/损坏/版本不符返回 `None` 走全量重建。 |

#### 实现细节核实

- manifest 哈希：FNV-1a 64（offset `0xcbf29ce484222325`，prime `0x100000001b3`），`MANIFEST_VERSION=1`；内容哈希不含时间戳/随机数，可重复命中。
- 已知边界（披露）：传递依赖不递归；legacy / emit-c 模式未纳入 manifest；命中仍生成 `.c` 临时文件。

#### 必须修的点（无阻断项；下一轮）

1. 传递依赖递归解析。
2. manifest 覆盖 legacy / emit-c 构建模式。

---

### P5 — 性能护栏 + 官网/文档同步

#### 待核清单（报告自述 → 复核结果）

| # | 报告说法 | 结果 | 证据 |
|---|---|---|---|
| 1 | 52 项既有测试不变全绿 | ✅ | `cargo test --offline`：52 passed / 0 failed；本包无 src 改动。 |
| 2 | baseline.json 数字来自本机真跑，非估算 | ✅ | 九内核 `median_ms` 与 `samples_ms` 中位数逐一吻合（fib 3.755 / loop 59.737 / sieve 5.511 / arr 9.083 / float 10.809 / map 2.626 / sort 6.905 / struct 5.716 / matmul 7.389）；本机重跑中位数与基线同量级，偏差 ≤7%，九项校验和与基线一致。 |
| 3 | 护栏真能失败（人为改坏基线验证 exit 1） | ✅ | ① 把 arr 基线中位数改 1.0 → 实测 +589.5% ✗ 失败 exit=1；② 把 fib 校验和改 0 → 校验和漂移 exit=1。两条失败路径均真触发，不是只放行。 |
| 4 | index.html 未写仓库不存在的能力 | ✅ | v040 五张卡片逐项核实：std 导出计数 math 10 / string 15 / list 10（grep 实测）；`v32_question.lm` 存在；`cmd_new` 存在。 |
| 5 | CI 护栏接入 | ✅ | `ci.yml`：linux 9 step（原 4 + 护栏）、windows 4 step；护栏 step `continue-on-error: true --tolerance 60`，当前只做趋势观察（报告已披露）。 |
| 6 | verify 不退化 | ✅ | `verify.sh` 21/21。 |

#### 代码挑刺（阻断性文档问题）

- **语义冲突，合并前必须回改**：P5 的 README.md 边界行、`index.html` 边界行、`ROADMAP` v0.40 记录三处仍写"lsp 没有重命名 / range 格式化"，与 P3 新增能力直接矛盾。合并 P3 后这三处必须改写，否则官网/手册对外说假话。
- 护栏 step 目前 `continue-on-error`，慢 60% 以内不阻断流水线；待基线稳定一轮后应升级为硬失败。
- `src/` 内 VERSION 仍 0.3.1，与 Cargo.toml 0.4.0 不一致；报告 §6 明确披露按红线未动 src，属实。

#### 必须修的点（合并动作）

1. 回改 README / index.html / ROADMAP 三处过时 LSP 表述，与 P3 能力对齐。
2. 下一轮把护栏从观察模式切到阻断模式。
3. 单独提交 src VERSION 0.3.1→0.4.0 同步。

---

## 三、跨补丁风险与合并顺序

### 3.1 文本冲突（直接 `git apply` 会失败的位置）

| 文件 | 冲突补丁 | 区域 | 性质与处理 |
|---|---|---|---|
| `docs/std.md` | P1 / P2 | P1 改写 §4 遮蔽 bullet（`@@ -90,7`）；P2 在 §4 相邻追加 bool[] 缺口 bullet（`@@ -92,6`）并新增 §2.4–2.6 | 相邻插入上下文漂移，叠加在 std.md:92 / :90 报 `patch does not apply`；需 3-way 归并：保留 P1 的 §4 改写文本，再挂 P2 的 §2.4–2.6 与 bool[] bullet。 |
| `README.md` | P2 / P5 | P2 目录树 std 行（`@@ -95,7`）；P5 目录树 bench 行（`@@ -98,7`）；P5 另改 §128 边界行 | 目录树相邻行，手工合并两行并存；§128 边界行必须按 P3 新能力重写。 |
| `docs/ROADMAP.md` | P4 / P5 | P4 尾部追加 w2p4 记录（`@@ -341,3 +26`）；P5 尾部追加 v0.40 记录（`@@ -341,3 +15`） | 同锚点尾部追加，第二条叠加失败；两段记录并存，顺序 P4 在前 P5 在后。 |
| `docs/Lumen-使用手册.md` | P3 / P4 | P3 §14.4；P4 §14.2 | 不相交，3way 归并 clean，无需手工处理。 |

### 3.2 语义冲突

1. **P5 ↔ P3（必须处理）**：三处文档否认 P3 已交付的 rename / rangeFormatting，合并后回改。
2. **P1 ↔ P2（文档基线）**：P2 工作树 std.md 带 wave-1 旧表述，合并时以 P1 改写后的 §4 为准。
3. 源码层面无冲突：P1 改 checker/codegen/interp，P3 改 lsp/lsp_index，P4 改 ast/lib/loader/main/parser/toml/manifest，P2/P5 无 src 改动；合体树已实测构建测试全绿。

### 3.3 建议合并顺序

1. **P1** 先落（遮蔽规则是后续 std/LSP/loader 解析的基线）；
2. **P4**（loader/manifest，手册 §14.2，ROADMAP 中段）；
3. **P2**（std 第二批，挂在 P1 §4 之后；README 目录树）；
4. **P3**（LSP，手册 §14.4）；
5. **P5** 最后落（CI/bench/index/ROADMAP 尾部），落盘后立即回改其三处过时 LSP 表述。

每步合并后跑：`cargo build --release --offline && cargo test --offline && FAST=1 ./verify.sh && ./selfhost/bootstrap.sh`。合体基线已测：85 测试绿、21/21、固定点成立。

### 3.4 主仓库工作树污染（点名）

`git status --short`：
```
 M lumen/src/lib.rs
 M lumen/src/main.rs
?? dev/KICKOFF.md
```
- 两个 `M` 是 VERSION 常量 0.3.1→0.4.0 的未提交改动；**已核对五份 w2 补丁均不含该 hunk**（P4 patch 保留 VERSION 行；P5 报告 §6 明确披露按红线未改 src VERSION）。这不是任一工作包的越界写入，属基线侧状态。
- `dev/KICKOFF.md` 未跟踪流程文档。
- 合并前必须把版本号 bump 还原或单独立一个提交，**不能把脏工作树当干净基线叠加补丁**；P4 patch 的上下文以 0.3.1 为准，直接叠在 0.4.0 脏树上可能在 VERSION 行上下文失败。

---

## 四、给总管的下一轮建议

### 必须立刻修（阻断合并）

1. 手工归并 `docs/std.md`、`README.md`、`ROADMAP.md` 三处文本冲突（3.1 表）；按 P3 能力回改 P5 三处过时 LSP 表述。
2. 隔离主工作树 VERSION 改动：还原或单独提交，再开始叠补丁。
3. 合并 P5 前确认官网 index.html 不再宣称"无 LSP 重命名/范围格式化"。

### 下一轮排期（技术债）

1. **编译器侧补 `T_BARR/T_SARR` 槽位写回**：解除 P2 map/set 的 bool[] 偏离（int[] 工作换路）。
2. P1 补闭包局部遮蔽单测与 `sarr_scan_exp` 守卫；P3 同步提升闭包改名精度。
3. P4 传递依赖递归；manifest 覆盖 legacy / emit-c。
4. P5 护栏观察模式转阻断模式；同步 src VERSION 到 0.4.0。
5. P2 json 模块补 NaN/Inf/科学计数法与键校验。

### 复核未复现项（留痕）

- P3 冲突检测/解析失败/私有函数不跨文件改名三条走单测证据；live 驱动在握手后帧解析处卡住，未定位原因，不影响单测结论但建议下一轮复核时换驱动重跑一次会话级验证。
