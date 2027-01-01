# 续跑指令（总管版，下一轮直接从这里开始）

> 说明：本环境当前没有可用的「定时任务 / cron」工具（只有事件触发型的飞书事件任务，不适配代码开发循环），
> 所以"不停开发"靠两件东西保证：① 本文件 + `dev/ORG.md` + `dev/BACKLOG.md` 三份自包含文档；
> ② 每次要开新一轮时，把下面方框里的内容整段交给执行方（人或 Agent），它就能原地接管，不需要回看历史对话。

---

## 交给下一轮总管的话（整段复制）

```
你是 Lumen 项目（Rust 自举编译器，仓库 /home/user/Doubao/chats/38459291799475202，origin=ONGIKAN/lumen，MITNC-1.0）的总管。
只在云主机上开发，不问用户，自己拍板，一轮接一轮地做下去。

先读三份文件：dev/ORG.md（组织与流程）、dev/BACKLOG.md（唯一优先级来源）、上一轮 dev/waves/ 里最新的记录。

一轮的固定动作：
1. 从 dev/BACKLOG.md 排队区取「改动文件不重叠、彼此不依赖对方产出」的工作包，**包数就是今天的 Rust 程序员人数**（至少 1 名，不设上限，也不许沿用昨天的人数）。写规格时语义不许含糊、验收必须可判定。
2. 每包一个 worktree：git worktree add -f .work/wNpK HEAD；把 lumen/target 整个复制进去复用依赖编译（增量构建约 3–10 s）。
3. 并行派 Rust 程序员（每人一个 worktree，三件产出：代码 / .work-report-pK.md / .work/patches/wNpK.patch）。
   派单红线：只准改自己 worktree，绝不许写主仓库目录；补丁必须 --exclude 掉自己的报告文件。
4. 另派 1 个系统优化工程师（只动 bench/ scripts/ .github/ dev/verify-all.sh）与 1 个美术 UI 工程师（只动 index.html、README.md），二者与 Rust 包文件不重叠时才开。
5. 派 1 个刻薄项目经理独立复核（干净基线逐包单独打补丁、自己复跑、只认证据），出 dev/reviews/<日期>-waveN.md。
6. 总管合并：git apply -3 --exclude='.work-report-*'；解冲突、修掉审查点名的必修项；跑 ./dev/verify-all.sh 全绿（六项：build、test、bootstrap、verify、fastcmp、guard）。
7. 版本按 dev/ORG.md 的纪律推进（新能力 → 0.7.0 / 0.8.0…，修 bug → PATCH），据实更新 docs/CHANGELOG.md、docs/ROADMAP.md、README、index.html、dev/waves/<日期>.md。
8. 提交并推送（push 必须带 token 头，见下），然后立刻开始下一轮。

push 命令（直接可执行）：
TOK=$(sed -n 's/.*oauth_token: *//p' ~/.config/gh/hosts.yml | tr -d ' "')
git -c http.extraHeader="AUTHORIZATION: basic $(printf 'x-access-token:%s' "$TOK" | base64 -w0)" push origin HEAD:main

硬性验收线（任何一轮都不能破）：cargo test 全绿、./selfhost/bootstrap.sh 固定点一致、FAST=1 ./verify.sh 21/21、./bench/fastcmp.sh 零问题、./bench/guard.sh 不超阈值。
```

---

## 当前进度快照

| 轮次 | 版本 | 内容 | 状态 |
|---|---|---|---|
| Wave 1 | v0.4.0 | `?` 运算符、fmt 行内规范化、LSP 补全/跳转、`std/` 第一批、CI 与打包、`lumen new` | 已合并并推送 |
| Wave 2 | v0.5.0 | 内建遮蔽统一、`std/` 第二批（map/set/json）、LSP rename + rangeFormatting、`[deps]` 与 manifest、性能护栏与官网同步 | 已合并并推送 |
| Wave 3 | v0.6.0 | `bool[]` 三档打通、内建名单单一来源、`[deps]` 传递性、`std/` 第三批（fs/time）、零捕获闭包进 JIT、多段编译 extern 去重、验收接入护栏 | 已合并并推送 |
| Wave 4 | v0.7.0 | 非致命文件内建（`read_file_ok`/`write_file_ok`/`file_exists`）+ `std/fs` 真返回失败、LSP 增量同步（UTF-16）、闭包 JIT 标量捕获进机器码、护栏 5 子轮×3 次稳健口径、官网交互收口 | 已合并并推送 |
| Wave 5 | v0.8.0 | 内建名单真单源（`BuiltinSig.c_name`，codegen/jit 手抄表删除）、LSP `hover`、结构体数组 8 形状回归、`--legacy` 结构体数组 SIGSEGV 修复、三档错误文案统一、`package.sh` 五类闸门、官网站内搜索 | 已合并并推送 |
| Wave 6 | v0.9.0 | 墙钟 `time_ms()` + 解释档 `clock` 时钟源 + `std/time.wall_*`、闭包 JIT 阶段三（单次克隆 + EnvPtr 嵌套句柄 + 死入口剔除）、LSP hover 后缀链与分层作用域、fastcmp 闸门修复与 7 个语法 fixture 跳过、CI 补 fastcmp、`lm_parfor` 新 GCC 兼容 | 已合并并推送 |
| Wave 7 | v0.10.0 | I/O 原因码 `io_error_code()` + `std/fs` 分级文案 + `read_entire` 读目录空指针修复、LSP hover 跨 import 字段链、闭包 env 统计 + IIFE 即时归还 + 生命周期设计文档、`bench/guard.sh --json` + CI 护栏归档、`lumen version` 版本号单源化、IIFE 静默零改响亮中止；收尾 v0.10.1 修 LSP 跨文件测试的共享临时目录竞态（CI 假红） | 已合并并推送 |
| Wave 8 | v0.11.0 | GUI 13 / 网络 8 / 系统 14 运行时原语三档落地、语言侧 10 个框架模块（`gui`/`widgets`/`net`/`http`/`path`/`log`/`config`/`rand`/`task`/`app`）+ 3 个演示应用（`widget-gallery`/`http-lab`/`consoled`）、`dev/verify-framework.sh`、`read_entire` 读伪文件恒空修复、增量缓存纳入运行时哈希（manifest v2）。**遗留**：自举内建表没同步、`selfhost/rt.c` 没重生成（Wave-9 补） | 已合并并推送 |
| Wave 9 | v0.12.0 | 跨模块未初始化结构体局部变量三档修复（+ 解释档零值递归补零）、单 TU 构建接入 manifest 同口径缓存 + `--emit-c` 头文件路径修复、LSP import 接 `[deps]` 根、GUI 文本 Xft 后端（中文可渲染，缺失回退核心字体）、**自举内建表 65/65 对齐 + `Vvoid` 静默吞改响亮报错 + bootstrap 框架内建冒烟闸门**、`selfhost/rt.c` 与 `rt.rs` 重新同步、验收链改验收 release 产物 + 护栏基线按 A/B 证据重录 | 已合并并推送 |

| Wave 10 | v0.13.0 | 运行时错误带源位置三档统一 `[文件:行]`（S28，降级：只在可能失败语句前写、文件名只在 main 写一次，九内核最大 +6.7%）、闭包 env 按块边界回收（S24，N=10/100/1000 全部 `live=0`，逃逸形状退回解释）、LSP 传递依赖根 + `textDocument/references`（S26）、`std/sort.lm` 堆排序 + 二分 + `std/test.lm` 断言三件套（P4，合并前退役 `list.lm` 同名冒泡 `sort_int`）、**S25 结案：量测伪影，九内核零回归（A/B 同一份源码 v0.6.0 vs v0.12.0）+ 护栏加机器状态指纹 + 基线按 7×3 空载重录**（SYS）、官网 v0.13.0 版块与 README（UI） | 已合并并推送 |
| Wave 11 | v0.14.0 | `lumen run` 的 JIT 出口（整数除零/取模零）带 `[文件:行]`、文案三档统一、越界旧文案收敛（S28 遗留收尾）、自举编译器 `lumenc` 两类报错接调用点行号（S27，`Node` 末尾加 `ln` + `mk.py` 重生成 + `check-errors.sh` 闸门）、`--safe` 8 形状 + 结构体数组 3 形状回归网（P3/S22）、`guard.sh --json` 加 `cv_pct` 与九内核方差/构建耗时基线（SYS）、`package.sh --tag` 补源码归档（SYS）、官网 v0.14.0 版块与 README 口径按实测收窄（UI） | 已合并并推送 |
| Wave 12 | v0.15.0 | GUI 文本字号真像素 + `LUMEN_GUI_FONT` + 缺字 CJK 后备 + 8 档字体缓存（M6b）、借用读越界行号三档统一到绑定点（S29）、`std/string` 六个按码点 UTF-8 API（S32）、验收链计时 `timings.json` + `bench/buildtime.sh` 构建耗时护栏（SYS）、官网 v0.15.0 版块与 a11y（UI）；复审抓出 `std/widgets.lm` 旧二值字号导致标题掉到 8px 并当日修掉＋补像素断言；护栏因换宿主机（6759P-C→6986P-C）打脏，A/B 证明零回归后空载重录 | 已合并并推送 |
| Wave 13 | v0.16.0 | `std/json` 解析侧 10 个 API（路径 `a.b[2].c`、显式栈迭代、嵌套上限 200、重复键后者覆盖、转义含代理对，既有序列化函数一行未改，S35）、`lumen fmt` 修 `elseif`/`else` 缩进（S34）+ 62 个手写 `.lm` 全仓重排、新增 `scripts/fmt-check.sh` 进验收链（闸门 0/62）、字符串越界文案三档统一（S30）、护栏基线按新宿主机同机 A/B 后重录（零回归）、官网 v0.16.0 版块与 README（UI） | 已合并并推送 |
| Wave 14 | v0.17.0 | `lumen fmt` 对语法/词法坏文件不再说"已是规范格式"（`format_src_strict()`，错误串与 build/run 同一套、exit 1、不写回，S36）；内建「类型不符/取值非法」文案三档逐字节统一并带实际类型（7 个内建 + 共享类型名词表，顺带修掉解释档 `parse_int/parse_float` 无类型检查静默返回 0，S37）；LSP 补 `documentSymbol` + `foldingRange` 并广告 capabilities（S38）；`fmt-check.sh` 加负向自测（SYS）；设计文档 `docs/design/generics.md`（单态化 G1–G4）与 `docs/design/closure-marshalling.md`（10 形状实测，抓出 S39）；S4 关账（前提不成立）；护栏换宿主后 A/B 证明零回归再重录；官网 v0.17.0 版块与 README（UI） | 已合并并推送 |
| Wave 15 | v0.18.0 | 结构体字段里的闭包调用三档不一致修掉（S39：`checker.rs` 先判字段类型走闭包签名检查、`codegen.rs` 走 `lm_call_fn`、认不出的成员调用不再静默 `Vvoid()`；四档逐字节一致，新回归网 8 形状）；LSP 字段 `range` 越界一行修掉（S40，括号深度感知扫描 + 4 新用例）；新增 `std/cli`（`parse`/`has_flag`/`flag_value`/`positionals`，示例 + `docs/std.md` §2.11 + 12 形状双档对拍）；`fmt-check.sh` 负向自测扩到三条（不规范判红、空文件判绿，正向 64 文件）；官网 v0.18.0 版块（四档真实输出 + `std/cli` 真实签名）与 README（UI） | 已合并并推送 |

| Wave 16 | v0.19.0 | 原生档不再把闭包报成「函数」（`T_FN`→「闭包」，四档 stderr 逐字节一致）+ 内建文案间距口径统一（静态 `E3003` 与运行时同句）；后备字体家族拆出独立变量 `LUMEN_GUI_FALLBACK`（驳回"跟随 `LUMEN_GUI_FONT`"方案：实测把中文画成 tofu）+ `.notdef` 实测形态断言；泛型声明 G1 骨架（`<T,U>` 解析 + 类型参数登记 + `E3022` 拒绝，含结构体字面量守卫）；GUI 截图竞态修掉（显示号按进程分配+换号重试、Xvfb 等 socket、8s 硬超时）；官网 v0.19.0 版块与 README/CHANGELOG/ROADMAP | 已合并并推送 |
| Wave 17 | v0.20.0 | 泛型函数单态化（S9 G2：新增 `mono.rs`，按实参类型推断 σ、克隆函数体、mangle 实例名，三档逐字节一致；多类型参数 / `T[]` 形参 / 泛型调泛型 / 闭包内调泛型可用；`E3023` 推断失败与超限、`E3024` 显式类型实参，泛型结构体仍 `E3022`）；`lumen fmt` 不再把泛型声明改写成 `id < T > (…)`（`fmt-check.sh` 加第 4 条负向自测：格式化后仍能 build）；新增 `std/date` 16 个导出（UTC、纯整数 `floor_div`、负毫秒正确、双档一致）；`.notdef` 断言改相对口径（S43）；护栏换宿主后同机 A/B 九内核 ±3% 内再重录；官网 v0.20.0 版块与 README/CHANGELOG/ROADMAP | 已合并并推送 |
| Wave 18 | v0.21.0 | 泛型结构体实例化（S9 G3：`Type::Inst` + `StructLit` 三元组；`mono.rs` 的 `instantiate_struct` 按 σ 克隆描述符、实例名 `{proto}__{类型签名}`、登记 `owned_structs`；`Box<int>`/`Box<string>` 共存、嵌套、`T[]` 字段、实例数组、泛型函数穿结构体；新码 `E3025`）+ 内部实例名不进用户报错（`add1__string` → `add1<string>`）+ `std/seq` 8 个函数级泛型导出 + 闭包封送形状矩阵（14 形状四档，9 条固化 / 5 条登记 / 0 静默错）+ `fmt` 认 `Box<int>{…}` 字面量；官网 v0.21.0 版块与 README/CHANGELOG/ROADMAP | 已合并并推送 |
| Wave 19 | v0.22.0 | 推断缺口收口（`mono.rs`：`Unary(Neg)` 按内层数值类型推断消掉 `E3023 实例化名冲突`；空类型实参 `StructLit` 推断为 `Named` 消掉 `E3025 未知泛型结构体`；`checker.rs::check_call` 新增 `unify_typaram_best_effort` 按实参回填泛型函数返回类型，消掉 `E3006 T 没有字段 value` 与 `E3003 注解不符`）+ 闭包两刀（`codegen.rs`：env 槽名统一 `cap_` 前缀、`fn_ret` 表回填返回结构体局部类型，矩阵 S3/S5/S7/S9 从 `#[ignore]` 挪进 AGREED）+ `spawn` 拒绝口径四档统一（`check_spawn_targets` 窄检查接进 `run` 兜底分支）+ `std/stack` 标准库第一个泛型容器（`Stack<T>`，`st_new/push/pop/peek/len/empty`，三档与黄金输出一致）；官网 v0.22.0 版块与 README/CHANGELOG/ROADMAP | 已合并并推送 |
| Wave 20 | v0.23.0 | 泛型实参推断二期（`mono.rs`：字段 / 下标表达式的静态类型经结构体字段表取回再参与 σ 推断，`get(b.value)` / `id(bag.items[1])` / `Box<Box<int>>` 内层字段四档一致；`want` 期望类型通道贯通 `process_block→process_stat→process_exp→instantiate`，标注局部与 `return` 位置可回填零参泛型构造器的类型参数；`checker.rs::check_call` 三情形口径消掉「check 绿 / build 红」分裂）+ 合并态补正（复核 P1-D1 `struct_fields` 表没接进构造器、P1-D2 `Stat::Return` 期望类型传 None，两处当场修并补四档回归）+ `std/queue` 标准库第二个泛型容器（`Queue<T>`，6 个导出，**非环形**如实登记，`stdlib_stack.rs` 追加嵌套 `Stack<Stack<int>>`）+ S41 三处文案跨档统一（`fetch_add 需要 int，实际 <类型名>`、`不可调用：<类型名>`、解释档「函数」→「闭包」，`selfhost/rt.c` 经 `sync_rt.py` 再生成）+ `docs/design/generics.md` §10 设计增量（`E3026` 同名普通/泛型禁止共存、`E3027` 撞名拆码、类型擦除不排期）；官网 v0.23.0 版块与 README/CHANGELOG/ROADMAP | 已合并并推送 |

**Wave-20 收盘（下一轮先读这段）**：**4 名**程序员（P1 `mono.rs`+`checker.rs`+`generics_infer2.rs` / P2 只新增 `std/queue.lm`+示例+黄金输出+`stdlib_queue.rs` / P3 只追加 `docs/design/generics.md` §10 / P4 `rt.rs`+`interp.rs`+`selfhost/rt.c`+`msg_parity_s41.rs`，四包文件零交集）+ 总管兼 SYS/UI + 刻薄项目经理 1 名。**为什么 4 名**：Wave-19 的三条次日首选切在 `mono.rs`+`checker.rs` / 新增 `.lm` / 设计文档三处，S41 遗留三处与它们零交集，是第 4 个独立包。**为什么不 5 名**：`fmt.rs`/`lsp.rs` 无成型积压项、`E3026` 需先出设计增量（P3 占着设计文档）、S18b/S10 无对应机器。
验收：`cargo test` **330 passed / 0 failed / 4 ignored**（基线 316/0/4）、bootstrap 固定点 **195190 字节 C1==C2**、`verify.sh` **21/21 双档**、fastcmp **一致 56 / 跳过 7 / 问题 0**、`fmt-check` **70 文件 + 4 条负向自测**、docs-liquid 干净、九内核护栏**全绿**（fib +0.9%、arr −11.2%、float −40.8%、matmul −21.0%）。
复核四包：P1 **打回**（首交留 check 绿 / build 红）→ 补三情形后通过，另提 P1-D1〔必修〕/ P1-D2〔应修〕由总管在合并态当场修；P2 / P3 / P4 通过。**P0 = 0**。
**环境陷阱（必读）**：本机 `lumen/target` 工件会陈旧 / 复活（`cargo build` 秒回但二进制是旧的，`rm -rf target` 报 `Device or resource busy`）。验收一律用独立 `CARGO_TARGET_DIR=.work/dbgtgt` 构建，再把正确工件覆盖回 `lumen/target/debug|lumen`；早先两次「假红」即由此而来，规矩已进 `dev/ORG.md`。
**明日首选**：**`E3026` 落地**（设计已写死，零代码）→ **期望类型通道二期，只剩赋值右侧** → **环形队列 + 跨模块 / `extern` 结构体字段表**。
**Wave-19 收盘（下一轮先读这段）**：**4 名**程序员（P1 `mono.rs`+新增 `generics_infer.rs` / P2 `codegen.rs`+矩阵测试 / P3 `checker.rs`+`interp.rs`+`main.rs`+新增 `spawn_reject.rs` / P4 只新增 `std/stack.lm`+示例+黄金输出+`stdlib_stack.rs`，四包文件零交集）+ 总管兼 SYS/UI + 刻薄项目经理 1 名。**为什么 4 名**：Wave-18 收盘把「次日首选 #1/#2/#3」切在 `mono.rs` / `codegen.rs` / `checker.rs`+`interp.rs` 三处不同文件域，加上只动新增 `.lm` 的第 4 包，数得出 4 个独立包。**为什么不 5 名**：G4 要抢 `mono.rs`+`checker.rs` 且需先出设计增量；S41 三处要动 `rt.rs`（`sync_rt.py`+`selfhost/rt.c`+严格 gcc+三轮整链编译，与四路 `cargo test` 对撞）；`fmt.rs`/`lsp.rs` 无成型积压项；S18b/S10 无对应机器。
验收：`cargo test` **316 passed / 0 failed / 4 ignored**（基线 303/0/8，+13 通过、ignored −4）、bootstrap 固定点 **195190 字节 C1==C2**、`verify.sh` **21/21 双档**、fastcmp **一致 56 / 跳过 7 / 问题 0**、`fmt-check` **70 文件 + 4 条负向自测**、九内核护栏换宿主（8457C）后**同机 A/B 零回归再重录**、复跑全绿。复核四包：P1 有条件通过 / P2 通过 / P3 有条件通过 / P4 通过，**必修 0 条**，观察 7 条（含 run 兜底对 E3025 类放行、`fn_ret` 只补直接 Name 被调、`st_new` 的 `sample` 形参属语言限制妥协）。
**本轮增量（复核之后补的第 5 处改动）**：`checker.rs::check_call` 泛型分支按实参做尽力而为 σ 推断回填返回类型——这是 P1 自报「`get(Box<int>{…})` 在 check/build 仍 E3006」的收口，复核已在合并态复验（四档 rc=5 / `1 7`）。
**明日首选**：**G2-infer-2**（泛型实参推断扩到字段/下标表达式：`get(b.value)` 今日实测仍 `E3023`；零参构造器改预期类型驱动）→ **std/queue + `Stack<Stack<int>>` 回归固化** → **G4 第一步（先交设计增量）**。
**新红线（进 `dev/ORG.md`）**：① 修「推断层」缺陷必须同时验证 `run` 与 `check`/`build`——否则只是把 `E3025` 换成 `E3006`；② 跨层修复（mono / checker / codegen）必须在合并态用「四档 + check」五路对拍，单路绿不算绿。

**Wave-18 收盘（下一轮先读这段）**：**3 名**程序员（P1 `mono/checker/codegen/interp/parser` 系 = G3 泛型结构体 + 实例名报错 / P2 只有新增 `closure_shapes_matrix.rs` + 设计文档 / P3 只有 `std/seq.lm` + 文档 + 新增测试，三者文件零交集）
+ SYS/UI（总管兼）+ 刻薄项目经理 1 名。**为什么 3 名**：G3 与「实例名不进报错」同域同文件，合成一人才不会两双手改同一处命名表；P2/P3 只动新增文件，能独立验收。**为什么不 4 名**：S41 遗留要 `rt.rs`+`interp.rs`，`rt.rs` 一开就是 `sync_rt.py`+`selfhost/rt.c`+严格 gcc+三轮整链编译，与 G3 的全量 `cargo test` 在 4 核上直接对撞。
验收：`cargo test` **303 passed / 0 failed / 8 ignored**（基线 287 + 16）、bootstrap 固定点 **195190 字节 C1==C2**、`verify.sh` **21/21 双档**、fastcmp **一致 56 / 跳过 7 / 问题 0**、`fmt-check` **68 文件 + 4 条负向自测**、九内核护栏全绿（宿主换回 Intel 6986P-C，先同机 A/B：CPU 时间 ±4.7% 内）。复核三包全过、**必修 0 条**，观察 6 条（调试打印仍出实例名 / `run` 兜底文案精度 / 泛型返回嵌套结构体后对局部取字段 E3006 / E3011 残留 `T` / P2 绕过变体未固化 / 负字面量 E3023）。
**本轮自己撞出来的坑（明日首选）**：`mono.rs::infer_exp` 的推断缺口——`Neg(Int)` 没推断成 `int`（`sq_take(xs, -2)` 报 E3023）、泛型结构体**字面量**或未标注局部变量当泛型实参时推不出类型实参（`get(Box<int>{…})` 报 E3023，先绑带标注局部变量才通）。README/官网示例已按实跑改写，并把这条限制写进「已知限制」。
明日首选：**G2-infer 收口** → **S3c2 第一刀（env 槽名与 helper 形参冲突，矩阵 §9）** → **S3c2 第二刀（返回结构体成员调用）** → G4。

**Wave-18 发版实况**：发版提交 `435d503`，tag `v0.21.0` 打在 `435d503`（CI `52657937821` 双 job 绿：Linux 全流程 6m46s + Windows 冒烟 1m8s；Pages `52657936246` 绿）；
release 三附件 `lumen-0.21.0-x86_64-unknown-linux-gnu.tar.gz`（2,184,270 B）+ `Lumen-v0.21.0-src.tar.gz`
（`git archive v0.21.0` 现打，985 条目，20,275,273 B）+ `SHA256SUMS`；线上 https://ongikan.github.io/lumen/ 已出现 v0.21.0。
本段与下面的收盘段落是在 tag 之后补的文档提交，**发布产物不含这两段记录**（与前几轮同口径）。

**Wave-17 收盘（历史）**：**3 名**程序员（`checker/codegen/interp`+`mono.rs` 系 / `fmt.rs` 系 / `std/date` 系，文件零交集）；刻薄项目经理独立复核三包全过（无 P0/P1），最严重一条是**同名普通函数与泛型函数暂不支持共存**（编译期判重复定义，不静默误绑）。

**Wave-16 收盘（历史）**：**2 名**程序员（`rt.rs`+`interp.rs` 系 / `parser.rs`+`ast.rs`+`checker.rs` 系，文件零交集）
+ SYS/UI（总管兼）+ 刻薄项目经理 1 名。**为什么只开 2 名**：今日能独立验收的包只有两个，`lsp.rs`/`fmt.rs`/`std/**` 没有成型的积压项，
S3c2 要先切形状，把 S41 里的 `checker.rs` 一句文案拆给第三人只会让同一处口径落在两双手里；4 核上两路构建 + 全量测试已是合理上限。
验收：`cargo test` **264 passed / 0 failed / 3 ignored**（基线 249 + 15）、bootstrap 固定点 **195190 字节 C1==C2**、
`verify.sh` **21/21 双档**、fastcmp **一致 56 / 跳过 7 / 问题 0**、框架 **34 项**、`fmt-check` **64 文件全绿 + 3 条负向自测**、
九内核护栏全绿（max `arr +10.8%`、`struct +7.5%`）、`dev/verify-all.sh` **509.897 s** 全绿。
**复核抓到的必修两条都已关闭**：① 后备字体跟随 `LUMEN_GUI_FONT` 会让中文变豆腐块（改成独立 `LUMEN_GUI_FALLBACK`）；
② 泛型结构体**字面量**绕过 `E3022`（补 `Exp::StructLit` 守卫 + 2 用例 + 负向自测，拿掉守卫必挂）。
明日首选：**G2 泛型函数单态化**（入口已在 `docs/design/generics.md`）→ **S3c2 剩余形状**（先切清单）→ **S43 `.notdef` 断言抗漂移**（SYS 顺手带）。
两条新红线（已进 `dev/ORG.md`）：**"配置统一"不许拿中文可读性换**；**测试健壮性按全量 `cargo test` 口径验收，单跑绿不算绿**。

**Wave-16 发版实况**：发版提交 `007ace2`，tag `v0.19.0` 打在 `007ace2`（CI `52201816384` 双 job 绿 + Pages `52201814418` 绿）；
release 三附件 `lumen-0.19.0-x86_64-unknown-linux-gnu.tar.gz`（2,088,071 B）+ `Lumen-v0.19.0-src.tar.gz`
（`git archive v0.19.0` 现打，20,183,734 B）+ `SHA256SUMS`；线上 https://ongikan.github.io/lumen/ 已出现 v0.19.0。
本段与下面的收盘段落是在 tag 之后补的文档提交，**发布产物不含这两段记录**（与前几轮同口径）。

**Wave-15 收盘（下一轮先读这段）**：3 名程序员（`checker.rs`+`codegen.rs` / `std/cli.lm`+文档 / `lsp_index.rs` 零交集）
+ SYS/UI/RV 各一，未派 `rt.rs`（M6b 尾巴与 S41 都要它，4 核上开它会与全量验收打架，理由已写进 `dev/waves/2026-12-27.md`）。
验收：`cargo test` **249 passed / 0 failed / 3 ignored**（基线 243，+6）、bootstrap 固定点 **195190 字节 C1==C2**、
`verify.sh` **21/21 双档**、fastcmp 一致 55 / 跳过 7 / 问题无、框架 **34 项**、`fmt-check` **64 文件全绿 + 3 条负向自测**、
九内核护栏全绿（单跑 max `arr +12.5%`；`verify-all.sh` 里 max `struct +22.5%`）、`verify-all.sh` **427.759 s** 全绿。
**复核更正项**：独立复核判 UI「有条件通过」——页面缺 `std/cli` 真实签名；总管合并时已补四个签名与四档真实输出。
明日首选：**S41**（`rt.rs` 与 `checker.rs` 今天都腾空）→ **M6b 尾巴**（同吃 `rt.rs`，与 S41 串给同一人或分轮）→
**S9 G1 骨架**（只动 parser/ast/checker 骨架）→ **S42**（`gui_xft_size` 截图竞态，SYS 顺手带）。
新增红线（已进 `dev/ORG.md`）：**GUI 截图测试在并行负载下会挂，`gui_xft_size` 报红先单跑复验，别把竞态记到补丁账上**。

**Wave-15 发版实况**：发版提交 `9db3fbe`（`3bc57a0` 为主体，`9db3fbe` 修错字），tag `v0.18.0` 打在 `9db3fbe`；
CI `52036341081` 双 job 绿（5m51s）+ Pages `52036339619` 绿；release 三附件
`lumen-0.18.0-x86_64-unknown-linux-gnu.tar.gz`（2,076,132 B）+ `Lumen-v0.18.0-src.tar.gz`（`git archive v0.18.0` 现打）+ `SHA256SUMS`；
线上已出现 v0.18.0。

**Wave-14 收盘（下一轮先读这段）**：3 名程序员（`fmt.rs`+`main.rs` / `rt.rs`+`interp.rs` / `lsp.rs`+`lsp_index.rs` 零交集）
+ 设计文档岗 1 名（不编译，不计入程序员）+ SYS/UI/RV 各一。验收：`cargo test` **243 passed / 0 failed**、
bootstrap 固定点 **195190 字节 C1==C2**、`verify.sh` **21/21 双档**、fastcmp 一致 55 / 跳过 7 / 问题无、
框架 **34 项**、`fmt-check` **0/62**（负向自测通过）、九内核护栏全绿、`verify-all.sh` **386.904 s** 全绿。
**S4 已关账**（`lm_stdesc` 跨模块问题前提不成立，证据在 `dev/waves/2026-12-26.md` 文末），别再提。明日首选：
**M6b 尾巴**（独占 `rt.rs`）→ **S39**（结构体字段里的闭包调用不通，独占 `checker.rs`+`codegen.rs`，可与 M6b 并行）
→ **S41**（native 闭包 tag / checker 静态文案，抢 `rt.rs`）→ **S9 G1 骨架**（抢 `checker.rs`，只能排在 S39 之后）
→ **S40**（LSP 字段 range 收窄）。两条新红线进 `dev/ORG.md`：**闸门类脚本必须自带负向自测**、**宿主机每天来回换，护栏只看 fingerprint**。

**Wave-14 发版实况**：发版提交 `a2ee3bb`（tag 打在 `7bdbd98`，见下），CI `51869822658` 双 job 绿 + Pages `51869821719` 绿，线上已出现 v0.17.0；release 三附件 `lumen-0.17.0-x86_64-unknown-linux-gnu.tar.gz`（2,068,455 B）+ `Lumen-v0.17.0-src.tar.gz`（`git archive v0.17.0` 现打）+ `SHA256SUMS`。**第一次 push 后 CI 红过一次**：`scripts/check-docs-liquid.sh` 把复核报告正文里自述的"双花括号扫描干净"（原文里写了两个字面花括号） 当成真的未转义 Liquid 标签（新文档闸门第一次误伤"讨论闸门本身"的文本）。已按闸门要求改成 `&#123;&#123;`，tag 打在修复后的 `7bdbd98` 上——**发布产物含这次修复**。教训：写"关于花括号的讨论"也会被闸门抓，扫到就先转义。

**Wave-13 收盘（下一轮先读这段）**：3 名程序员（`rt.rs` 系 / `fmt.rs` / `std/json.lm` 零交集）+ SYS/UI/RV 各一。验收：`cargo test` **224 passed / 0 failed**、bootstrap 固定点 **195190 字节 C1==C2**、`verify.sh` **21/21 双档**、fastcmp 一致 55 / 跳过 7 / 问题无、框架 **34 项**、`fmt-check` **0/62**、九内核护栏全绿（A/B 证明零回归后按新宿主机 8457C 重录基线）。明日首选：**S4**（`lm_stdesc` 跨模块同源，独占 `rt.rs`，规格已可判定）→ **设计文档岗**（`docs/design/generics.md`、`docs/design/closure-marshalling.md`）→ **M6b 尾巴**（后备字体家族吃 env、`.notdef` 断言，同样抢 `rt.rs`）。两条新红线进 `dev/ORG.md`：**fmt 闸门作用域不许放大**、**改 fmt 口径必须同轮全仓重排**。发版实况：发版提交 `ff08025`、tag 在 `7299647`、release 三附件、CI `51690963454` + Pages `51690962037` 绿、线上已出现 v0.16.0。

**Wave-12 收盘（下一轮先读这段）**：3 名程序员（`rt.rs` 系 / `codegen.rs` / `std/string.lm` 零交集）+ SYS/UI/RV 各一。
发版提交 `5a26717`、tag 在 `1113854`、release 三附件、CI `51479943307`+`51480879099` 双 job 绿、Pages 绿、线上已出现 v0.15.0。
验收：`cargo test` **218 passed / 0 failed**、bootstrap 固定点 **195190 字节 C**、`verify.sh` **21/21**、fastcmp 零问题、
框架 **34 项**、九内核护栏全绿（arr +14.9% / struct +15.7%，容差 25%）、`verify-all.sh` **333.392 s**。
明日首选：**S30**（字符串越界文案三档统一，独占 `rt.rs`+`interp.rs`）→ **S4**（`lm_stdesc` 跨模块同源，规格已写可判定）→
**设计文档岗**（`docs/design/generics.md`、`docs/design/closure-marshalling.md`）→ **S34 候选**（`lumen fmt --check std/ examples/` 幂等性）。
两条纪律新增进 `dev/ORG.md` 红线：**改内建参数语义必须全仓 grep 调用点 + 加数值断言**；**护栏基线换机先同机 A/B 再重录**。

**Wave-10 发版实况（补齐，给下一轮看）**：
- 提交 `8ea593e`，push 后 CI run `50942508217` 双 job 绿（Linux + Windows）、Pages run `50942505259` 绿，之后才打 tag **`v0.13.0`**；release：[ONGIKAN/lumen v0.13.0](https://github.com/ONGIKAN/lumen/releases/tag/v0.13.0)，附件 `lumen-0.13.0-x86_64-unknown-linux-gnu.tar.gz` + `Lumen-v0.13.0-src.tar.gz`（`git archive` 从标签现打）+ `SHA256SUMS`。线上 https://ongikan.github.io/lumen/ 已验证出现 v0.13.0 内容。
- 本轮护栏口径动过三处，**下轮开工先读 `bench/guard.sh` 顶部注释与 `bench/BENCH.md` 再动它**：探针容差 100%（8 MiB 探针缓存驻留、空载自漂移 +82%，实测数据在 §七）、`LOAD_IDLE_MAX` 2.0（护栏自身构建会顶到 1.1）、子轮默认 7（`arr`/`struct`/`float` 高方差）。
- 本轮新发现的坑：**解释档测试用进程环境变量计数 + cargo 并行跑同二进制会串台**（`stdlib4.rs` 已加进程内互斥锁）。以后写任何"跨用例共享进程状态"的测试，先串行化。

**硬顺序（Wave-7 教训）**：push → 等 CI 双 job 绿 → 再打 tag → 再 `gh release create` + `package.sh --tag … --upload-gh`。v0.10.0 那次先发版后看 CI，结果 tag 落在红提交上，只能再用 v0.10.1 补；不许再犯。

排队区见 `dev/BACKLOG.md`。**Wave-11 收盘**：3 名程序员（文件零交集）+ SYS/UI/RV 各一；独立复核合并态 `210 passed / 0 failed`、bootstrap 固定点 C1==C2（195,190 字节）、`check.sh` 一致、五包无冲突。复核判 UI「有条件通过」——版块/README 把内存不足、越界也算成已带位置，与实测不符，总管按实测改了文案（只承诺除零/取模零带位置）。**下一轮首选 M6b（Xft 字号/字体家族/缺字回退，独占 `rt.rs`）**，其次 S4 先把规格写成可判定一条再派、S29+S30 小口径收尾、S3c2/S9 先出设计。三条 Wave-11 遗留：S29 借用读让越界行号晚一行、S30 字符串越界文案三档不一致、S31 `--safe` 对从未读取的借用读不发检查（口径待裁定）；JIT `__oob`/`oom` 出口仍不带位置（路径不可达，只对齐了文案）。

**Wave-10 定论**：**S25 已于 Wave-10 结案**（量测伪影，九个内核零回归，证据 `dev/artifacts/2026-12-22/ab-v060-vs-v012.sh`），别再去二分「历史漂移」；真缺陷是基线口径，已由 SYS 的机器状态指纹接手。下一轮首选 **S27**「自举编译器报错接行号」（要改 parser/AST 携带位置，危及自举固定点，须先出设计），其次 **S22**「结构体数组剩余形状回归」、**S4**「`lmtypes.h` 跨模块共享 `lm_stdesc`」、**S3c2**「闭包跨边界封送」。三条 Wave-10 遗留尾巴：JIT 除零/取模零出口位置桩（S28 遗留）、内层被捕获 env 连带释放 + 逃逸形状（S24 遗留）、`struct` 内核高方差（CV 14~18%）。S6 / S21c / M5 / M6 / S24 / S26 / S28 已完成，别再重提。

**Wave-9 给自己留的两条纪律**（已写进 `dev/ORG.md` 红线）：
1. 改 `lumen/src/rt.rs` 的当轮必须 `python3 selfhost/sync_rt.py` 并把 `selfhost/rt.c` 一起提交——否则"跑一次自举就把工作树弄脏"，而且自举链编不过框架程序。
2. 加/改内建必须同步 `selfhost/codegen_part.lm` 的内建表；`tests/builtin_selfhost_parity.rs` 与 `bootstrap.sh` 第 6 步是闸门，不许绕过。

**Wave-9 发版实况（补齐，给下一轮看）**：
- tag **`v0.12.0`** 打在 `78ac8d3`（CI run `50700158663` 双 job 绿之后）；release：[ONGIKAN/lumen v0.12.0](https://github.com/ONGIKAN/lumen/releases/tag/v0.12.0)，附件 `lumen-0.12.0-x86_64-unknown-linux-gnu.tar.gz` + `Lumen-v0.12.0-src.tar.gz`（`git archive` 从标签现打）+ `SHA256SUMS`。
- 发版当天 CI 红过一次、Pages 红过两次，都不是"本地绿就够了"的类型，教训已进红线：
  1. **新 GCC 把 `-Wreturn-mismatch` 当错误**：运行时里 `lm_val` 函数写 `return;` 本地 gcc 11 只警告，CI 直接编不过。改 `rt.rs` 后本地要用 `gcc -Werror=return-type` 编一遍抽出来的 `RT`。
  2. **Pages 用 Jekyll 渲染全仓 `.md`**：不闭合的三连花括号会让整站挂掉（连挂两次，第二次是我在当日记录里照抄报错原文）。闸门 `scripts/check-docs-liquid.sh` 已进 `dev/verify-all.sh`（第零项）与 CI。
- 收尾提交在 tag 之后：`526be34`（转义花括号）、`b8c7b9f`（加闸门）。**tag 与 release 不含这两笔**，只是文档与检查脚本，不影响发布产物；下一轮若要在 tag 之后追加，照此口径记录清楚即可。

| Wave 21（加开轮） | v0.24.0 | 官网在线跑 Lumen：解释档整条管线编到 `wasm32-unknown-unknown`（裸 C ABI：`lumen_alloc`/`lumen_dealloc`/`lumen_run`/`lumen_result_ptr`/`lumen_version_{ptr,len}`，结果 JSON `{"stdout","stderr","exit"}`），剥离面只有 JIT（`cranelift` 五 crate 按 target 门控 + `jit`/`jit_rt` 桩 + `clock()` 空实现，解释器语义零改动，**新增构建依赖 0**，不引 wasm-bindgen/wasm-pack/wasm-opt/clang）；`interp.rs` 新增 `wasm_capability_bucket` 五桶（fs/net/gui/time/**process**）让依赖宿主 OS 的原语在浏览器里明确报「浏览器内不可用」而不是静默返回空或落成 wasm 陷阱；`index.html` 新增 `#play` 在线试用块（5 个真实示例、可改代码再运行、stdout/stderr/退出码、降级横幅、移动端堆叠、导航与站内搜索收录）；新增 `scripts/wasm-smoke.mjs`（node 直连 ABI，进 CI）与 `scripts/wasm-browser-check.sh`（无头 Chromium + CDP，11 条断言 + 三张截图）；CI 新增 `wasm` job；`fmt-check.sh` 作用域加 `web/examples/*.lm`；官网 v0.24.0 版块与 README/CHANGELOG/ROADMAP | 已合并并推送 |

**Wave-21 收盘（下一轮先读这段）**：**3 名**程序员（P1 构建链 + C ABI + loader / P2 只改 `index.html` 的试用块 / P3 5 条示例 + 浏览器验收脚本，三包文件零交集）+ 总管兼 SYS/UI + 独立复核 1 名。**为什么 3 名**：本轮只有三条互不抢文件、各自可独立验收的链（wasm 构建 / 页面 / 示例与验收），用户要求的「先做剥离可行性验证」由总管自己 spike 做完（结论写进 `docs/ROADMAP.md` 与派单），不另设包。**为什么不是 2 名**：P2（纯前端页面）与 P3（示例 + 无头验收）虽有契约依赖，但可以「先按契约写、降级态可测」，拆开并行才赶得上当日；合并态由总管复验。**上一轮是 4 名，本轮不是沿用**：本轮没有第二个语言特性包，也不动 `mono.rs`/`checker.rs`。
