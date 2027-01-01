# 开发积压表（总管维护，唯一优先级来源）

> 排序依据：先"解锁规模最大"，再"能验证"，最后"好看"。
> 状态：`排队` / `本轮` / `已合并` / `打回待重做` / `否决`

## Wave 1（v0.4.0，已合并，5 个文件不重叠的工作包）

| # | 工作包 | 主要文件 | 验收要点 | 状态 |
|---|---|---|---|---|
| W1 | `?` 短路错误传播 | `parser.rs` `ast.rs` `token.rs` `checker.rs` `interp.rs` `codegen.rs` + 规格/用例 | `expr?` 在两档行为一致；函数外使用报编译错 | 已合并 |
| W2 | `lumen fmt` 行内空格规范化 | `fmt.rs` `tests/fmt_*.rs` | 幂等、`--check` 语义不变、21 示例格式化后输出不变 | 已合并 |
| W3 | `lumen lsp` 补全 + 跳转定义 | `lsp.rs` + 新文件 | `textDocument/completion`、`textDocument/definition` 真实 JSON-RPC 会话测试 | 已合并 |
| W4 | 标准库 `std/` 首批模块 | 新增 `std/*.lm` `tests/stdlib.rs` `docs/std.md` | `math/string/list` 双档输出一致，示例可 `lumen run` | 已合并 |
| W5 | CI + 发行打包 + `lumen new` | `.github/workflows/ci.yml` `scripts/*.sh` `main.rs` `docs/CHANGELOG.md` | CI 能跑；`lumen new foo` 出可构建工程 | 已合并 |

## 已结案（Wave 10 开盘复核，2026-12-22）

| # | 结论 | 证据 |
|---|---|---|
| S25 | **不成立（量测伪影），关账。** `arr` / `struct` 相对 v0.6.0 并不慢，反而更快 | 同一会话、交替 A/B（v0.6.0 编译器 vs v0.12.0 编译器，同一份 `bench/v2/*.lm` 源码，各 5 次中位数）：`arr` 7.603→6.843（−10.0%）、`struct` 7.045→4.942（−29.9%）、`matmul` 7.445→7.450（持平）、其余八内核差 ≤2.5%。复算脚本 `dev/artifacts/2026-12-22/ab-v060-vs-v012.sh`。基线里的 37.851/35.043 是**在 7 个 agent 同时编译的负载档**记的（`arr`/`struct` 访存带宽敏感）；连代码零改动的 `matmul` 都从基线 5.354 变成实测 7.30，同一份代码不可能这样，只能证明基线本身不可比。**真正的缺陷是护栏基线口径**，转 Wave-10 SYS 包（机器状态指纹） |

## 已结案（Wave 16 收盘，2026-12-28，v0.19.0）

| # | 结论 | 证据 |
|---|---|---|
| S41 | **已合并**。`T_FN` 改报「闭包」，四档 stderr 逐字节一致；内建文案间距口径按 `want` 首字节判定，静态 `E3003` 与运行时同句 | `tests/closure_typename.rs`（3 用例，四档对拍）；当日实测四档输出完全相同；`builtin_type_msg.rs` 同步新口径 |
| M6b 尾巴 | **已合并，但换了修法**。原提案「后备跟随 `LUMEN_GUI_FONT`」被否决：实测把中文画成 tofu（205px→125px）。改为独立变量 `LUMEN_GUI_FALLBACK`，默认仍走 CJK 链；`.notdef`（U+10FFFD）按实测形态断言 | `tests/gui_xft_fallback.rs`（4 用例：默认真字 206px / 显式接管 126px / 假家族 / .notdef fg=229 bbox=[22,37,43,62]） |
| S42 | **已合并**。显示号按进程分配+换号重试、Xvfb 等 socket 且起不来硬报错、截图 8s 硬超时、存活 3s→12s | 全量 `cargo test` 66 个二进制全绿；两路并发各 6/6；无残留 `import` |
| S9 G1 | **已合并**（骨架）。`<T,U>` 可解析、类型参数可登记；调用泛型函数/泛型结构体当类型/字面量一律 `E3022`；`<>`/未闭合 `E2001` | `tests/generics_skeleton.rs`（8 用例，含负向自测：拿掉守卫必挂）；夹具 v33 + 2 个 invalid |

## 已结案（Wave 17 收盘，2026-12-29，v0.20.0）

| # | 结论 | 证据 |
|---|---|---|
| S9 G2 | **已合并**。泛型函数按调用点实参类型单态化：新增 `lumen/src/mono.rs`（推断 σ → 克隆函数体 → mangle `{proto}__{类型签名}` → 实例层补查），三档逐字节一致；多类型参数、`T[]` 形参、泛型调泛型、闭包内调泛型均可用；`E3023` 推断失败/冲突/超限（深度与个数 64）、`E3024` 显式类型实参，泛型结构体仍 `E3022` | `lumen/tests/generics_mono.rs`（13 形状，含 4 个负向）；`docs/design/generics.md` G2 落地记录；复核独立探针 10 组三档一致 |
| fmt 泛型 | **已合并**（本轮新发现的缺陷）。`lumen fmt` 原把类型位置的 `<`/`>` 当比较运算符，`function id<T>(x: T): T` 被改成 `function id < T > (x: T): T`——闸门改坏合法源码。现按上下文区分，`<>` 内侧不留空格、紧贴名字，比较运算符不变；`fmt-check.sh` 加第 4 条负向自测「泛型样本格式化后必须仍能 build」 | `lumen/tests/fmt_generics.rs`（9 用例）；`scripts/fmt-check.sh` 4 条自测；66 文件全绿 |
| S43 | **已合并**。`.notdef` 断言改相对口径：方框宽高比 + 填充率 + 高度与字号同量级 + 宽度与同轮真字宽度同量级；绝对像素只打印作诊断 | `lumen/tests/gui_xft_fallback.rs` 实测：`fg=229`、`bbox=[22,37,43,62]`、真字「中」宽 22px、比例 1.00 |
| 新：`std/date` | **已合并**。16 个导出（闰年/月天数/civil↔days/7 个取值/星期/中英名/ISO 格式化/自定义格式/解析），UTC、纯整数、自写 `floor_div` 处理负毫秒 | `lumen/tests/stdlib_date.rs`（33 条期望行）；`std/examples/expected/date_demo.out` 双档一致 |

## 已结案（Wave 18 收盘，2026-12-30，v0.21.0）

| # | 结论 | 证据 |
|---|---|---|
| S9 G3 | **已合并**。泛型结构体实例化：`Type::Inst` + `StructLit` 三元组；`mono.rs` 的 `instantiate_struct`（克隆描述符、按 σ 替换字段类型、实例名 `{proto}__{类型签名}`、登记 `owned_structs`）与 `rewrite_inst`（递归嵌套实例并改写成普通 `Named`）；`Box<int>`/`Box<string>` 共存、`Box<Box<int>>`、`Bag<T>{items: T[]}`、`Box<int>[]`、泛型函数穿结构体全部三档逐字节一致 | `lumen/tests/generics_struct.rs`（14 例，含 6 条负向）；`docs/design/generics.md` G3 落地记录；复核 11 组自写探针四档一致 |
| E3024-msg | **已合并**。友好名表 + `friendly_errs()`：报错里 `add1__string` → `add1<string>`、`Box__int` → `Box<int>`，只改文案来源不改判定 | `generics_struct.rs` 用例 14 |
| E3025 | **新增**（编译期）：类型实参个数不符 / 普通结构体带实参 / 未知泛型结构体 / 实例名冲突 / 深度与个数超限 64；裸用泛型结构体仍 E3022，未知实参 E3008、未知字段 E3006、字段不符 E3003（既有文案未改） | 同上级 |
| S3c2 清单 | **已合并（只读探测）**。14 个新形状四档矩阵：9 条全档一致并固化回归，4 条档间不一致（返回结构体的局部类型未推断 → `lm_fatal("无法识别的成员调用")`；env 槽名与 helper 形参 `a` 的 C 标识符冲突，命中 2 条），1 条 `spawn` 接受不了闭包且两档报错口径分裂；**0 条静默错误** | `lumen/tests/closure_shapes_matrix.rs`（9 通过 + 5 `#[ignore]` 带实测基线）；`docs/design/closure-marshalling.md` §9（含下一轮 3 条修复切法） |
| 新：`std/seq` | **已合并**。8 个泛型导出 `sq_sum/contains/index_of/reverse/take/skip/min/max`，`int[]`/`string[]` 全通（`sq_sum` 另支持 `float[]`）；空表写错误槽、take/skip 夹紧、`index_of` 未命中 `-1` | `lumen/tests/stdlib_seq.rs`（三档对拍 + 黄金输出）；`std/examples/expected/seq_demo.out` |
| 新（缺陷） | **G2 推断缺口**（复核 P3-D1）：`Neg(Int)` 在 `infer_exp` 未推断为 `int`，导致 `sq_take(xs, -2)` 报 E3023；另：泛型函数实参为结构体**字面量**或未标注局部变量时推不出类型实参（`get(Box<int>{…})` 报 E3023，`local a: Box<int> = …` 后可通） | 见 `std/examples/seq_demo.lm` 写法与 README「已知限制」；下一轮首选 #1 |

## 已结案（Wave 19 收盘，2026-12-31，v0.22.0）

| # | 结论 | 证据 |
|---|---|---|
| G2-infer | **已合并**。① `infer_exp` 给 `Unary(Neg)` 按内层数值类型推断（`-2` 不再落到 unknown），同一泛型函数正负实参共用同一实例、`take(xs,3)`+`take(xs,-2)` 四档 `3 0`；② 空类型实参的结构体字面量推断为 `Named(mangle)`，`get(Box<int>{…})` 不再报 `E3025 未知泛型结构体 Box__int`；③ **追加**：`checker.rs::check_call` 泛型分支按实参静态类型做尽力而为 σ 推断回填返回类型（新增 `unify_typaram_best_effort`），`local x = get(...); x.value` 不再 `E3006`、`local si: Stack<int> = st_new(0)` 不再 `E3003`。两条主修复做过「拿掉守卫必挂」突变自证 | `lumen/tests/generics_infer.rs`（9 例：6 正向四档对拍 + 3 负向）；`docs/design/generics.md` §9 |
| S3c2-fix1 | **已合并**。`gen_closure` 的 env 字段 / helper 局部 / env 填值三处统一 `cap_<原名>` 前缀，与 helper 形参 `ep/argc/a` 和闭包形参局部 `a0/a1/…` 隔离；矩阵 S5 `42`、S7 `6` 四档逐字节一致 | `lumen/src/codegen.rs`；`lumen/tests/closure_shapes_matrix.rs`（S5/S7 进 AGREED）；`docs/design/closure-marshalling.md` §9.6 |
| S3c2-fix2 | **已合并**。新增 `fn_ret` 表；`Local` 初值为具名函数调用时把返回类型登记进 `vtypes`，字段闭包调用不再落到 `lm_fatal("无法识别的成员调用 f")`；认不出的成员调用仍运行期明确报错（未回退静默） | 同上（S3 `42`、S9 `42` 四档一致） |
| S11 spawn 口径 | **已合并**。抽出窄检查 `check_spawn_targets`，`run` 兜底分支执行前只调它；`check`/`build` 路径未改。四档同为 `error[E3013] 函数 main: spawn 只能作用于顶层函数，f 不是`，stderr 逐字节一致 | `lumen/tests/spawn_reject.rs`（2 负向四档 + 1 正向）；`docs/design/closure-marshalling.md` §9.6 |
| 新：`std/stack` | **已合并**。标准库第一个泛型容器 `Stack<T>`：`st_new/push/pop/peek/len/empty`，`Stack<int>` 与 `Stack<string>` 同程序共存，三档与黄金输出逐字节一致；空栈写错误槽 | `lumen/tests/stdlib_stack.rs`；`std/examples/expected/stack_demo.out`；`docs/std.md` §2.14 |
| 新（发现） | **泛型实参仍是「字面量才行」**：字段 / 下标表达式直传泛型函数（`get(b.value)`）报 `E3023`；零参泛型构造器 `st_new<T>(): Stack<T>` 的 `T` 只在返回位置、无从推断（`E3023`）；嵌套容器 `Stack<Stack<int>>` 三档实测可用但**未进回归** | 复核实测（见 `dev/reviews/2026-12-31-wave19.md`）；三条都进下方排队 |

## 已结案（Wave 21 收盘，2027-01-01，v0.24.0，加开轮）

| # | 结论 | 证据 |
|---|---|---|
| WASM-1 | **已交付**：官网在线试用（解释档编 wasm32 走裸 C ABI）。剥离面 = cranelift 按 target 门控 + `jit`/`jit_rt` 桩 + `clock()` 空实现，解释器语义零改动；新增构建依赖 0 | 产物 609,619 字节、导入表为空；`scripts/wasm-smoke.mjs` 5 示例逐字节 + 3 桶桩全过；`scripts/wasm-browser-check.sh` 11/11（真 index.html，无头 Chromium）；截图 `dev/artifacts/2027-01-01-wasm/` |
| WASM-2 | **补漏（P1 遗留）**：宿主/进程类原语原来不在桩里——`sys_pid`/`sys_setenv`/`exit` 会 panic 成 `unreachable`，`env`/`sys_cwd`/`sys_hostname`/`cpu_count` 静默返回空串/1 | 新增 `process` 桶（`interp.rs::wasm_capability_bucket`），逐个探针改为 `浏览器内不可用（process）：…` + exit 1；`wasm-smoke.mjs` 固化三桶断言 |
| WASM-3 | **遗留**：`exit()` 无法在浏览器里终止解释器（已明确报错并提示改用 `return`）；wasm 不展开 `import`（示例内联 `std/stack` 定义）；`wasm-opt` 未上（595 KB 带 name/producers 段）；loader streaming 回退只在浏览器验证，node 侧只走 `wasmBuffer` | `docs/ROADMAP.md` v0.24.0「已知限制」 |
| WASM-4 | **遗留（下一轮候选）**：给解释器加跨层「提前退出码」通道，让 `exit(n)` 在浏览器里也成立；把 `wasm-opt` 体积压缩做成「可装 + 不给 CI 加依赖」再上 | 同上报 |

## 已结案（Wave 20 收盘，2027-01-01，v0.23.0）

| # | 结论 | 证据 |
|---|---|---|
| G2-infer-2 | **已合并**。① `mono.rs` 字段访问表达式按普通结构体字段表取回静态类型再参与 σ 推断，穿过「字段 → 字段」「字段 → 数组下标」混合形状（`get(b.value)` 5、`Box<Box<int>>` 内层 9、`bag.items[1]` 6，四档一致）；② `want` 期望类型通道贯通 `process_block→process_stat→process_exp→instantiate`，标注局部 `local s: Stack<int> = st_new()` 回填 `T=int`；③ `checker.rs::check_call` 三情形口径：死原型声明层 `E3023` / 有期望类型放行 / 被调用无期望类型 `E3023`，`check` 与 `run`/`build` 不再分裂。两条主修复做过「拿掉守卫必挂」突变自证（拿掉字段推断 → 探针 A 挂；拿掉期望回填 → 探针 B 挂，互不影响） | `lumen/tests/generics_infer2.rs`（9 例：6 正向四档对拍 + 3 负向含 check 级）；`docs/design/generics.md` §10 |
| 新：`std/queue` | **已合并**。标准库第二个泛型容器 `Queue<T>{items: T[], head: int, tail: int}`，6 个导出 `qn_new/qn_push/qn_pop/qn_peek/qn_len/qn_empty`；`int` 与 `string` 同程序共存；空队列写错误槽后按契约返回。**非环形实现**（弹出写零值不回收，缓冲=累计压入数），代价写进模块头注释 | `lumen/tests/stdlib_queue.rs`；`std/examples/expected/queue_demo.out`（三档逐字节）；`docs/std.md` §2.15 |
| 嵌套容器固化 | **已合并**。`Stack<Stack<int>>` 从「实测可用、未固化」升级为回归用例（`stdlib_stack.rs` 追加，既有断言未动） | 同上 |
| S41 遗留三处 | **已合并**。① `fetch_add 需要 int，实际 <类型名>`（原解释档打印值、原生档「期望整数」）；② `不可调用：<类型名>`（原解释档 `不可调用：1`、原生档「调用了一个不是函数的值」）；③ 解释档 `Value::Func` 词表「函数」→「闭包」。三档 stderr 逐字节一致（原生档需 `LUMEN_NO_CHECK=1` 才走到运行时分支） | `lumen/tests/msg_parity_s41.rs`（4 形状三档对拍）；`lumen/src/rt.rs`（新增 `lm_fatal_builtin_type`）、`lumen/src/interp.rs`、`selfhost/rt.c`（`sync_rt.py` 生成） |
| G4 设计增量 | **已合并（仅设计，零代码）**。四条判定：同名普通/泛型函数**禁止共存**、定义层报新码 `E3026`（不做调用点消歧）；实例名撞名拆 `E3027`；类型擦除本轮不做且下一步不排期（会动 ABI 地基）；给出分步顺序 `E3026 → E3027 → 推断二期 → spawn 泛型原型` 与五路 15 条可抄进测试的断言 | `docs/design/generics.md` §10（193 行纯追加） |
| 新（发现·环境） | **本机 `lumen/target` 工件会陈旧/复活**：`cargo build` 报 Finished 但生成的二进制仍是旧文案；`cargo clean` / `rm -rf target` 反复 `Device or resource busy`；把 target 移走后新建又出现同样陈旧工件。**解法**：验收一律用独立 `CARGO_TARGET_DIR`（本轮 `.work/dbgtgt`）构建，再把正确工件 `cp -f` 覆盖回 `lumen/target/debug/lumen`（`selfhost/bootstrap.sh` 与 `verify.sh` FAST 档都走这个路径）。早先两次「假红」（`stdlib_queue`、`msg_parity_s41`）即由此产生 | `.work/w20-test3.log`（换正确工件后 328/0/4）；`dev/ORG.md` 新红线 |

## 排队（Wave 20 收盘重排，2027-01-01 → 下一轮开工先看这里）

| # | 工作包 | 阻塞/风险 | 状态 |
|---|---|---|---|
| G4-a | **`E3026` 落地：同名普通函数与泛型原型禁止共存**——定义层直接拒绝，按 §10.2 顺序先做这一步（不动调用点消歧）。验收：同名共存报 `E3026`、不同名的普通/泛型混用不受影响、既有 328 用例零回归 | 动 `checker.rs` 声明收集（面小），但要与 `mono.rs` 的原型表口径对齐 | 排队（**次日首选 #1**） |
| G2-infer-3 | **期望类型通道二期**：把 `want` 从「标注局部」扩到 `return` 表达式与赋值右侧（`function f(): Stack<int> return st_new() end`）。注意别把「真推不出」变成猜 | `mono.rs::process_stat` 的 Return/Assign 分支；需补四档 + check 用例 | 排队（**次日首选 #2**） |
| std-queue-ring | **环形队列**：`std/queue` 改环形复用（head 回绕、缓冲=当前在队数），并把跨模块 / `extern` 结构体字段表纳入 mono 推断查表 | 环形要在值语义下验证标量字段不回写的行为边界；字段表要摸 `mono.rs` 的模块解析 | 排队（中） |
| E3027 | **实例名撞名拆码**：把 `E3023` / `E3025` 只留推断失败与上限，撞名独立成 `E3027`（§10.2 第二步） | 动 `mono.rs` + 既有负向用例的错误码断言 | 排队（中） |
| P1-D1 | 调试打印仍出实例名（`Box__int {value = 5}`）；`run` 兜底路径「不是泛型结构体」文案精度不如 check/build | 小口径 | 排队（低） |
| E3005-msg | `checker.rs:1518` 的 `E3005「f 不是函数」` 与本轮 S41 的 `不可调用：<类型名>` 口径不统一（静态层未收） | 动 `checker.rs` 文案，需与既有负向用例断言对齐 | 排队（低） |
| S18b / S10 | 跨平台发行清单、Windows FFI | 无 macOS / Windows 机器 | 排队（低） |

### Wave-20 次日首选（下一轮开工直接照这个排）

1. **`E3026` 落地**——今天只交了设计增量（零代码），「同名普通函数与泛型原型共存」现在仍是静默现状；
   §10.2 已经把判定和分步顺序写死，明天照第一步实现即可，验收用例现成（§10.1 的五路 15 条断言）。
2. **期望类型通道二期**——今天只通了「标注局部」，`return st_new()` / 赋值右侧仍是 `E3023`；
   这是今天新量出来的**用户可见残留缺口**，且 `want` 形参已经串好，只剩两个表达式位置接上。
3. **环形队列 + 跨模块字段表**——`std/queue` 的非环形代价今天如实登记进头注释与文档，明天若能改环形
   就顺手把 `Stack<Stack<int>>` 那类「实测可用但没固化」的口子一起收敛。

## 排队（Wave 19 收盘重排，2026-12-31；历史，已被上方 Wave-20 重排取代）

| # | 工作包 | 阻塞/风险 | 状态 |
|---|---|---|---|
| G2-infer-2 | **泛型实参推断二期**：把 `infer_exp` 的实参推断从「字面量 / 变量」扩到**字段访问与下标表达式**（`get(b.value)`、`get(fs[0])`），并把零参泛型构造器改成**预期类型驱动**（`local s: Stack<int> = st_new()` 用注解反推 T，mono 侧接一个 expected 通道） | 动 `mono.rs` + `checker.rs`（返回类型回填已在那里，改动面可控）；注意别把「真推不出」变成猜 | 排队（**次日首选 #1**） |
| std-geo | **第二个泛型容器 + 嵌套固化**：`std/queue.lm`（`Queue<T>`，head/tail 双下标环形，值语义同 stack），并把 `Stack<Stack<int>>` 的实测固化成回归用例 | 只新增 `.lm` 与测试，不碰 `lumen/src`；必须先确认环形复用的边界（pop 后 head 推进）在值拷贝下不回写 | 排队（**次日首选 #2**） |
| G4-a | **G4 第一步：同名普通函数与泛型函数共存**（或先做类型擦除设计增量） | 动 `mono.rs`+`checker.rs` 名字解析；需先出设计增量，不能边写边改口径 | 排队（中） |
| S41 遗留 | 三处口径：`rt.rs` 被调闭包仍说「不是函数的值」；`fetch_add` 原生/解释文案形状不一致；解释档 `Value::Func` 词表仍留「函数」 | `rt.rs` 一开就要 `sync_rt.py` + `selfhost/rt.c` + 严格 gcc + 三轮整链编译，单开一个包 | 排队（低） |
| P1-D1 | 调试打印仍出实例名（`Box__int {value = 5}`）；`run` 兜底路径「不是泛型结构体」文案精度不如 check/build | 小口径，随 G2-infer-2 同人带 | 排队（低） |
| S18b / S10 | 跨平台发行清单、Windows FFI | 无 macOS / Windows 机器 | 排队（低） |

### Wave-19 次日首选（下一轮开工直接照这个排）

1. **G2-infer-2：泛型实参推断二期**——今天把「字面量 / 变量」通了，字段与下标表达式还是
   `E3023`（`get(b.value)` 实测仍挂），零参构造器还在靠 `sample: T` 形参绕。这两条是**今天新量出来的**
   用户可见缺口，且都在已经改顺手的那两个文件里，明天首选。
2. **std/queue + 嵌套回归固化**——`std/stack` 已经把「泛型容器怎么写」的口径立起来了（值语义、
   错误槽、黄金输出、三档对拍），照抄一遍就是第二个容器；顺手把今天实测可用但没进回归的
   `Stack<Stack<int>>` 固化成用例，别让能力在文档里裸奔。
3. **G4 第一步（设计增量优先）**——泛型的最后一块硬骨头（同名普通/泛型共存、类型擦除）。明天
   先交设计增量与判定口径，不直接写码，免得又出现「改完发现档间不一致」。

## 排队（Wave 18 收盘重排，2026-12-30 ；历史，已被上方 Wave-19 重排取代）

| # | 工作包 | 阻塞/风险 | 状态 |
|---|---|---|---|
| G2-infer | **推断缺口收口**：① `infer_exp` 给 `Neg(Int)` 补 `int`（消掉 `sq_take(xs, -2)` 的 E3023）；② 泛型函数实参为泛型结构体字面量 / 未标注局部变量时推不出类型实参（`get(Box<int>{…})`、`local a = Box<int>{…}; get(a)`）——两处同在 `mono.rs::infer_exp`，一次修、带用例 | 单文件为主（`mono.rs`，可能 `checker.rs` 取局部标注），与 G4 抢同域；改动面小、用户可见 | 排队（**次日首选 #1**） |
| S3c2-fix1 | **闭包 env 槽名与 helper 形参冲突**（矩阵 §9 第一条切法）：闭包捕获变量名 `a` 与 codegen helper 形参同名 → 生成 C 代码里 shadow，4 条档间不一致里的 2 条（S5/S7）由此而来。修法：env 槽命名加不可冲突前缀或按序号命名 | 动 `codegen.rs`（可能 `interp.rs`），验收用矩阵里那 2 条形状 + `--legacy` 对拍 | 排队（**次日首选 #2**） |
| S3c2-fix2 | **返回结构体局部类型未推断**（矩阵 §9 第二条）：闭包经函数返回的结构体传到调用方后成员调用未识别，原生档走 `lm_fatal("无法识别的成员调用 f")`，解释档能跑 | 与 G2-infer 同域（都是静态类型推断缺口），可能合并成一个包 | 排队（**次日首选 #3**） |
| G4 | 泛型第四步：类型擦除 / 共享实体、`spawn` 泛型原型、同名普通/泛型函数共存、嵌套实参深层形状 | 改动面大，需先出设计增量 | 排队（中） |
| P1-D1/D2/D3 | 调试打印仍出实例名（`Box__int {value = 5}`）；`run` 兜底路径「不是泛型结构体」文案精度不如 check/build；泛型函数返回嵌套泛型结构体后对局部再取字段被拒 E3006（无静默错） | 小口径，随 G4 或 G2-infer 同人带 | 排队（低） |
| S41 遗留 | 三处口径：`rt.rs` 被调闭包仍说「不是函数的值」；`fetch_add` 原生/解释两侧文案形状不一致；解释档 `Value::Func` 词表仍留「函数」 | 动 `rt.rs` + `interp.rs`，`rt.rs` 一开就要 `sync_rt.py` + `selfhost/rt.c` + 严格 gcc + 三轮整链编译 | 排队（低） |
| S18b | 跨平台发行清单仍只有静态口径 | 无 macOS/Windows 机器 | 排队（低） |
| S10 | Windows FFI（`extern` 到 `kernel32`） | 无 Windows 机器 | 排队（低） |

### Wave-18 次日首选（历史，已于 Wave-19 全部执行）

1. **G2 推断缺口收口**——这是本轮自己撞出来的坑，而且用户**直接踩得到**：`sq_take(xs, -2)` 报 E3023、
   `get(Box<int>{…})` 报 E3023。两处都在 `mono.rs::infer_exp`，一次修完带用例，顺便把 README 里
   那条「已知限制」删掉。
2. **S3c2 第一刀：env 槽名冲突**——矩阵 14 条里 2 条档间不一致由它引起，改 C 标识符命名即可，
   验收判据现成（矩阵里 S5/S7 两条形状 + 四档对拍）。
3. **S3c2 第二刀：返回结构体的成员调用**——与第 1 条同域，可以合成一个包或紧接其后做。

## 排队（Wave 17 收盘重排，2026-12-29；历史，已被上方 Wave-18 重排取代）

| # | 工作包 | 阻塞/风险 | 状态 |
|---|---|---|---|
| G3 | **泛型结构体实例化**（S9 第三步）：`type Box<T> = struct value: T end` 按实例生成 `lm_stdesc` 并登记 `owned_structs`，`Box<int>{…}` 字面量与标注可用 | `mono.rs` 的 σ 替换机制已在 G2 跑通，G3 主要是描述符生成 + 字面量守卫放开；与"实例名泄漏"同域 | 排队（**次日首选 #1**） |
| E3024-msg | **实例名不许泄漏进用户报错**：`add1("s")` 现在报 `函数 add1__string: 算术运算需要数值`，应回显 `add1<string>` 或 `add1<T>` | 只动报错文案来源（mono/checker），小口径 | 排队（**次日首选 #2**，可与 G3 同人） |
| S3c2 | **闭包跨边界封送**：设计文档 `docs/design/closure-marshalling.md` 已有 10 形状实测，S39 是第一刀；剩余形状（进容器/进 map/跨函数返回后捕获）清单还没切 | 改动面大，先切清单再派 | 排队（**次日首选 #3**） |
| S41 遗留 | 三处口径没动：`rt.rs` 被调闭包仍说「不是函数的值」；`fetch_add` 原生/解释两侧文案形状不一致；解释档 `Value::Func` 词表仍留「函数」 | 只动 `rt.rs` + `interp.rs` | 排队（低） |
| S18b | 跨平台发行清单仍只有静态口径 | 无 macOS/Windows 机器 | 排队（低） |
| S10 | Windows FFI（`extern` 到 `kernel32`） | 无 Windows 机器 | 排队（低） |

### Wave-17 次日首选（下一轮开工直接照这个排）

1. **G3 泛型结构体**——G2 的单态化管线已经把 σ 替换、实例命名、实例层补查都做完了，G3 只剩"结构体描述符按实例生成"；
   不做 G3，泛型就永远只能用在函数上，`Box<T>` 还是个只能声明不能用的东西。
2. **实例名泄漏修复**——用户看到 `add1__string` 是 mangle 的内部细节，报错应该说人话；小口径，随 G3 同人带。
3. **S3c2 剩余形状清单**——先切清单（哪些形状解释档能跑而原生档不能），再派代码。

## 排队（Wave 16 收盘重排，2026-12-28；历史，已被上方 Wave-17 重排取代）

| # | 工作包 | 阻塞/风险 | 状态 |
|---|---|---|---|
| G2 | **泛型函数单态化**（S9 第二步）：按调用点实参类型克隆函数体、mangle 实例化名，原生 + 解释两档；入口已写在 `docs/design/generics.md`「G1 落地记录」 | 要动 `codegen.rs` + `interp.rs` + `checker.rs`，且 `Type::Named("T")` 占位必须在 G2 换成真类型变量表示；一整轮的活 | 排队（**次日首选 #1**） |
| S3c2 | **闭包跨边界封送**：设计文档已有 10 形状实测，S39 是第一刀；剩余形状（闭包进容器/进 map/跨函数返回后捕获） | 改动面大，需先切剩余形状清单 | 排队（有设计，**次日首选 #2**） |
| S43 | **`.notdef` 断言抗漂移**：现在 bbox 区间 ±2–3px，换机器/字体版本会假红；改成"tofu 长宽比 + 与真字宽度的相对关系" | 只动 `tests/gui_xft_fallback.rs`，小口径，SYS 顺手带 | 排队（低，**次日首选 #3** 可并入） |
| S41 遗留 | 三处口径没动：`rt.rs` 被调闭包仍说「不是函数的值」；`fetch_add` 原生/解释两侧文案形状不一致；解释档 `Value::Func` 词表仍留「函数」 | 只动 `rt.rs` + `interp.rs`，与 G2 抢 `interp.rs` | 排队（低） |
| S18b | 跨平台发行清单仍只有静态口径 | 无 macOS/Windows 机器 | 排队（低） |
| S10 | Windows FFI（`extern` 到 `kernel32`） | 无 Windows 机器 | 排队（低） |

### Wave-16 次日首选（下一轮开工直接照这个排）

1. **G2 泛型函数单态化**——G1 已经把"认得出、拒绝得清楚"做完了，再不动 G2，泛型就永远是死代码；入口、mangle 方案、`Type` 表示三处都在设计文档里写好了。
2. **S3c2 剩余形状**——S39 修完之后，闭包封送的下一批形状（进容器/进 map/返回后捕获）还没切清单，先切清单再派。
3. **S43 `.notdef` 断言抗漂移**——纯测试健壮性，SYS 顺手带，别让它变成下一台机器上的假红。

## 排队（Wave 15 收盘重排，2026-12-27 → v0.18.0；历史，已被上方 Wave-16 重排取代）

> **Wave-15 关账**：S39（结构体字段闭包调用不通）已合并，四档逐字节一致；S40（LSP 字段 range 越界）已合并；
> `std/cli` 已入库；`fmt-check.sh` 负向自测扩到三条（不规范文件判红、空文件判绿）。

| # | 工作包 | 阻塞/风险 | 状态 |
|---|---|---|---|
| S41 | **闭包类型名与静态文案口径**：native 侧没有独立闭包 tag（`T_FN` 一律报「函数」，解释档报「闭包」）；checker 静态层文案（如 `push` 的 `E3003`）空格与运行时不一致 | 要动 `rt.rs` + `checker.rs`；`rt.rs` 今日腾空，`checker.rs` 也腾空（P1 已合），但一开 `rt.rs` 就要 `sync_rt.py` + `selfhost/rt.c` + 严格 gcc + bootstrap 三次整链编译 | 排队（**次日首选 #1**） |
| M6b 尾巴 | **后备字体家族不吃 `LUMEN_GUI_FONT`**；后备也缺时的 `.notdef` 形态未断言 | 独占 `rt.rs`，与 S41 抢；验证依赖 Xvfb + 宽度探针（技术路线已有：`gui_xft_size.rs`） | 排队（**次日首选 #2**，与 S41 并列或同人带） |
| S9 G1 | **泛型第一步骨架**：设计文档已交（`docs/design/generics.md`，单态化路线 G1–G4），G1 只动 `parser.rs`/`ast.rs`/`checker.rs` 骨架、不产生代码 | 抢 `checker.rs`；一格要连着 G2 才有用户可见价值，单开 G1 当日只能交付"骨架 + 编译期拒绝旧写法" | 排队（**次日首选 #3**） |
| S42 | **`gui_xft_size` 截图竞态**：被测程序 3 秒后 `gclose`，`import -window` 抢不到窗口会挂死（Wave-15 验收时并发跑真挂 12 分钟） | 只动 `lumen/tests/gui_xft_size.rs`（加重试或让被测程序活到截图完成），零产品代码风险 | 排队（低，SYS 可带） |
| S3c2 | **闭包跨边界封送**：设计文档已交（`docs/design/closure-marshalling.md`，10 形状实测）；S39 是该文档抓出的第一条实测缺陷，已修 | 改动面大，需再切 S39 之后的剩余形状（闭包进容器/跨函数/进 map） | 排队（有设计） |
| S18b | 跨平台发行清单仍只有静态口径 | 无 macOS/Windows 机器 | 排队（低） |
| S10 | Windows FFI（`extern` 到 `kernel32`） | 无 Windows 机器 | 排队（低） |

### Wave-15 次日首选（2026-12-28 开工直接照这个排）

1. **S41（闭包类型名 / 静态文案口径）**——`rt.rs` 今天彻底腾空（Wave-14 的 S37、Wave-15 没派 `rt.rs`），
   这是唯一一条"改了立刻能在 `ord(f)/push` 报错里看见"的口径债；独占 `rt.rs`，顺带把 `sync_rt.py` 与严格 gcc 口径一起过。
2. **M6b 尾巴**——同样吃 `rt.rs`，若当日人手够就与 S41 串行给同一位程序员（同一文件两包 = 一人两提交），
   别再让它在队列里躺第五轮；验证用 `gui_xft_size.rs` 的宽度探针套路。
3. **S9 G1 骨架**——`checker.rs` 今日已腾空，按设计文档只落骨架（AST 类型参数 + 解析 + 检查期拒绝），
   产出"能解析但暂不支持"的可判定验收，不许半途铺 codegen。
4. **S42（GUI 截图竞态）**——纯测试健壮性，SYS 顺手带；验收标准是"并行跑 3 路 `cargo test` 不再挂"。
5. **S3c2 剩余形状 / S18b / S10**——前两个要有设计增量，后两个仍无对应机器。

> **Wave-15 收盘时对"抢文件"的结论**：`rt.rs` 与 `checker.rs` **同时腾空**（Wave-14 的 `rt.rs` 债已清，
> Wave-15 的 P1 又把 `checker.rs` 改完还了），明天真正的硬瓶颈只剩 `rt.rs`（S41 + M6b 尾巴）。
> `lsp.rs` / `fmt.rs` / `std/**` / `docs/**` / `lumen/tests/**` 依旧零交集，想多开人就从这些面切。


| # | 工作包 | 阻塞/风险 | 状态 |
|---|---|---|---|
| S39 | **结构体字段里的闭包调用不通**（今日由 S3c2 设计文档实测发现）：`b.f(...)` 在解释档被路由成方法调用（`E3014 Box 没有方法 f`），`--legacy`/fast 侧 `gen_call` 把 `Exp::Field` 排除在闭包兜底之外，运行时**静默不调用**（无输出、rc=0）。三档行为还各不相同 | 要同时动 `checker.rs`（`check_method` 优先于 Fn 兜底）+ `codegen.rs`（`gen_call` 的 Field 分支）+ 可能 `interp.rs`；**独占多文件，一轮只能一个包** | 排队（Wave-14 次日首选 #2） |
| S40 | **LSP 大纲字段 `range` 越界一行**：`documentSymbol` 里结构体字段的 `range` 会扫到下一个兄弟字段行（`selectionRange` 正确） | 只动 `lsp_index.rs` 的 `build_outline`；小口径，可与别人并行 | 排队（低） |
| S41 | **闭包类型名与静态文案口径**：native 侧没有独立闭包 tag（`T_FN` 一律报「函数」，解释档报「闭包」）；checker 静态层文案（如 `push` 的 `E3003`）空格与运行时不一致 | 要动 `rt.rs`（加 tag 或按来源判）+ `checker.rs`；抢 `rt.rs` | 排队（低） |
| S9 | **泛型**：设计文档已交（`docs/design/generics.md`，单态化路线，G1 骨架→G2 函数单态化→G3 泛型结构体→G4 自举前端同步） | 第一步 G1 只动 parser/ast/checker 骨架，不产生代码；第二步起要动 `codegen.rs` + `selfhost/**`，会挤占一整轮 | 排队（有设计，待排期） |
| S3c2 | **闭包跨边界封送**：设计文档已交（`docs/design/closure-marshalling.md`，含 10 形状实测）；S39 是其中一条实测缺陷，先修 S39 再谈整体封送 | 改动面大 | 排队（有设计） |
| S18b | 跨平台发行清单仍只有静态口径 | 无 macOS/Windows 机器 | 排队（低） |
| S10 | Windows FFI（`extern` 到 `kernel32`） | 无 Windows 机器 | 排队（低） |

### Wave-14 次日首选（2026-12-27 开工直接照这个排）

1. **M6b 尾巴（独占 `rt.rs`）**——后备字体家族固定 `sans-serif:lang=zh-cn` 不吃 `LUMEN_GUI_FONT`；
   后备也缺时的 `.notdef` 形态未断言。这条从 Wave-12 挂到现在，`rt.rs` 今天是空的（S37 已落地），**正该它上**。
2. **S39（闭包字段调用不通）**——今日实测确认的真缺陷，三档行为不一致，用户能直接踩到。
   独占 `checker.rs` + `codegen.rs`（+ 可能 `interp.rs`），与 M6b 的 `rt.rs` 不重叠，可与第 1 条**同轮并行**。
3. **S41（闭包类型名 / 静态文案口径）**——要动 `rt.rs`，与第 1 条抢，排在第 1 条之后或同轮由同一位程序员带上。
4. **S9 G1 骨架（泛型第一步）**——按设计文档只动 `parser.rs`/`ast.rs`/`checker.rs` 的骨架，产不出可运行特性，
   但解锁后续两步；若当日人手够可平行开一包（前提是不与 S39 抢 `checker.rs`——抢，所以只能排在 S39 之后）。
5. **S40（LSP 字段 range 收窄）**——`lsp_index.rs` 零交集，随时可开，价值低。

> **Wave-14 收盘时对"抢文件"的结论**：`rt.rs` 今天腾空了（S37 已落地），明天瓶颈转移到
> **`checker.rs` + `codegen.rs`**（S39 要，S9 G1 也要）。`lsp.rs` / `fmt.rs` / `std/**` / `docs/**` 依旧零交集，
> 想多开人就从这些面切。

## 排队（Wave 13 收盘重排，2026-12-25 → v0.16.0；下次开工先看这里与下方「Wave-13 次日首选」）

| # | 工作包 | 阻塞/风险 | 状态 |
|---|---|---|---|
| S28 | **运行时错误带源位置**（编译三档 + 解释档统一 `[文件:行]`） | 已合并（Wave-10 P1）＋ Wave-11 P1 补齐 `lumen run` 的 JIT 出口（除零/取模零带位置、文案三档统一、越界旧文案收敛），v0.14.0。**遗留**：JIT `__oob`/`oom` 出口当前端到端不可达、只对齐了文案 | 已合并 |
| S22 | **结构体数组回归覆盖**：传参共享缓冲的空数组、多层嵌套空结构体数组、`--legacy` 关闭紧凑布局 | 已合并（Wave-11 P3，`lumen/tests/structarr_more.rs` 新增 3 形状：空表传参 push 回读、两层嵌套空表、legacy 混排字段），v0.14.0；同批加了 `safe_bounds.rs`（`--safe` 8 形状） | 已合并 |
| S24 | **闭包 env 句柄末使用点分析**：把「绑定名后按名调用」的 env 也回收（现在只回收 IIFE 窄情形，绑定闭包仍是 `8×槽数`/次创建泄漏） | 已合并（Wave-10 P2，v0.13.0，块边界回收）；遗留：内层被捕获 env 不连带释放、逃逸形状不覆盖 | 已合并 |
| S26 | **LSP `[deps]` 传递依赖根**：v0.12.0 只做了单级依赖根解析（S21c），`loader::resolve_import` 侧的 `resolved_deps_transitive` BFS 未在 LSP 复制 | 已合并（Wave-10 P3，v0.13.0，含 `textDocument/references`） | 已合并 |
| S27 | **自举编译器报错接入行号**：v0.12.0 让未知函数/方法响亮报错，但只能给文件名+名字 | 已合并（Wave-11 P2，`Node` 末尾加 `ln: int`，两类报错变 `（file:line）`，`selfhost/check-errors.sh` 当闸门），v0.14.0。**遗留**：只接行号未接列号；其他报错路径仍是文件名级 | 已合并 |
| S29 | **借用读让越界行号三档不一致**：`local p = ps[i]` 后读 `p.x`，fast 报使用行、legacy/interp 报绑定点 | 已合并（Wave-12 P2，`strefs` 记绑定行号，三档统一绑定点；`lumen/tests/borrow_oob_line.rs` 覆盖空表/两层嵌套/跨函数三种形状），v0.15.0 | 已合并 |
| S30 | **字符串越界文案三档不一致**：native `字符串越界，下标 5` vs interp `字符串越界：下标 5，长度 3` | 已合并（Wave-13 P1，v0.16.0）：`s[i]` 三档统一 `字符串越界：下标 k，长度 n`、`char_at` 三档统一 `char_at 越界：下标 k，长度 n`，均带 `[文件:行]`、退出码 1；audit 确认 `substr` 是夹紧语义、反区间返回空串，不进这条文案；`selfhost/rt.c` 经 `sync_rt.py` 重生成，固定点不变 | 已合并 |
| S34 | **`lumen fmt` 把 `elseif` / `else` 缩进搞坏**：格式化后 `elseif` 比 `if` 深一级、分支体与 `elseif` 同层 | 已合并（Wave-13 P2，v0.16.0）：`scan()` 加行首关键字分类（`End` / `Alt`），`elseif`/`else` 与 `if` 同层且不改变深度；`lumen/tests/fmt_else_indent.rs` 4 用例（规范不变 / 写乱归一 / 幂等 / 三层嵌套），每条显式断言解析成功防假幂等；顺带把 `std/`+`examples/`+`apps/` 62 个文件全部重排，闸门 0/62 | 已合并 |
| S35 | **`std/json` 只会写不会读**：模块头自己写着"只做序列化，不做解析"，`std/http` 拿回的响应体没法取值 | 已合并（Wave-13 P3，v0.16.0）：10 个解析侧 API（valid/error/type/get_raw/get_string\|int\|float\|bool/len/keys），路径 `a.b[2].c`，显式栈迭代（递归下降在 debug 解释档约 90 层就栈溢出）、嵌套上限 200、重复键后者覆盖、转义含代理对；既有 9 个序列化函数一行未改。**遗留**：无通用对象模型、无迭代器 | 已合并 |
| S31 | **`--safe` 对「绑定后从未读取」的借用读不发检查**：`local p = ps[i]` 且 `p` 全程未读时 fast 静默跳过（无解引用、无 UB） | **Wave-12 总管裁定：不是缺陷，是死代码消除的正确行为，不改代码。** 理由：没有解引用就没有越界访问，`--safe` 的承诺是"不产生内存不安全访问"而不是"每个下标表达式都报错"；真要为死表达式发检查，代价是每次借用读一次分支，买不到安全。口径记在本行与 `dev/reviews/2026-12-24-wave12.md`；`--safe` 只承诺「不产生内存不安全访问」。本行关账 | 已裁定（不改） |
| S4 | `lmtypes.h`：跨模块共享 `lm_stdesc` 声明 | **Wave-14 关账：前提不成立，不是缺陷。** 2026-12-26 实测：① Lumen 语言没有 `extern` 结构体声明、也没有取地址 `&`（`&s` 报 `E1005 非法字符`），规格里那个场景在语言层不存在；② 结构体重复声明被 `Program::merge` 响亮拒绝并指出两个来源（`重复定义类型 \`S\`（已在 a.lm 定义）`）；③ 两模块工程只改 `a.lm` 字段顺序、不改 `b.lm`，重编后仍正确（两侧共享同一份 AST，本来就不存在"手改两处"）。证据：`dev/waves/2026-12-26.md` 文末「S4 结案证据」 | **已关账（不改代码）** |
| S13b | **基线累计采样** | 结论变了：S25 已证伪（零回归），基线问题的真因是"记基线时的机器负载"，已由 Wave-10 SYS 的机器状态指纹接手；本行不再单独追 | 并入 SYS |
| S18b | 跨平台发行清单仍只有静态口径；`gh release upload` 已在 v0.9.0 真联网实测通过 | 无 macOS/Windows 机器 | 排队（低） |
| S3c2 | **闭包跨边界封送**：`Value::Closure` ↔ `lm_fnobj`、闭包进容器/跨函数传递（env 回收部分已由 S24 接手） | 需要边界装箱设计，改动面大 | 排队 |
| S9 | 泛型（`function map<T>` 或类型参数结构体） | 改动面最大，先出设计文档 | 排队 |
| S10 | Windows FFI（`extern` 到 `kernel32`） | 无 Windows 机器，只能出代码 + CI matrix | 排队 |
| M6b | Xft 细粒度：字号 / 字体家族 / 缺字回退 | 已合并（Wave-12 P1，v0.15.0）：`size` 为真实像素（8..96，`<=0`→14）、`LUMEN_GUI_FONT` 家族覆盖、`XftCharExists` 缺字换 CJK 后备、8 档 LRU 字体缓存、宽度与绘制同源；顺带把 `std/widgets.lm` 两处旧二值字号调用点迁到真实像素（复审实测 8px 回归）并补像素断言。**遗留**：后备家族固定 `sans-serif:lang=zh-cn` 不吃 env；后备也缺时的 `.notdef` 形态未断言；彩色 emoji 字形仍不支持 | 已合并 |

| S32 | **`std/string` 按码点的 UTF-8 API**：中文界面里按字节 `substr` 会切出半个字符 | 已合并（Wave-12 P3，v0.15.0）：`utf8_len` / `utf8_valid`（五类非法序列）/ `char_substr` / `truncate_chars` / `split_lines` / `replace_all`，既有字节函数一行未改，`docs/std.md` 有选型表 | 已合并 |

| S33 | **GUI 文本绘制逐码点查 `XftCharExists`**：长文本每次绘制按字符查覆盖表 | Wave-12 复审实测（140 汉字 + 60 ASCII × 400 次 gtext）：基线 11ms / 补丁 11ms，无可见开销，不进队列；若将来做富文本再考虑按 run 缓存覆盖位图 | 观察（不入队） |

### Wave-13 次日首选（2026-12-26 开工直接照这个排）

1. **S4（`lmtypes.h` 跨模块共享 `lm_stdesc`）**——规格已写成可判定一条（见下方），今天因为 S30 占着 `rt.rs`
   没派。**独占 `rt.rs` 才能开**，是下一轮第一包。
2. **设计文档岗（不写代码）**：`docs/design/generics.md`（S9）与 `docs/design/closure-marshalling.md`（S3c2）
   各一份。纪律不变：必须给出「影响哪些文件 / 自举固定点会不会动 / 分几步落地 / 每步的可判定验收」，否则不算交付。
   今天没派是因为三个 Rust 包已经占满 4 核（3 路构建 + SYS 的 bench 构建 + 合并验收），不是忘了。
3. **M6b 尾巴（独占 `rt.rs`，与 S4 排开）**：后备字体家族固定 `sans-serif:lang=zh-cn` 不吃 `LUMEN_GUI_FONT`；
   后备也缺时的 `.notdef` 形态未断言。第 2 顺位，因为要动 `rt.rs`。
4. **S18b / S10**：仍无 macOS / Windows 机器，只能出静态清单与 CI matrix，价值低，继续排队。

> **Wave-13 收盘时对"抢文件"的结论**：`rt.rs` 依旧是唯一硬瓶颈（S4、M6b 尾巴都要它），一轮只能一个包占；
> 想多开人，只能从 `lsp.rs` / `fmt.rs` / `std/**` / 测试网 / 设计文档这些零交集面切。今天 `fmt.rs` 与 `std/json.lm`
> 就是这么切出来的两个包——**fmt 闸门上线后，`fmt.rs` 面的活儿会越来越多**（`else if` 连写缩进、结构体字面量空格
> 等既有规则与仓库写法还不完全一致）。

> **Wave-12 收盘时对"抢文件"的结论**：`rt.rs` 仍是唯一瓶颈（S30、S4、M6b 遗留都要它），
> 后续每轮最多只能让一个包占 `rt.rs`；想把程序员人数拉起来，只能从 `lsp.rs` / `fmt.rs` / `std/**` / 测试网 / 设计文档这些零交集面切。

### S4 可判定规格（Wave-12 总管补写，下次直接照这个派）

**现象**：`lm_stdesc`（结构体描述符）在运行时头里由各编译单元各自声明；模块 A 定义的结构体，模块 B 里
`extern` 声明必须与 A 的定义字段顺序/类型逐一相同，改字段就要手改两处，改漏一处是**静默内存错读**。

**可判定验收**：
1. 造一个两模块工程：`a.lm` 定义结构体 `S = struct x: int, y: int`，`b.lm` 通过 `extern` 使用 `S` 的布局
   （例如拿 `&s` 传给一个按字段偏移读的函数）。**只改 `a.lm` 的字段顺序**（`y` 与 `x` 互换）而**不改 `b.lm`**，
   编译必须**响亮报错**并指出两个来源（`a.lm:行` 与 `b.lm:行`），不许编出一个会错读的二进制。
2. 同一份两模块工程，两边一致时编译通过、运行结果正确（三档一致）。
3. `lmtypes.h` 侧只保留一份 `lm_stdesc` 声明（单源），`rt.rs` 与 `selfhost/rt.c` 同步一致；
   `./selfhost/bootstrap.sh` 固定点保持 C1==C2。
4. 回归：`structarr_more.rs`、`safe_bounds.rs`、`legacy` 对拍全绿。

### Wave-11 次日首选（已于 2026-12-24 执行完毕，留档）

1. **M6b（Xft 细粒度）**——今天最抵的一条用户可见改进：字号只有 14/19 px 两档、字体家族写死
   `Noto Sans CJK SC` → `sans-serif`、缺字不补字形。要动 `rt.rs` + 内建签名（`std/gui.lm`），
   验证靠 `dev/verify-framework.sh`（Xvfb 起窗截图）。**独占 `rt.rs` 才能开这一包**，别再让别的包抢它。
2. **S4（`lmtypes.h` 跨模块共享 `lm_stdesc`）**——今天没派是因为规格含糊（"共享声明"没写清要解决哪个具体现象）。
   下次开工前总管先把规格写成可判定的一条（例如"模块 A 定义的 `lm_stdesc` 在模块 B 的 `extern` 声明与 A 的定义必须同源，
   改字段不再需要手改两处"），再派。动 `rt.rs`，与 M6b 排开。
3. **S29 + S30**（借用读行号、字符串越界文案）——小口径收尾，可与上面两包并行（S29 动 `codegen.rs`、
   S30 动 `rt.rs`/`interp.rs`，注意 S30 与 M6b 抢 `rt.rs`）。
4. **S3c2（闭包跨边界封送）与 S9（泛型）**：都要先出设计文档，别直接派代码。

> Wave-9 落地：M5（跨模块未初始化结构体局部变量，三档 + 解释档零值）、M6（GUI 文本 Xft 中文，含回退）、S6（单 TU 接入 manifest 同口径 + 顺带修 `--emit-c` 头文件路径）、S21c（LSP 接 `[deps]` 根）、**自举内建表 65/65 对齐 + 未知名字响亮报错 + bootstrap 框架冒烟闸门**（v0.11.0 漏项，本轮补）。S17 / S21b / S3c2（收窄）/ S15 / S3c（主体）/ S21（收窄版）/ S12 / S14 / S16 / S18（主体）/ S19 / S20 / S11 / S7 / S3b（阶段二）/ S13（口径主体）/ S1 / S2 / S5 / S8 均已完成，别再重提。

## 已完成

- Wave 17（v0.20.0）：**泛型函数第一次能跑，工具不再改坏源码** —— 泛型函数单态化（S9 G2：新增 `lumen/src/mono.rs`，按实参类型推断 σ、克隆函数体、mangle 实例名，三档逐字节一致；多类型参数 / `T[]` 形参 / 泛型调泛型可用；`E3023` 推断失败与超限、`E3024` 显式类型实参，泛型结构体仍 `E3022`）；`lumen fmt` 不再把 `function id<T>(x: T): T` 改写成 `id < T > (…)`（`fmt-check.sh` 加第 4 条负向自测：泛型样本格式化后必须仍能 build）；新增 `std/date` 16 个导出（UTC、纯整数、负毫秒正确、双档一致）；`.notdef` 断言改相对口径（S43）；护栏因换宿主（Intel 6986P-C → AMD EPYC 9Y24）先做同机 A/B（九内核 ±3% 内）证明零回归再重录。验收：`cargo test` **287 passed / 0 failed / 3 ignored**、bootstrap 固定点 195,190 字节 C1==C2、verify 21/21 双档、fastcmp 56 一致 / 7 跳过 / 0 问题、fmt-check 66 文件 + 4 条自测、九内核护栏全绿。

- Wave 15（v0.18.0）：**同一份程序，四条路给出同一个结果** —— 结构体字段里的闭包调用三档不一致修掉（S39）：`checker.rs` 在方法派发前先判字段类型、字段是 `fn(..) -> ..` 时复用既有闭包签名检查（抽 `check_fn_sig`），`codegen.rs` 对闭包字段取字段值后统一走 `lm_call_fn`（fast 与 `--legacy` 共用），**认不出的成员调用不再静默 `Vvoid()` 而是运行期明确报错**；`run` / `build` / `--legacy` / `--interpret` 四档逐字节一致，新回归网 `struct_field_closure.rs` 8 形状；LSP 字段 `range` 越界一行修掉（S40，`lsp_index.rs` 括号深度感知扫描，多行字段与末字段不越界，新增 4 用例、既有 4 用例原样保留）；新增 `std/cli` 命令行解析（`parse/has_flag/flag_value/positionals`，示例 + `docs/std.md` §2.11 + `stdlib_cli.rs` 12 形状双档对拍）；`scripts/fmt-check.sh` 负向自测扩到三条（不规范文件判红、0 字节空文件判绿，正向 62→64 文件一字未改）；官网 v0.18.0 版块（四档真实输出 + `std/cli` 真实签名）与 README（UI）。验收：`cargo test` **249 passed / 0 failed / 3 ignored**（基线 243，+6）、bootstrap 固定点 195,190 字节 C1==C2、verify 21/21 双档、fastcmp 55 一致 / 7 跳过 / 0 问题、fmt-check 64 文件全绿 + 3 条自测、九内核护栏全绿（max +12.5% `arr`）。
- Wave 14（v0.17.0）：**别把坏东西当好东西放行** —— `lumen fmt` 对语法/词法坏文件不再说"已是规范格式"：新增 `format_src_strict()`，错误串与 `build`/`run` 同一套（`文件:行:列: error[EXXXX]`）、stderr、exit 1、一字节不写回（S36）；内建「类型不符/取值非法」文案三档逐字节统一并带实际类型（`lm_typename()` 与 `val_kind()` 14 个类型名逐字一致，7 个内建对齐，顺带修掉解释档 `parse_int/parse_float` 无类型检查静默返回 0 的 bug，S37）；LSP 补 `documentSymbol` + `foldingRange` 并广告 capabilities（单文件视图、UTF-16 列、复用 `LineMap`，S38）；`scripts/fmt-check.sh` 加负向自测（坏文件必须判红，SYS）；设计文档 `docs/design/generics.md`（单态化路线，G1–G4）与 `docs/design/closure-marshalling.md`（10 形状实测，抓出 S39）；护栏因换宿主（8457C→6986P-C）报红，同机 A/B（v0.16.0 vs v0.17.0 九内核 −10.6%~+2.7%）证明零回归后重录基线；官网 v0.17.0 版块与 README（UI）。验收：`cargo test` 243 passed / 0 failed、bootstrap 固定点 195,190 字节 C1==C2、verify 21/21、fastcmp 55 一致 / 0 问题、框架 34 项、fmt-check 0/62、九内核全绿、`verify-all.sh` 386.904 s 全绿。

- Wave 1（v0.4.0）：`?` 运算符、fmt 行内规范化、LSP 补全/跳转、`std/` 第一批、CI 与打包、`lumen new`
- Wave 2（v0.5.0）：内建遮蔽统一、`std/` 第二批（map/set/json）、LSP rename + rangeFormatting、`[deps]` 与 manifest、性能护栏
- Wave 3（v0.6.0）：`bool[]` 三档打通（S1）、内建名单单一来源（S2，还差 codegen/jit 两处）、`[deps]` 传递性（S5）、`std/` 第三批 fs/time（S8）、零捕获闭包进 JIT（S3 阶段一）、多段编译 extern 包装去重、`verify-all.sh` 接入 guard
- Wave 4（v0.7.0）：非致命文件内建 `read_file_ok`/`write_file_ok`/`file_exists` 四档打通 + `std/fs` 真返回失败（S11）、LSP 增量同步 textDocumentSync=2 + UTF-16 换算（S7）、闭包 JIT 阶段二标量捕获进机器码（S3b）、护栏 5 子轮×3 次最小值中位数口径 + 方差标注（S13 主体）、官网交互收口、删除 `lumen/src/lib.rs.orig`
- Wave 5（v0.8.0）：内建名单真正单一来源（S12，`BuiltinSig.c_name` + `codegen`/`jit` 手抄表删除 + `rt.rs` 定义一致性断言）、LSP `textDocument/hover`（S19）、结构体数组 8 形状三档回归（S14）、`--legacy` 结构体数组空字面量 SIGSEGV 修复（S20，审查发现、总管修）、三个非致命内建错误文案三档统一（S16）、`package.sh` 五类闸门（S18 主体）、官网站内搜索 + 无障碍
- Wave 7（v0.10.0）：I/O 失败原因码 `io_error_code()` + `std/fs` 分级文案 + `read_entire` 读目录空指针修复（S17）、LSP hover 跨 import 字段链 + chan/future/shared 签名（S21b）、闭包 env 统计开关 + 16 字节头部布局 + IIFE env 即时归还（S3c2 收窄版）、`bench/guard.sh --json` + CI 护栏归档、`lumen version` 版本号单源化（总管修）+ `tests/version.rs`、IIFE 静默零改响亮中止（M2）
- Wave 6（v0.9.0）：墙钟内建 `time_ms()` + 解释档 `clock` 时钟源 + `std/time.wall_*`（S15）、闭包 JIT 阶段三单次克隆 + `CapTy::EnvPtr` 嵌套句柄调用 + 死入口剔除（S3c 主体）、LSP hover 后缀链语义 + 分层作用域（S21 收窄版）、`fastcmp.sh` 两处闸门缺陷与 7 个语法 fixture 误判修复（S18c）、CI 补 fastcmp、`package.sh --tag` 缺参防护、`lm_parfor` 线程函数改 pthread 口径修新 GCC CI 红（总管）、官网/README v0.9.0
- Wave 8（v0.11.0）：GUI 13 / 网络 8 / 系统 14 / `append_file_ok` 运行时原语三档落地、语言侧 10 个框架模块 + 3 个演示应用（`widget-gallery`/`http-lab`/`consoled`）、`dev/verify-framework.sh`、`read_entire` 读伪文件恒空修复、增量缓存纳入运行时哈希（manifest v2）
- Wave 9（v0.12.0）：跨模块未初始化结构体局部变量三档修复（M5）+ 解释档结构体零值递归补零、单 TU 路径接入 manifest 同口径缓存 + `--emit-c` 头文件路径修复（S6）、LSP import 接 `[deps]` 根（S21c）、GUI 文本 Xft 后端 + 中文渲染 + 缺失回退（M6）、**自举编译器内建表 65/65 对齐 + `Vvoid` 静默吞改为响亮报错 + bootstrap 框架内建冒烟闸门**（v0.11.0 漏项）、`selfhost/rt.c` 与 `rt.rs` 重新同步（落后 689 行）、验收链改为验收 release 产物 + `fastcmp` release 优先 + `package.sh` 版本闸门 + 护栏基线口径告警（SYS）、官网 v0.12.0 中文界面版块（UI）

- Wave 10（v0.13.0）：运行时错误带源位置三档统一 `[文件:行]`（S28）、闭包 env 按块边界回收 + 压力形状 `live=0`（S24）、LSP 传递依赖根 + `textDocument/references`（S26）、`std/sort.lm`（堆排序 + 二分）与 `std/test.lm`（断言/汇总/退码）双模块、**护栏机器状态指纹 + S25 结案为量测伪影 + 基线按 7×3 空载重录**（SYS，探针容差 30→100 附实测理由、判负载改看 loadavg）、官网 v0.13.0 版块与 README（UI）

- Wave 11（v0.14.0）：**报错都要指到行** —— `lumen run` 的 JIT 出口（整数除零/取模零）补上 `[文件:行]` 且文案三档统一（S28 遗留）、自举编译器 `lumenc` 的两类报错接调用点行号（S27，`Node` 末尾加 `ln: int` + `mk.py` 重生成）、`--safe` 8 形状边界回归网与结构体数组剩余 3 形状（P3 新增 `safe_bounds.rs`/`structarr_more.rs`，S22）、护栏 `--json` 加 `cv_pct` 与九内核方差/构建耗时基线（SYS）、`package.sh --tag` 补源码归档（SYS）、官网 v0.14.0 版块与 README（UI）；**发版现场修掉 SYS 引入的一个真 bug**：`package.sh` 源码归档检查用 `tar -tzf … | grep -q .`，`pipefail` 下被 SIGPIPE 判成 141、把好包报成空包（`72c157d` 改用 `wc -l`）——教训：**凡 `set -o pipefail` 的脚本里别拿 `grep -q` 收前端会大量输出、可能早退的管道尾**；同类写法当场扫过一遍：`selfhost/bootstrap.sh`、`selfhost/check-errors.sh`、`bench/guard.sh` 只有 `set -u` 无 `pipefail`，安全；`dev/verify-framework.sh`/`dev/verify-all.sh` 有 `pipefail` 但被 `grep -q` 收的都是几百字节的小串（`printf` 一次写完即退，不会 EPIPE），今日两轮全绿，**列为观察项不现在改**

- Wave 12（v0.15.0）：**字号是真的字号，中文不再被切碎，行号三档一致** —— GUI 文本 `size` 变真实像素（8..96 夹紧、`<=0`→14，实测 14/19/28 → 行高 19/26/38 px、宽 161/219/328 px，与直连 libXft 的 C 对照一致）、`LUMEN_GUI_FONT` 家族覆盖（输入剔除 `:,=`）、`XftCharExists` 缺字换 CJK 后备、8 档 LRU 字体缓存、宽度与绘制同源（M6b，P1）；借用读越界行号三档统一到绑定点（S29，P2，空表/两层嵌套/跨函数三形状）；`std/string` 六个按码点的 UTF-8 API 且字节 API 一行未改（S32，P3）；验收链逐步计时落 `dev/artifacts/<日期>/timings.json` + `bench/buildtime.sh` 构建耗时护栏（SYS，本机空载基线全量 11.868 s / 增量 2.543 s）；官网无障碍接线与 v0.15.0 版块（UI）。**复审抓到的真问题**：`std/widgets.lm` 两处仍喂旧二值字号 `1`，新语义下被夹到 8 px，两个自带 app 的标题栏视觉回退（宽度 92 vs 基线 218）——已当日修掉并补像素断言用例，教训：**改内建参数语义必须全仓 grep 调用点，框架验收的"非单色"断言兜不住字号错误**。**护栏再次被宿主机换掉打脏**：`arr`/`struct` 报 +207%/+305%，A/B（v0.14.0 vs v0.15.0 同机交替 5 轮）证明 v0.14.0 本身就是 27.4/22.1 ms，真因是基线录在旧机型（6759P-C → 6986P-C）+ steal 9268，按纪律空载重录基线后九内核全绿（证据 `dev/artifacts/2026-12-24/ab-v0140-vs-v0150.md`）

- Wave 13（v0.16.0）：**工具别自己添乱，标准库把话说全** —— `std/json` 补解析侧 10 个 API（路径 `a.b[2].c`、显式栈迭代规避 debug 解释档 ~90 层栈溢出、嵌套上限 200、重复键后者覆盖、转义含代理对，既有 9 个序列化函数一行未改，S35）；`lumen fmt` 修 `elseif`/`else` 缩进（`scan()` 行首关键字 `End`/`Alt` 分类，新测试 `fmt_else_indent.rs` 4 用例，S34）；`std/`+`examples/`+`apps/` 62 个手写 `.lm` 全部重排，新增 `scripts/fmt-check.sh` 进 `dev/verify-all.sh`，闸门 0/62 全绿（SYS）；字符串越界文案三档统一（`字符串越界：下标 k，长度 n` / `char_at 越界：…`，带 `[文件:行]`，S30）；护栏基线按新宿主机 8457C 同机 A/B 后重录（九内核 ±2.5% 内，零回归）；官网 v0.16.0 版块与 README（UI）

## 已否决（留档，别重提）

- **把运行时热点函数搬出 `lm_rt.h` 走外部链接**：跨 TU 后 `lm_farr_getf` 无法内联，matmul 慢 90%（v0.3.1 实测）。运行时一律 `static inline`，`rt.c` 只放全局变量。
- **给 `?` 加"自动清空错误槽"**：会让调用方读不到错误原因，Wave-1 已否决。
