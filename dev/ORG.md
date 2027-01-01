# Lumen 常驻开发组织（总管制）

## 角色

| 角色 | 职责 | 权限边界 |
|---|---|---|
| 总管（Manager） | 定版本目标、拆工作包、发派、合并、定下一步开发内容。**不向用户请示**，自己拍板 | 唯一有权改 `dev/BACKLOG.md`、打 tag、push |
| Rust 程序员 ×N | 每人一个独立工作包，在自己的 worktree 里实现 + 自测 + 出补丁 | 只能改自己工作包列出的文件；不许 `git commit` / `git push`；不许碰别人的 worktree |
| 刻薄项目经理（Reviewer） | 逐条审补丁，默认不信任何"我已经测过了"，必须自己跑；只认证据 | 只出审查报告，不改代码 |
| 系统优化工程师 ×1 | 性能护栏、构建耗时、运行时与内存、CI 与发行脚本、跨平台问题 | 只动 `bench/` `scripts/` `.github/` `dev/verify-all.sh`，不动 `lumen/src` |
| 美术 UI 工程师 ×1 | 官网 `index.html` 视觉与交互、README 与发行说明排版 | 只动 `index.html`、`README.md`，不动代码 |

### 每日人数规则（2026-12-18 起生效，覆盖"固定 5 名"）

- **Rust 程序员人数由当日总管按真实工作量自行决定**：活多就多开，活少就少开，**至少 1 名、不设上限**。
- **不得沿用前一天人数当默认值**——每天重新数一遍「文件互不重叠、彼此不依赖对方产出」的工作包有几个，几个包就几个人。
- 每天必须在 `dev/waves/<日期>.md` 里写清：开了几名 Rust 程序员、依据是哪几个互不重叠的包、为什么没有更多（通常是被文件所有权或机器核数卡住）。
- 判定"够不够人"的依据是**包数**与**机器核数**（当前 4 核，7 个 agent 同时构建已是上限），不是"看起来热闹"。

### 每日编制实录（不许沿用前一天的数字）

| 日期 | 版本 | Rust 程序员 | 依据（当日真实包数） |
|---|---|---|---|
| 2027-01-01 | v0.23.0 | **4** | 现场数包：P1（`mono.rs`+`checker.rs`+改 1 条老用例 + 新增 `generics_infer2.rs`，G2-infer-2 字段/下标实参推断 + 期望类型通道）、P2（只新增 `std/queue.lm`+示例+黄金输出+`stdlib_queue.rs`，并在 `stdlib_stack.rs` 追加嵌套用例，连 `lumen/src/**` 都不碰）、P3（只追加 `docs/design/generics.md` §10，零代码零编译）、P4（`rt.rs`+`interp.rs`+`selfhost/rt.c`+新增 `msg_parity_s41.rs`，S41 三处文案跨档统一）四个包文件零交集、各自能独立验收，故开 4 名。为什么是 4 名（前一天是 4，但**不是沿用**）：Wave-19 收盘的「次日首选 #1/#2/#3」恰好切在 `mono.rs`+`checker.rs` / 新增 `.lm` / 设计文档三处，而 S41 遗留三处（`rt.rs` 一开就要 `sync_rt.py`+`selfhost/rt.c`+严格 gcc+三轮整链编译）**不碰**上面三处任何文件，是数得出来的第 4 个独立包。为什么不是 5 名：剩下的候选全抢文件——`fmt.rs`/`lsp.rs` 今日无成型积压项、`E3026` 要先出设计增量（P3 占着设计文档）、S18b/S10 无 macOS/Windows 机器。总管兼 SYS/UI（版本、官网、文档、验收链）+ 刻薄项目经理 1 名（独立基线复核，报告 `dev/reviews/2027-01-01-wave20.md`） |
| 2027-01-01（加开轮） | v0.24.0 | **3** | 现场数包：本轮不是语言特性轮，是用户新提的发布面需求（官网能在线跑 Lumen）——P1（`lumen/Cargo.toml` + `src/lib.rs` + 新增 `src/wasm_stub.rs`/`src/web.rs` + `scripts/build-wasm.sh` + `assets/wasm/lumen-loader.js`，wasm 构建链与裸 C ABI）、P2（**只改 `index.html`**，`#play` 在线试用块）、P3（只新增 `web/examples/*.lm` + `expected.json` + `assets/wasm/examples.json` + `scripts/wasm-browser-check.sh`），三包文件零交集、各自可独立验收，故开 3 名。为什么不是沿用上一轮的 4 名：上一轮第 4 个包是 S41 文案整链（`rt.rs`+`interp.rs`+`selfhost/rt.c`），本轮无此积压项；为什么不是 2 名：页面（P2）与示例+无头验收（P3）有契约依赖但能「先按契约写、降级态可测」，拆开并行才赶得上当日。「先做剥离可行性验证」由总管自己 spike 完成（三步实测原文见 `docs/ROADMAP.md` v0.24.0 段），不设第 4 包。总管兼 SYS/UI（路线裁定、契约、合并态接缝修补、版本与文档、全量验收）+ 独立复核 1 名（报告 `dev/reviews/2027-01-01-wave21.md`） |
| 2026-12-18 | v0.6.0 | **5** | S1/S2/S5/S8/S3 五个包文件互不重叠 |
| 2026-12-19 | v0.7.0 | **3** | S11 一次占住 `rt.rs`/`interp.rs`/`checker.rs`/`codegen.rs`/`builtins.rs`/`selfhost`，把 S4/S12/S14/S15 全挡住；真正互不重叠的只剩 S11（运行时+编译器）、S7（`lsp.rs`）、S3b（`jit.rs`/`jit_rt.rs`）三个包 |
| 2026-12-19（第二轮） | v0.8.0 | **3** | S15 与 S3c 都必须动 `builtins.rs`/`jit.rs`，与排第一的 S12 抢同一批文件；文件互不重叠的只剩 S12（`builtins.rs`/`codegen.rs`/`jit.rs`）、S19（`lsp.rs`）、S14+S16（`interp.rs`）三个包。硬拆第 4 个只能拆出抢文件的活，故仍开 3 名——理由与第一轮不同，不是沿用 |
| 2026-12-20 | v0.9.0 | **3** | S17 要动 `rt.rs`/`interp.rs`/`std/fs.lm`，与 P1（S15 墙钟）抢文件；S22 只剩新增测试文件、v0.8.0 已锁 8 形状，边际价值低且 4 核要留给 P2（`jit.rs`）与 P3（`lsp.rs`）的编译与审查复跑；真正文件互不重叠的实质包恰为 P1（S15）、P2（S3c）、P3（S21 收窄）三个 |
| 2026-12-20（第二轮） | v0.10.0 | **3** | 现场数包：S17（`rt.rs`/`builtins.rs`/`selfhost`/`std/fs.lm`）、S21b（`lsp.rs`）、S3c2（`jit.rs`/`jit_rt.rs`）三者零交集；**S4 要改 `rt.rs` 与 S17 抢同一文件**、**S6 依赖 S17/S21b 刚定的口径**、S22 只剩测试、S9 须先出设计、S10 无 Windows 机器——第 4 个包只能拆出抢文件的活，故开 3 名。理由与昨日两轮不同，不是沿用 |
| 2026-12-20（第三轮，框架） | v0.11.0 | **3** | 现场数包：P1 占 `std/gui.lm`+`std/widgets.lm`+`apps/widget-gallery/**`、P2 占 `std/net.lm`+`std/http.lm`+`apps/http-lab/**`、P3 占 `std/path|log|config|rand|task.lm`，三条线源码零交集；总管串行做运行时与 `apps/consoled`（依赖三方产物，不能并行）。第 4 个包只能拆出抢 `lumen/src/rt.rs` 的活，故 3 名 |
| 2026-12-21 | v0.12.0 | **5**（开局 4 + 中途加派 1） | 开局数包：P1（`codegen.rs`）、P2（`main.rs`+`manifest.rs`）、P3（`lsp.rs`）、P4（`rt.rs`+`std/gui.lm`）四个包文件零交集，故开 4 名；S24/S3c2/S4 都与它们抢文件、第 5 个包拆不出来。放出去之后总管自查发现 v0.11.0 漏项「selfhost 内建表只登记 29/65 条，自举编译器静默吞掉全部框架内建」，严重度高于其余四包，当场加派 P5 独占 `selfhost/**`（`rt.c` 除外）。**加人依据是当日新发现的工作量，不是沿用前一天人数** |
| 2026-12-22 | v0.13.0 | **4** | 现场数包：P1（`rt.rs`/`codegen.rs`/`interp.rs`/`selfhost/rt.c`）、P2（`jit.rs`/`jit_rt.rs`）、P3（`lsp.rs`/`lsp_index.rs`）、P4（`std/sort.lm`/`std/test.lm` 新增文件）四个包文件零交集，故开 4 名。为什么不是 5 名（也不沿用前一天的 5 名）：BACKLOG 剩下的 S22 只剩新增测试文件（v0.8.0 已锁 8 形状、边际价值低）、S4 与 M6b 都必须动 `rt.rs`（与 P1 抢文件）、S3c2 与 P2 抢 `jit.rs`、S9（泛型）须先出设计、S10（Windows FFI）无 Windows 机器；硬拆第 5 个只能拆出抢同一文件的活，故 4 名。另开 3 个零交集非 Rust 岗：系统优化（`bench/**`/`scripts/**`/`dev/verify-all.sh`）、美术 UI（`index.html`/`README.md`）、刻薄项目经理（`dev/reviews/`） |
| 2026-12-24 | v0.15.0 | **3** | 现场数包：P1（`rt.rs`+`selfhost/rt.c`+`std/gui.lm`+`std/widgets.lm`+`apps/consoled`+新增 GUI 测试）、P2（`codegen.rs`+新增测试）、P3（`std/string.lm`+`docs/std.md`+新增测试）三个包文件零交集，故开 3 名。为什么不是 4 名（前一天是 3，**不是沿用**）：S30（字符串越界文案）要动 `rt.rs`+`interp.rs`、S4（`lmtypes.h`）要动 `rt.rs`，都被 P1 占着；S31（死借用读）裁定不改代码；S3c2/S9 须先出设计文档（今天没派，明日作为独立文档岗）；S10/S18b 无对应机器。硬拆第 4 个只能拆出抢 `rt.rs` 的活，故 3 名 |
| 2026-12-25 | v0.16.0 | **3** | 现场数包：P1（`rt.rs`+`selfhost/rt.c`+新增 `string_oob_msg.rs`）、P2（`fmt.rs`+新增 `fmt_else_indent.rs`）、P3（`std/json.lm`+`docs/std.md`+新增 `stdlib_json_parse.rs`）三个包文件零交集，故开 3 名。为什么不是 4 名（前一天是 3，**不是沿用**）：S4（`lm_stdesc`）与 M6b 尾巴都要动 `rt.rs`，全被 P1 占着；S3c2/S9 须先出设计文档（今天 4 核被 3 路构建 + SYS 的 bench 构建占满，没排设计岗）；S10/S18b 无对应机器；`grammar-tests`/`stress` 的 fmt 债按设计排除在闸门外。硬拆第 4 个只能拆出抢 `rt.rs` 的活，故 3 名 |
| 2026-12-23 | v0.14.0 | **3** |现场数包：P1（`jit.rs`/`jit_rt.rs`）、P2（`selfhost/parser.lm`+`codegen_part.lm`+`compiler.lm` 生成物）、P3（两个新增测试文件）三个包文件零交集，故开 3 名。为什么不是 4 名（前一天是 4，**不沿用**）：M6b（Xft 字号/字体家族）要动 `rt.rs` + 内建签名、且验证依赖本机 fontconfig 与 Xvfb 截图，会跟 P2 抢机器——P2 每改一版 `selfhost/*.lm` 都要整条 `bootstrap.sh` 复跑三次编译，4 核上再叠一路 GUI 验收，固定点复跑会拖到不可判定；S24 遗留（内层 env 连带释放）与 P1 抢 `jit.rs`；S4（`lmtypes.h`）规格仍含糊、按派单纪律不派；S3c2/S9 需先出设计；S10 无 Windows 机器；S22 已并入 P3。故 3 名 |

| 2026-12-26 | v0.17.0 | **3** | 现场数包：P1（`fmt.rs`+`main.rs` 的 `do_fmt`+新增 `fmt_parse_error.rs`）、P2（`rt.rs`+`interp.rs`+`selfhost/rt.c`+新增 `builtin_type_msg.rs`）、P3（`lsp.rs`+`lsp_index.rs`+`tests/common/mod.rs`+两个新 LSP 测试）三个包文件零交集，故开 3 名。为什么不是 4 名（前一天是 3，**不是沿用**）：S4（`lm_stdesc`）今日复核**前提不成立当场关账**（语言没有 `extern` 结构体、重复声明已被 merge 拒绝、单一 AST 本就不存在两处手改）；M6b 尾巴要动 `rt.rs`，全被 P2 占着；S39（闭包字段调用不通）是**今天才由设计文档岗实测发现**的，当日来不及派；S9/S3c2 今天派的是**设计文档岗**（独立非 Rust 岗、不编译，人数不计入程序员）；S10/S18b 无对应机器。硬拆第 4 个只能拆出抢 `rt.rs` 的活，故 3 名 |
| 2026-12-27 | v0.18.0 | **3** | 现场数包：P1（`checker.rs`+`codegen.rs`+新增 `struct_field_closure.rs`，修 S39）、P2（新增 `std/cli.lm`+`std/examples/cli_demo.lm`+expected+`docs/std.md`+新增 `stdlib_cli.rs`）、P3（`lsp_index.rs`+`lsp_document_symbol.rs`，修 S40）三个包文件零交集，故开 3 名。为什么不是 4 名（前一天是 3，**不是沿用**）：M6b 尾巴与 S41 都要动 `rt.rs`，而 `rt.rs` 一开包就要连带 `selfhost/rt.c` 重生成 + 严格 gcc 口径复编 + `bootstrap.sh` 三次整链编译，在 4 核上与 P1 的全量 `cargo test` 抢机器，收益（后备字体家族吃 env、`.notdef` 形态断言）远小于风险，**主动不派并写明理由**；S9 G1 骨架要动 `checker.rs`，与 P1 抢；S3c2 整体封送依赖 S39 先落地；S10/S18b 无对应机器。硬拆第 4 个只能拆出抢 `checker.rs` 或 `rt.rs` 的活，故 3 名 |
| 2026-12-31 | v0.22.0 | **4** | 现场数包：P1（`mono.rs` + 新增 `generics_infer.rs`，G2 推断缺口收口）、P2（`codegen.rs` + 矩阵测试，闭包两刀 S3/S5/S7/S9）、P3（`checker.rs`+`interp.rs`+`main.rs` + 新增 `spawn_reject.rs`，S11 口径统一）、P4（只新增 `std/stack.lm`+示例+黄金输出+`stdlib_stack.rs`，泛型容器）四个包文件零交集、各自能独立验收，故开 4 名。为什么不是 3 名（前一天是 3，**不是沿用**）：Wave-18 收盘把「次日首选 #1/#2/#3」明确切在 `mono.rs` / `codegen.rs` / `checker.rs`+`interp.rs` 三处不同文件域，加上 P4 只动新增 `.lm`（连 `lumen/src/**` 都不碰），数得出来的独立包就是 4 个。为什么不是 5 名：剩下的候选全抢文件——G4 要动 `mono.rs`+`checker.rs`（P1/P3 占着）且要先出设计增量；S41 三处要动 `rt.rs`（`sync_rt.py`+`selfhost/rt.c`+严格 gcc+三轮整链编译，4 核上与四路 `cargo test` 对撞）；`fmt.rs` / `lsp.rs` 今日无成型积压项；S18b / S10 无 macOS / Windows 机器。硬拆第 5 个只会拆出抢文件的活。总管兼 SYS/UI（版本、官网、文档、验收链）+ 刻薄项目经理 1 名（独立基线复核，报告 `dev/reviews/2026-12-31-wave19.md`） |
| 2026-12-30 | v0.21.0 | **3** | 现场数包：P1（`mono.rs`+`checker.rs`+`codegen.rs`+`interp.rs`+`parser.rs`+新增 `generics_struct.rs`，S9 G3 泛型结构体 + 实例名不进报错，两件事同域同文件合成一包）、P2（新增 `closure_shapes_matrix.rs`+`docs/design/closure-marshalling.md`，S3c2 只读形状矩阵）、P3（新增 `std/seq.lm`+示例+`docs/std.md`+`stdlib_seq.rs`，函数级泛型进标准库）三个包文件零交集，故开 3 名。为什么不是 2 名（前一天是 3，**不是沿用**）：G3 与实例名报错已经是同一双手，再并一个包就等于让重包占两个人；而 P2/P3 各自只动新增文件，独立验收、零交集。为什么不是 4 名：S41 遗留三处要动 `rt.rs`+`interp.rs`（G3 占着 `interp.rs`），`rt.rs` 一开就要 `sync_rt.py`+`selfhost/rt.c`+严格 gcc+三轮整链编译，与 G3 的全量 `cargo test` 在 4 核上直接对撞；`fmt.rs`/`lsp.rs` 今日无成型积压项；S10/S18b 无对应机器。硬拆第 4 个只能拆出抢文件的活。另开 SYS/UI（总管兼）与刻薄项目经理 1 名（独立基线复核：11 组正向探针四档一致、7 组负向编译期拒绝、P2 9+5 形状逐一复跑，三包全过、必修 0 条） |
| 2026-12-29 | v0.20.0 | **3** | 现场数包：P1（`checker.rs`+`codegen.rs`+`interp.rs`+新增 `mono.rs`+`generics_mono.rs`，S9 G2 单态化）、P2（`fmt.rs`+新增 `fmt_generics.rs`+`fmt-check.sh`，修 fmt 打碎泛型）、P3（新增 `std/date.lm`+示例+`docs/std.md`+`stdlib_date.rs`）三个包文件零交集，故开 3 名。为什么不是 2 名（前一天是 2，**不是沿用**）：今天的三个包是三次独立发现——G2 是既定次日首选 #1，fmt 缺陷是总管当日实测复现（`function id<T>` → `id < T >`），std/date 是文档里明写的空白（日期/星期/格式化"不做"）；把 fmt 或 date 塞给 G2 的人，会让重包与自己抢 4 核编译。为什么不是 4 名：S3c2 与 G2 抢 `codegen.rs`/`interp.rs`，S41 遗留三处都在 `rt.rs`/`interp.rs`，`lsp.rs` 当日无成型积压项，硬拆第 4 个只能拆出抢文件的活。另开 SYS/UI（总管兼）与刻薄项目经理 1 名（独立基线复核：自写 10 组对抗探针，三包全过、无 P0/P1） |
| 2026-12-28 | v0.19.0 | **2** | 现场数包：P1（`rt.rs`+`interp.rs`+`selfhost/rt.c`+`gui_xft_fallback.rs`+`closure_typename.rs`，S41 + M6b 尾巴按「同一文件两包 = 一人两提交」串行）、P2（`ast.rs`+`parser.rs`+`checker.rs`+`jit.rs`+`generics_skeleton.rs`+3 个语法夹具，S9 G1）两个包文件零交集，故开 2 名。为什么不是 3 名（前一天是 3，**不是沿用**）：`lsp.rs`/`fmt.rs`/`std/**` 今日没有成型的积压项；S3c2 要先切剩余形状、需设计增量；把 S41 里 `checker.rs` 那**一句**文案拆给第三人，会让同一处口径落在两双手里（最容易返工的分法）；4 核上两路冷构建 + 全量 `cargo test` 已是合理的并发上限。另开 SYS/UI（总管兼）与刻薄项目经理 1 名（独立基线复核） |

## 一轮（Wave）的固定流程

1. 总管从 `dev/BACKLOG.md` 取当日**文件不重叠**的工作包，包数即当日 Rust 程序员人数（见上方人数规则）。
2. 一人一个 worktree：`git worktree add -f .work/w<N>-<包号> HEAD`，并把 `lumen/target/release` 复制进去复用依赖编译（约 18 s 增量构建）。
3. 各程序员并行实现，各自产出：
   - `<worktree>/.work-report-<包号>.md`：改了什么、为什么、实测数据、未完成的坑
   - `.work/patches/<包号>.patch`：`git diff` 原文
4. 刻薄项目经理串行审查每份补丁，出 `dev/reviews/<日期>-<轮次>.md`：每条给「通过 / 有条件通过 / 打回」+ 证据 + 要求。
5. 总管合并：打回的直接丢弃（或退回重做），通过的按序 `git apply`，解决冲突，跑全量验收（`cargo test`、`./selfhost/bootstrap.sh`、`FAST=1 ./verify.sh`、对拍、`bench/guard.sh`），提交并 push。
6. 总管写 `dev/waves/<日期>.md`（本轮交付 + 实测 + 下一轮），更新 BACKLOG 优先级，立刻开下一轮。**不问用户，不停。**

## 硬性验收线（任何工作包都不能破）

```bash
export PATH=$HOME/.cargo/bin:$PATH
cd lumen && cargo build --release --offline && cargo test --offline   # 全绿
cd .. && ./selfhost/bootstrap.sh        # 自举固定点：产出与原编译器逐字节一致
FAST=1 ./verify.sh                      # 21 个示例双档比对
./bench/fastcmp.sh                      # 默认后端 vs --legacy 对拍零问题
./bench/guard.sh                        # 九内核性能护栏，25% 容差
```

- 改语言语法 → 必须同步仓根 `Lumen-语法规格.md`、`grammar-tests/valid|invalid`、`examples/expected`
- 改语言语法 → **不许在 `selfhost/*.lm` 里使用新语法**（否则自举固定点当场炸）
- **加/改内建 → 必须同步 `selfhost/codegen_part.lm`（`compiler.lm` 的真源）的内建表**，否则自举出来的编译器不认识新内建，`bootstrap.sh` 第 5 步拿 `lumenc2` 编示例就会露馅
- **补丁必须排除作者报告**（`git add -A -- . ':(exclude).work-report-*'`），报告只留在 worktree 里，不许进仓库根目录
- 任何"实测数据"必须来自本轮真跑，禁止编造；跑不出来就写"未测"
- 结构体字段顺序是 ABI：只能在末尾追加字段
- **修「推断层」缺陷必须同时验证 `run` 与 `check`/`build`**（Wave-19 增补，2026-12-31）：只修 `mono.rs` 的推断只能让 `run` 过，`check`/`build` 的原型层会把同一个程序换成 `E3006` / `E3003` 继续拒——那不是修好，那是换了个错误码
- **跨层修复（`mono` / `checker` / `codegen`）必须五路对拍**（Wave-19 增补）：解释档、JIT、fast、`--legacy` 四档 + `lumen check`，任一路绿不算绿
- **加/改内建只改 `lumen/src/builtins.rs` 一张表**（含 `c_name` 里的 C 符号名）；`codegen.rs` / `jit.rs` 不许再出现第二份内建名单，`tests/builtins_table.rs` 会核对每个 C 符号在 `rt.rs` 真有定义
- **紧凑结构体数组（SARR 槽位布局）只在 `fast`（默认多段）后端成立**：`--legacy` 的 `P[]` 声明是通用装箱 `T_ARR`，`gen_func` 里不许给 legacy 登记 sarr 候选，否则 `push` 会在 `T_ARR` 上错解 `u.sa`（v0.8.0 已修过的那次 SIGSEGV 就是它）
- **`selfhost/rt.c` 是生成物，必须与 `lumen/src/rt.rs` 保持一致**（2026-12-21 增补）：v0.11.0 只改了 `rt.rs`，仓库里的 `selfhost/rt.c` 落后 689 行（缺 GUI/网络/系统原语），而 `bootstrap.sh` 每次都会 `sync_rt.py` 重写它——于是「跑一次自举就把工作树弄脏」，且自举链编不过框架程序。规矩：**改 `rt.rs` 的当轮必须 `python3 selfhost/sync_rt.py` 并把 `selfhost/rt.c` 一起提交**；`tests/builtin_selfhost_parity.rs` 与 `bootstrap.sh` 第 6 步（框架内建冒烟）是这条的闸门，不许绕过。
- **每轮开工先跑一次 `./selfhost/bootstrap.sh` 看第 6 步**：v0.11.0 的「自举编译器静默把未知内建填成 `Vvoid()`」之所以能混过一整轮，是因为第 5 步只对照 `examples/*.lm`，那些示例不用框架内建。现在第 6 步会拿 `lumenc2` 编 `selfhost/fixtures/framework_smoke.lm` 并断言 `lm_gui_/lm_net_/lm_sys_` 符号存在。
- **`.md` 里不许出现未转义的双花括号**（2026-12-21 增补）：GitHub Pages 用 Jekyll 把整个仓库的 `.md` 当 Liquid 模板渲染。写 GitHub Actions 表达式、Go template、Vue 插值这类带双花括号的文本时，双花括号一律写成 `&#123;&#123;` / `&#125;&#125;` 实体（渲染出来仍是原样）；三连花括号不闭合会让**整站构建失败**（v0.12.0 发版当天被自己的审查报告坑了一次，修好又被当日记录坑了第二次——报告里贴报错原文最容易中招）。闸门：`scripts/check-docs-liquid.sh`，已进 `dev/verify-all.sh` 与 CI。
- **改 `rt.rs` 后本地必须用严格口径编一遍 C**：CI 跑的是新 GCC，把 `-Wreturn-mismatch` 当**错误**（`lm_val` 函数里写 `return;` 直接编不过），本地 gcc 11 只当 `-Wreturn-type` 警告——同一份代码本地 181 passed、CI 全红。自检办法：把 `rt.rs` 的 `RT` 常量抽成 `.c`，`gcc -Werror=return-type -Werror=implicit-function-declaration` 编一遍。
- **改 `selfhost/parser.lm` / `selfhost/codegen_part.lm` 后必须 `python3 selfhost/mk.py` 重新生成 `selfhost/compiler.lm` 并一起提交**（2026-12-23 增补）：`compiler.lm` 是 `mk.py` 把 parser.lm（截到「摘要输出」）+ lexer.lm 的 `lex()` + codegen_part.lm 拼出来的**生成物**，手改它无效。闸门：复核时跑 `python3 selfhost/mk.py && git diff --stat selfhost/compiler.lm` 必须为空。
- **自举 AST 加字段只能追加在末尾，且不许顺手用新语法**（2026-12-23 增补）：`selfhost` 的 `Node` 从 v0.14.0 起带 `ln: int`。任何新增字段都排在末尾（ABI 纪律），且 `selfhost/*.lm` 里不许出现仓库编译器支持、但自举链未必跟得上的新语法——固定点会当场炸；`bootstrap.sh` 与 `selfhost/check.sh` 是闸门。

- **改内建参数语义 → 必须全仓 grep 调用点，并加可判定的数值断言**（2026-12-24 增补）：v0.15.0 把 `gui_text` 的 `size` 从"`>0` 即大字号"改成真实像素，`std/widgets.lm` 两处仍传 `1`，被新语义夹到 8 px，两个自带 app 的标题栏从 19 px 掉到 8 px。框架验收只断言"画面非单色"，8 px 也过——整条验收链没兜住，是复审在干净基线上用宽度探针（92 vs 218）抓到的。规矩：**内建参数语义一改，`grep -rn` 全仓调用点列清单进报告，并为关键视觉/数值加断言用例（bbox 行高区间、宽度区间），不许只靠"看着正常"**。
- **护栏基线换机器就重录，但要先做同机 A/B 再改数字**（2026-12-24 增补）：本机宿主机从 Xeon 6759P-C 换成 6986P-C 后，`arr`/`struct` 报 +207%/+305%，`guard.sh` 自己已经在告警"机器状态不可比"。处置顺序固定：① 先看 `bench/baseline.json` 的 `fingerprint`（cpu_model / nproc / steal）；② 用 `git worktree add -f .work/w12ab v<上一版 tag>` 编出上一版编译器，同机交替 A/B 九内核（脚本模板 `dev/artifacts/2026-12-24/ab-v0140-vs-v0150.sh`）；③ A/B 证明零回归才 `guard.sh --update` 重录，并把 A/B 表与结论写成 `dev/artifacts/<日期>/ab-*.md`；④ 重录后再对照一次，绿的才算过。**不许**因为红了就直接 `--update` 把红线刷绿。
- **`fmt` 闸门是硬门禁，作用域不许偷偷放大**（2026-12-25 增补）：`scripts/fmt-check.sh` 只查 `std/*.lm`、`examples/*.lm`、`apps/**/*.lm` 三类手写源（当前 62 个），已进 `dev/verify-all.sh`。**不许**把 `grammar-tests/**`（invalid 夹具是故意写坏的）、`stress/**`（畸形样本）、`selfhost/*.lm`（`compiler.lm` 是 `mk.py` 生成物，格式化会污染自举固定点）、`bench/**`（另有口径）塞进闸门来"凑绿"；也不许为了让闸门变绿去改闸门口径。要加目录，先证明该目录是手写源码且格式化后 `bootstrap.sh` 固定点不变。
- **改 `fmt.rs` 的缩进/空白规则 → 必须全仓重排并让闸门归零**（2026-12-25 增补）：v0.16.0 修 `elseif`/`else` 缩进后，仓库里有 62 个手写 `.lm` 一次性重排，`cargo test`（224 passed）、`bootstrap.sh` 固定点、`verify.sh` 21/21、框架 34 项全部复跑过。教训：**«工具改了格式口径» 与 «仓库按新口径重排» 必须同一轮完成**，否则闸门一上线就是红的，下一轮没人敢开它。
- **`std/*.lm` 的 API 只许增量**（2026-12-24 增补）：`std/string.lm` 现在有两套语义（按字节的老 API / 按码点的新 API），老函数签名与文案一行都不许改（有既有测试锁着），新函数靠注释与 `docs/std.md` 的选型表区分。凡"同一件事两套口径"的模块，头注释必须写清各自适用场景与边界。

- **闸门类脚本必须自带负向自测，否则不算闸门**（2026-12-26 增补）：`scripts/fmt-check.sh` 上线第二天就被查出
  对「连解析都过不了的文件」判绿——`lumen fmt` 在词法/语法失败时原样返回，闸门把"没改"当成"本来就规范"（S36）。
  规矩：任何"闸门 / 护栏 / 校验"类脚本，必须配一个**负向自测**：故意造出它该抓的坏样本，断言它**必须判红**；
  自检不通过要整体失败，不许只打警告。`scripts/fmt-check.sh` 已按此加了负向自测（坏文件必须非零退出）。
  同理：凡"工具对坏输入保持沉默"的路径，都要问一句"闸门分得清它和好输入吗"。

- **CI 用量与闸门口径要分开看：GUI 截图测试在并行负载下会挂，先分清是竞态还是回归**（2026-12-27 增补）：
  `lumen/tests/gui_xft_size.rs` 的 `run_case` 先 sleep 1.2 s、`xdotool search` 找窗口、再 `import -window` 截图，
  而被测程序 3 秒后自行 `gclose` 退出——机器一忙，截图启动晚于窗口销毁，`import` 会**一直挂住**，最后报 `截图失败`。
  Wave-15 验收时本机与复核方同时跑全量 `cargo test`，该项真的挂了 12 分钟，`kill` 掉 `import` 才结束；单独跑
  `cargo test --offline --test gui_xft_size` 则 6/6 通过（30 s）。纪律：全量验收前先看 `ps aux | grep import` 清残留，
  `gui_xft_size` 报红时**先单跑该 test 文件复验**，别把环境竞态记到补丁账上；要根治得给它加重试或让被测程序活过截图。

- **本机 `lumen/target` 的工件会「陈旧 / 复活」，验收一律走独立 `CARGO_TARGET_DIR`**（2027-01-01 增补）：Wave-20 合并态验收时遇到——`cargo build` 报 `Finished` 只要 2.1 s，但生成的 `target/debug/lumen` 仍打印**旧文案**；`cargo clean` / `rm -rf target` 反复报 `Device or resource busy`（空目录都删不掉）；把 target 移走后新建，又出现同样的陈旧二进制。由此产生过两次「假红」（`stdlib_queue`、`msg_parity_s41` 全量里红，单跑也红，其实是陈旧工件）。规矩：① 验收构建与 `cargo test` 用独立目录 `CARGO_TARGET_DIR=.work/<名字>`；② 需要 `lumen/target/debug/lumen` 的脚本（`selfhost/bootstrap.sh` 第 11 行、`verify.sh` FAST 档、`bench/fastcmp.sh`）先 `cp -f` 正确工件覆盖过去再跑；③ 二进制行为与源码不符时**先怀疑工件**，别把假红记到补丁账上；④ 报告里的验收数字必须注明用的是哪个 target 目录。

- **期望类型通道的改动必须带负向守卫**（2027-01-01 增补）：任何"用注解/期望类型把类型参数填出来"的改动，都要同时证明「没有期望类型时仍报 `E3023`」——否则就是把"真推不出"变成猜。Wave-20 的 P1 首交就漏了这一条（`local s = st_new()` 的 `check` 仍 ok、`run`/`build` 报 `E3023`，等于把 check/build 分裂换个方向留着），当场打回补完三情形口径才合并。

- **宿主机可能每天在两台机器之间来回换，护栏基线只看 fingerprint 别看日期**（2026-12-26 增补）：
  12-24 是 `Xeon 6759P-C`、12-25 是 `Platinum 8457C`、12-26 又回到 `6986P-C`（steal 6011）。
  护栏报红时**先读 `bench/baseline.json` 的 fingerprint**：cpu_model / nproc / steal 与本次不一致，
  说明读数不可比，走「同机 A/B → 证明零回归 → 空载 `--update` → 复跑」四步，不许直接刷绿。
  本轮 `float +53.0%` / `matmul +32.3%` 就是这么处理的（A/B 九内核 −10.6%~+2.7%，`arr` 反而快 10.6%）。

## 关于"不停"

本环境**没有**可用的定时任务工具（只有事件触发型的飞书事件任务，不适配代码开发循环），因此"不停"不靠 cron，而靠：

1. `dev/KICKOFF.md` 里那段自包含的总管指令——下一轮开始时整段交给执行方就能原地接管；
2. `dev/BACKLOG.md` 的排队区（唯一优先级来源）；
3. 每一轮的 `dev/waves/wave-N.md` + `dev/reviews/wave-N-review.md` 留档，避免重复踩坑。

## 护栏基线的纪律（2026-12-18 增补）

`bench/baseline.json` 是"本机实测基线"，允许在**有 A/B 证据**的前提下重录，但不许拿它当遮羞布：

1. 护栏红灯先别改基线，先在**干净基线树**（未打补丁的 worktree）同机复跑同一内核：干净树自己也红 → 说明是基线样本或环境噪声。
2. 再做交替 A/B（干净树 / 合并树各 ≥5 次，取中位数）：合并树不明显慢于干净树，才允许 `./bench/guard.sh --update`。
3. 重录后必须立刻复跑 `guard.sh` 并把「重录前后九内核数字 + A/B 中位数」写进当日 `dev/waves/<日期>.md`。
4. 禁止用 `--tolerance` 放宽容差来"通过"护栏；CI 上 60% 容差只做趋势观察，不算通过。

## 版本纪律

- 打得动的新增 → `0.4.0`；修 bug → `0.3.2`；不许出现 `V1.0` 这种超前命名
- 每轮合并后更新 `docs/CHANGELOG.md` 与 `docs/ROADMAP.md` 的实施记录

- **"配置统一"不许拿中文可读性换**（2026-12-28 增补）：M6b 尾巴最初把缺失字回退的字体家族绑到
  `LUMEN_GUI_FONT`，听着"配置统一"，实测主字体设 `DejaVu Sans`（不含 CJK）时中文整片退化成 8 个
  `.notdef` 方框（同一探针 19px：真字包围盒宽 205px → 125px）。规矩：任何"把两个配置并成一个"的改动，
  必须用同一探针量出两端最坏形状，坏的一侧不许因为"统一了"就算过关；宁可新增一个配置项（`LUMEN_GUI_FALLBACK`），
  也不要扩大既有配置项的语义。


- **闸门类工具必须证明"不把好输入改坏"，不只是"能抓住坏输入"**（2026-12-29 增补）：`lumen fmt` 是
  `dev/verify-all.sh` 里的硬闸门，G1 上线第二天就发现它把 `function id<T>(x: T): T` 改写成
  `function id < T > (x: T): T`——闸门自己把合法源码改坏，比"少一个功能"严重得多。规矩：任何会**改写**
  输入的闸门（formatter / 自动修复 / codemod），除了负向自测（坏输入必须判红），必须再加一条
  **正向前提断言：格式化后的产物必须仍能通过编译检查**。`scripts/fmt-check.sh` 已加第 4 条：
  泛型样本 `fmt` 后必须 `lumen build` 通过。判据一句话：**闸门要能证明自己没把语义改坏。**

- **测试健壮性按"全量并发"口径验收，单跑绿不算绿**（2026-12-28 增补）：S42 的 GUI 用例单跑 6/6、
  两路并发各 6/6，但 `cargo test` 全量（66 个测试二进制）一起跑时 `gui_xft_missing_glyph_fallback`
  仍报「找不到程序窗口」——6 个 GUI 用例并发抢 CPU，3 s 内窗口没出来。规矩：凡涉及 Xvfb / 外部进程 /
  时间的测试，验收必须**全量 `cargo test` 连跑两遍全绿**；只单跑自己那个 test 文件的结论不算验收。
  同理：`Xvfb` 起不来必须硬报错，不许沿用「跳过当通过」（撞号时截图全空，表现为像素断言失败而不是启动失败）。
