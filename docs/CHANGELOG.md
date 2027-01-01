# Changelog

本文件记录 Lumen 各版本的用户可见改动。条目只摘自仓库内 README.md、`docs/ROADMAP.md` 实施记录、git log 与配套文档；仓库未保留更早版本的提交明细。

## [0.24.0] - 2027-01-01（Wave-21，加开轮）

**官网能在线跑 Lumen：解释档编成 wasm 挂到 Pages 上，浏览器里改代码就能执行。**

### 新增

- **wasm 运行时（`wasm32-unknown-unknown`，裸 C ABI）**：解释档整条管线——词法、语法、`check_spawn_targets`、
  单态化、实例化后类型检查、`run_capture` 树遍历解释——编成 wasm，导出
  `lumen_alloc` / `lumen_dealloc` / `lumen_run(ptr,len) -> 结果字节长度` / `lumen_result_ptr` /
  `lumen_version_{ptr,len}`。结果 JSON 固定 `{"stdout":"…","stderr":"…","exit":N}`。新增
  `lumen/src/web.rs`（C ABI 与管线编排）、`lumen/src/wasm_stub.rs`（JIT 桩 + `clock()` 空实现），
  `scripts/build-wasm.sh` 一条命令出产物。
- **剥离面（实测）**：解释器语义零改动。要挪开的只有 JIT——`cranelift` 五个 crate
  （`jit` / `module` / `codegen` / `frontend` / `native`）按 `cfg(not(target_arch = "wasm32"))` 门控，
  `lib.rs` 在 wasm 下用 `#[path = "wasm_stub.rs"]` 把 `jit` / `jit_rt` 换成桩（`Jit::get()` 恒 `None`、
  `build()` 恒 `None`、`env_stats_report()` 空实现），链接期只需补一个 `clock()`。
  **新增构建依赖 0 个**：不引 wasm-bindgen、不引 wasm-pack，也不要求 `wasm-opt`/`clang`。
- **宿主能力在浏览器里明确失败，不静默**：`interp.rs` 新增 `#[cfg(target_arch = "wasm32")]` 的
  `wasm_capability_bucket`，把依赖宿主 OS 的原语分五桶——`fs`（`read_file` / `write_file` / `sys_mkdir`…
  13 个）、`net`（`net_*`）、`gui`（`gui_*`）、`time`（`time_ms` / `sys_sleep_ms` / `sys_mono_ms` / `sys_timefmt`）、
  `process`（`run` / `exec` / `env` / `sys_setenv` / `sys_cwd` / `sys_hostname` / `sys_pid` / `cpu_count` / `exit`）。
  命中即报 `浏览器内不可用（<桶>）：<原语> 只能在本机 lumen run 下使用`，绝不返回空串/零值、
  也绝不落成 wasm 陷阱。`process` 桶是这一版实测补的：`sys_pid` / `sys_setenv` / `exit` 在 wasm 上会 panic 成
  `unreachable`（整次运行断开、无文案），`env` / `sys_cwd` / `sys_hostname` 会静默返回空串。
  `extern` 通道同样拦（复核 P2-1 抓的漏项）：`extern fn clock(): int` 原本落到桩、恒返回 0（宿主是毫秒级 tick），
  差值计时会永远为 0——现在与内建同走 `time` 桶报 `浏览器内不可用（time）：extern clock 只能在本机 lumen run / build 下使用`。
- **官网「在线试用」块（`index.html` 新增 `#play`）**：5 个内置示例（入门速览 / 字符串 / 结构体 / 控制流 / 泛型栈），
  一键切换、可改代码再运行，输出区显示 stdout、stderr（错误红底）与退出码徽章；wasm 进页面即预热，
  首次点运行不等加载；loader / wasm / 清单任一失败显示降级横幅，编辑器仍可读可改，不白屏；
  ≤960px 上下堆叠、≤700px 按钮全宽。导航新增「试用」锚点，站内搜索自动收录。
- **示例与验收脚本**：`web/examples/*.lm`（5 条，均取自仓库 `examples/` 并实跑确认）+
  `web/examples/expected.json`（`lumen run` 的 stdout 逐字节）+ `assets/wasm/examples.json`（官网清单）。
  新增两条闸门：`scripts/wasm-smoke.mjs`（node 直连 C ABI，示例逐字节比对 + 报错路径 + 三桶桩，CI 跑）
  与 `scripts/wasm-browser-check.sh`（起无头 Chromium + CDP，11 条断言，含「改代码再运行」「语法错不被吞」
  「wasm 资源确实被 fetch」与三张截图）。
- **CI**：新增 `wasm` job（装 `wasm32-unknown-unknown`、`OFFLINE=0` 构建、`node scripts/wasm-smoke.mjs`、
  站点资源在位检查）。原生两 job 不变。

### 修掉的线上缺陷（只有真站点会暴露）

`index.html` 原先把 loader / 清单 / wasm 三条路径写成 `"assets/…"` 与 `"../assets/…"` 两条候选。
本地静态服务器把站点放在**根目录**，`"../assets/…"` 恰好命中同一目录，所以本机 11/11 全过；
但 ES module 的 `import()` 说明符必须是 `./x` 或 `/x`，`"assets/x"` 会被当成裸包名报
`Failed to resolve module specifier`，而它逃到站点根后 `"../assets/x"` 又 404——
线上 Pages 的 `/lumen/` 子路径下 wasm 永远不就绪。已改成单一 `"./assets/…"` 候选，
并用 `./scripts/wasm-browser-check.sh --url https://ongikan.github.io/lumen/` 对**线上真站**复跑 11/11。

### 实测

- `assets/wasm/lumen-web.wasm` **609,619 字节**（约 595 KiB），release 直出未过 `wasm-opt`；导入表为空。
- 宿主回归零变化：`cargo test --offline` 330 passed / 0 failed / 4 ignored；`selfhost/bootstrap.sh`
  C1 == C2（195,190 字节的 C）；`FAST=1 ./verify.sh` 21/21 解释档 + 21/21 编译档；`bench/fastcmp.sh`
  一致 56 / 跳过 7 / 问题 0；`bench/guard.sh` 九内核全在 25% 容差内（最大 +18.0% `struct`，CV 17.1%；`float` −37.5%）。
- 浏览器内：5 条示例 stdout 与 CLI 逐字节一致、exit 0；改代码后新句子出现（证明真编译执行）；
  坏语法回 `main.lm:1:16: error[E2001]` 且 exit 1。

#### 收尾（复核之后自查补的）

- 页面内联兜底示例改为由 `assets/wasm/examples.json` 直接生成，并加 `scripts/check-fallback-examples.mjs`（CI 里跑）保证两边逐字段一致——原来那 4 条是早期手写的，与线上 5 条不同，`examples.json` 拉取失败时会显示出来。
- `scripts/wasm-browser-check.sh` 的截图逻辑修正：滚动改为 `scrollTo` + 回读 `scrollY`（`scroll-behavior:smooth` 下 `scrollIntoView` 在无头模式不生效），截图改为按视口直接截（`clip` 用文档坐标，离屏区域会拍成白图）；移动端视口固定 `mobile:false` + dsf 2，避开 Chrome 对超宽内容的 shrink-to-fit 假象。

### 已知限制（如实登记）

- 浏览器内文件名固定 `main.lm`（CLI 用真实路径），这是唯一约定差异。
- `exit()` 在浏览器里无法终止解释器，明确报错并提示改用 `return`；`get_args()` 返回空数组（浏览器内确实无命令行参数）。
- wasm 不做 `import` 展开（示例把 `std/stack` 的定义内联，绕开浏览器无文件系统）。
- loader 的 `instantiateStreaming` 失败回退路径在浏览器里跑过，node 侧只用了 `wasmBuffer` 路径。
- 页面级移动端横向溢出（390 视口下 `documentElement.scrollWidth` 854）是**基线既有**问题（来自其它版块的长代码块），
  本轮未加剧：试用块自身零横向溢出。

## [0.23.0] - 2027-01-01（Wave-20）

**泛型实参推断二期：字段和下标能当实参，零参构造器看标注，`check` 不再和 `build` 打架。**

### 新增

- **`std/queue.lm`（module `queue`）：标准库第二个泛型容器**：`type Queue<T> = struct items: T[], head: int, tail: int end`，
  导出 `qn_new` / `qn_push` / `qn_pop` / `qn_peek` / `qn_len` / `qn_empty`；`int` 与 `string` 两个实例同程序共存。
  写操作返回更新后的队列（值语义，必须 `q = qn_push(q, v)` 接回）；空队列上 `qn_pop` / `qn_peek` 先写全局错误槽
  再按契约返回（`qn_pop` 原样返回空队列、`qn_peek` 返回元素零值）。**实现如实登记为非环形**：`head` 只前进、
  已弹槽位写零值不回收，缓冲长度等于生命周期内累计压入数。示例 `std/examples/queue_demo.lm` 三档输出与
  `std/examples/expected/queue_demo.out` 逐字节一致，回归 `lumen/tests/stdlib_queue.rs`；`docs/std.md` 新增 §2.15。
- **泛型实参推断二期（G2-infer-2，`mono.rs`）**：字段访问表达式按普通结构体字段表取回静态类型再参与 σ 推断，
  穿过「字段 → 字段」「字段 → 数组下标」混合形状照样填得出类型实参。原先 `get(b.value)`、`id(bag.items[1])`、
  `Box<Box<int>>` 取内层字段一律 `E3023 实参类型无法确定`。
- **期望类型通道（`mono.rs`）**：新增 `want` 形参贯通 `process_block → process_stat → process_exp → instantiate`，
  标注局部（`local s: Stack<int> = st_new()`）的注解类型作为期望类型回填零参泛型构造器的返回位置类型参数
  （`st_new<T>(): Stack<T>` 定出 `T = int`）；无期望类型时仍报 `E3023`，不默认成 `int`。
- **内置容器回归补位**：`lumen/tests/stdlib_stack.rs` 追加嵌套 `Stack<Stack<int>>` 用例（v0.22.0 实测可用但未固化）。

### 修复

- **`lumen check` 与 `run` / `build` 口径分裂（`checker.rs::check_call`）**：基线里 `get(b.value)` 是
  `check` 说 ok、`run` / `build` 报 `E3023`。现在泛型调用返回类型按期望类型尽力回填；回填后仍含未解析类型参数
  且无期望类型时直接报 `E3023`（文案与单态化同句）。三情形口径：① 原型从未被调用 → 声明层 `E3023`；
  ② 有期望类型 → 放行；③ 被调用但无期望类型、实参推不出 → `E3023`（三档一致）。
- **`shared[int].fetch_add(<非 int>)` 文案跨档不一致（`rt.rs`）**：解释档原先打印**值**（`fetch_add 需要 int，实际 x`），
  原生档报「期望整数」。现在三档统一 `fetch_add 需要 int，实际 <类型名>`（新增 `lm_fatal_builtin_type`），
  与 `push 需要数组，实际 int` 同惯例。
- **把非闭包值当函数调用（`rt.rs`）**：解释档原 `不可调用：<值>`、原生档原「调用了一个不是函数的值」。
  现在三档统一 `不可调用：<类型名>`，`[文件:行]` 定位保留。
- **`Value::Func` 类型名词表（`interp.rs`）**：「函数」统一为「闭包」，与原生档 `T_FN` 口径一致。

### 设计与验证留档

- **泛型设计增量（`docs/design/generics.md` §10）**：① 同名普通函数与泛型原型禁止共存，定义层报新码 `E3026`
  （不做调用点消歧）；② 实例名撞名拆出 `E3027`（`E3023` / `E3025` 只留推断失败与上限）；③ 类型擦除本轮不做、
  下一步不排期（会动 ABI 地基）；④ G4 分步顺序（`E3026` → `E3027` → 推断二期 → `spawn` 泛型原型）。
  **`E3026` / `E3027` 仅为设计结论，代码尚未实现。**
- **文案一致性回归网**：新增 `lumen/tests/msg_parity_s41.rs`，覆盖 `fetch_add` 的 string / float 两种实参与
  `int` / `string` 两种不可调用值，三档 stderr 逐字节比对（原生档以 `LUMEN_NO_CHECK=1` 走到运行时分支）。
- **合并态补正（复核 P1-D1/D2，author 补丁之外由总管当场修）**：① 普通（非泛型）结构体的字段表在 `Mono::new`
  里填了却没传给构造器（构造器传的是空表），导致 `type Outer = struct inner: int end` 的 `id(o.inner)` 仍是
  `check` 绿 / `run` 红——修正为把局部表移进 `struct_fields`，泛型实例与普通结构体两条分支都查得到；
  ② `Stat::Return` 分支原本把期望类型传 `None`，`function f(): Stack<int> return mk() end` 仍 E3023；现在以
  「本函数返回类型（已按 σ 改写）」为期望类型下传（`Mono::cur_ret`，实例化时保存 / 恢复），`return` 位置可用。
  两处都补了四档 + `check` 级回归用例（`generics_infer2.rs` ⑦⑧）。
- **仍然不做**：赋值右侧的期望类型贯通、跨模块与 `extern` 结构体字段表纳入推断、
  环形队列（缓冲复用）、`E3026` / `E3027` 实现。四项进 `dev/BACKLOG.md`。

## [0.22.0] - 2026-12-31（Wave-19）

**推断不再闹脾气，标准库有了第一个泛型容器。**

### 新增

- **`std/stack.lm`（module `stack`）：标准库第一个泛型容器**：`type Stack<T> = struct items: T[], top: int end`，
  导出 `st_new` / `st_push` / `st_pop` / `st_peek` / `st_len` / `st_empty`。同一程序里 `Stack<int>` 与
  `Stack<string>` 各自独立；写操作返回更新后的栈（结构体按值拷贝、数组字段共享缓冲，标量 `top` 不回写），
  调用方必须 `s = st_push(s, v)` 接回。空栈 `st_pop` / `st_peek` 写全局错误槽。示例
  `std/examples/stack_demo.lm` 三档输出与 `std/examples/expected/stack_demo.out` 逐字节一致，
  回归 `lumen/tests/stdlib_stack.rs`。`docs/std.md` §4 里「泛型容器类型仍未支持」那句就此改成事实（§2.14）。

### 修复

- **负字面量推断（`mono.rs::infer_exp`）**：`Exp::Unary` 只处理 `Len`，`Neg` 落到 `unknown()`，导致同一泛型函数
  先传 `3`、再传 `-2` 推出两个实例键却 mangle 出同一名字，报 `E3023 实例化名 take__int 与既有函数冲突`。
  现在 `Unary(Neg)` 按内层数值类型推断（`Int` 族 / `Float` 透传、`unknown` 保持未知）。
- **已实例化结构体字面量被当泛型原型查（`mono.rs::infer_exp`）**：`Box<int>{…}` 被改写为
  `StructLit("Box__int", [])` 后，空类型实参的 `Inst` 被 `rewrite_inst` 当原型查表，报
  `E3025 未知泛型结构体 Box__int`。现在空实参 `Inst` 一律视为 `Named`（它已是实例）。
- **检查器回填泛型函数返回类型（`checker.rs::check_call`）**：原型层只回 `sig.return_type`，`T` 原样漏到下游，
  使 `local x = get(Box<int>{…}); x.value` 报 `E3006 函数 main: T 没有字段 value`、`local si: Stack<int> = st_new(0)`
  报 `E3003`。现在按实参静态类型做一次尽力而为的 σ 推断（新增 `unify_typaram_best_effort`，冲突 / 未知一律跳过、
  不报错）只用于回填返回类型；真正的推断失败仍由 mono 报 `E3023`，口径不变。
- **闭包 env 槽名与 helper 形参冲突（`codegen.rs`）**：env 字段 / helper 局部 / env 填值三处统一 `cap_<原名>`
  前缀，与 helper 固定形参 `ep/argc/a` 及闭包形参局部隔离；原先 fast / legacy 报
  `'a' redeclared as different kind of symbol`（矩阵 S5 / S7）。
- **返回结构体落到未标注局部后字段闭包调用（`codegen.rs`）**：新增 `fn_ret` 表，`Local` 初值为具名函数调用时
  把返回类型登记进 `vtypes`，字段闭包调用不再落到 `lm_fatal("codegen: 无法识别的成员调用 f")`（矩阵 S3 / S9）。
  未改检查器，认不出的成员调用仍运行期明确报错。
- **`spawn` 拒绝口径四档统一（`checker.rs` + `main.rs`）**：从检查器抽出窄检查 `check_spawn_targets`，`run` 兜底
  分支在执行前只调它；`check` / `build` 路径一字未动。原先 `run` / `jit` 运行时才报 `spawn 的目标函数 f 不存在`、
  `build` 编译期报 `E3013`，现在四档同为编译期 `E3013`，stderr 逐字节一致（矩阵 S11）。

### 设计与验证留档

- **闭包封送矩阵 14 条形状全部四档一致**：13 条全档一致通过（S3/S5/S7/S9 由本轮修复），1 条全档一致编译期拒绝
  （S11），0 条静默错误。落地记录写在 `docs/design/closure-marshalling.md` §9.6。
- **泛型推断收口记录**：`docs/design/generics.md` §9（含两条「拿掉守卫必挂」的突变自证）。
- **仍然不做**：零参泛型构造器（`T` 只在返回位置，`E3023`）、嵌套容器 `Stack<Stack<int>>` 成员调用、
  字段 / 下标表达式直接当泛型实参。三项进 `dev/BACKLOG.md`。

## [0.21.0] - 2026-12-30（Wave-18）

**泛型从「能算」走到「能装东西」：泛型结构体可用，内部实例名不再漏进报错，标准库第一次真的用上泛型。**

### 新增

- **泛型结构体实例化（G3，S9 第三步）**：`type Box<T> = struct value: T end` 现在可以用
  `Box<int>{ value = 7 }` / `Box<int>` 标注构造，按实例生成独立结构体描述符并登记 `owned_structs`，
  同一程序里 `Box<int>` 与 `Box<string>` 各有一份、互不踩踏。支持嵌套实例（`Box<Box<int>>`）、
  带 `T[]` 字段的 `Bag<T>`（构造、`push`、`#len`、下标读写）、实例数组 `Box<int>[]`、
  泛型函数穿过泛型结构体（`get<T>(b: Box<T>): T` / `wrap<T>(v: T): Box<T>`）。
  解释档 / 默认原生 / `--legacy` 三档输出逐字节一致。实现在 `lumen/src/mono.rs` 的
  `instantiate_struct` / `rewrite_inst`，复用 G2 的 σ 替换与实例命名（`Box__int`）。
- **新错误码 `E3025`（编译期）**：类型实参个数不符、普通结构体带实参、未知泛型结构体、
  实例名与既有类型冲突、实例化深度 / 个数超限（64）。裸用泛型结构体（`var b: Box = …`）仍报
  `E3022`。
- **`std/seq`：函数级泛型的序列工具（8 个导出）**：`sq_sum` / `sq_contains` / `sq_index_of` /
  `sq_reverse` / `sq_take` / `sq_skip` / `sq_min` / `sq_max`，同一份代码对 `int[]` / `string[]`
  成立（`sq_sum` 另支持 `float[]`）。这就是 `docs/std.md` 里「无泛型，数组工具只能按类型分函数」
  那句过时表述的正面回答：旧 API（`sum_int` / `contains_string` …）原样保留，泛型版新增。

### 修复

- **内部 mangle 名漏进用户报错**：`function add1<T>(x: T): T return x + 1 end` 加 `add1("s")`
  原来报 `函数 add1__string: 算术运算需要数值`，`add1__string` 是编译器内部实例名。现在按友好名表
  回显 `add1<string>`（结构体实例同理 `Box<int>`），反查不到时原样保留。只改文案来源，判定逻辑未动。
- **`lumen fmt` 认得表达式位置的泛型结构体字面量**：`Box<int>{ value = 1 }` 的 `<…>` 内侧不再被插入空格
  （只在配对 `>` 后紧跟 `{` 时认定，`a < b > c` 一类比较表达式不受影响）。

### 设计与验证留档

- **闭包跨边界封送：剩余形状矩阵（S3c2）**：`lumen/tests/closure_shapes_matrix.rs` 新增 14 个形状，
  四档（解释 / JIT / fast / `--legacy`）实跑：9 条全档一致并固化为回归用例，5 条缺陷形状以
  `#[ignore]` 登记（4 条档间不一致：闭包经返回的结构体传到调用方后类型未推断、env 槽名与 helper
  形参 C 标识符冲突；1 条 `spawn` 不接受闭包且两档报错口径不同）。矩阵、根因与下一轮 3 条最小修复
  切法写在 `docs/design/closure-marshalling.md` §9。
- 已知限制（本轮如实登记）：负字面量直传泛型函数（`sq_take(xs, -2)`）会触发 G2 单态化 `E3023`
  （`Neg(Int)` 在 `infer_exp` 未推断为 `int`），标准库用带类型标注的局部变量规避；把泛型结构体
  **字面量直接**当实参传给泛型函数（`get(Box<int>{ value = 5 })`）同样推不出类型实参（`E3023`），
  先绑到带标注的局部变量即可；泛型结构体调试打印仍显示实例名；泛型函数返回嵌套泛型结构体后对
  局部再取字段会被编译期拒绝（E3006，无静默错）。

### 测试与工程

- `lumen/tests/generics_struct.rs`（14 例）、`lumen/tests/closure_shapes_matrix.rs`（14 形状，
  9 通过 + 5 ignored）、`lumen/tests/stdlib_seq.rs`（三档对拍 + 黄金输出）。
- 护栏基线因宿主机再次换型（AMD EPYC 9Y24 → Intel Xeon 6986P-C）重录：先做同机交替 A/B
  （wall-clock 九内核最大 +2.6%，CPU 时间最大 ±4.7%，`struct +1.6%`）证明无回归，再空载 `--update`，
  复跑九内核全绿。
- 验收（合并后本机实跑）：`cargo test --offline` **303 passed / 0 failed / 8 ignored**、
  `./selfhost/bootstrap.sh` 固定点 **C1 == C2**（195190 字节）、`FAST=1 ./verify.sh` **21/21** 双档、
  `./bench/fastcmp.sh` **一致 56 / 跳过 7 / 问题 0**、`./scripts/fmt-check.sh` **68 文件 + 4 条负向自测**、
  `./bench/guard.sh` **九内核全部在 25% 容差内**。

## [0.20.0] - 2026-12-29（Wave-17）

**泛型函数真的能用了；`lumen fmt` 不再把泛型声明打碎；标准库补上日历。**

### 新增

- **泛型函数单态化（G2，S9 第二步）**：`function id<T>(x: T): T` 不再报 `E3022`，而是按调用点实参类型
  克隆函数体、mangle 出实例名（`id__int` / `id__string` …）。同一程序里同一泛型用不同类型调用会得到
  各自独立的实例；支持多类型参数 `pick<T, U>`、`T[]` 形参（`head<T>(xs: T[]): T` 对 `int[]` / `string[]`
  都成立）、泛型调泛型、闭包内调泛型。解释档 / 默认原生 / `--legacy` 三档输出逐字节一致。
  新增单态化 pass `lumen/src/mono.rs`（管线：解析 → 原型层检查 → 单态化 → 实例层补查 → 后端）。
- **新错误码**：`E3023`（类型参数只出现在返回位置 / 实参类型推不出 / 冲突 / 实例化超限 64）、
  `E3024`（显式类型实参 `f<int>(x)` 暂不支持——G2 由实参推断，且不允许它静默变成比较表达式）。
  泛型**结构体**仍是 `E3022`（G3 才做）。
- **`std/date`（16 个导出）**：epoch 毫秒 ↔ 日历，UTC、纯整数运算。`dt_is_leap` / `dt_days_in_month` /
  `dt_days_from_civil` / `dt_year_of` 等 7 个取值 / `dt_weekday`（0=周日）/ 中英星期名 /
  `dt_format_iso` / `dt_format`（`YYYY MM DD hh mm ss SSS`）/ `dt_parse_iso`。1970 前负毫秒正确。

### 修复

- **`lumen fmt` 打碎泛型声明**：`function id<T>(x: T): T` 原来会被格式化成 `function id < T > (x: T): T`，
  原因是行内空格规范化把类型位置的 `<` / `>` 当成了比较运算符。现在泛型/类型实参位置的 `<>` 内侧不留空格、
  紧贴名字，比较运算符仍两侧各一空格。`scripts/fmt-check.sh` 新增第 4 条负向自测：
  泛型样本格式化后必须仍能通过 `lumen build` 检查。

### 测试与工程

- `.notdef` 形态断言抗漂移（S43）：`tests/gui_xft_fallback.rs` 不再钉死绝对像素区间，改成
  「方框宽高比 + 填充率 + 高度与字号同量级 + 宽度与同轮真字宽度同量级」，换机器不再假红。
- 护栏基线因宿主机换型（Intel 6986P-C → AMD EPYC 9Y24）重录：先做同机交替 A/B（九内核全部 ±3% 内，
  `arr −1.0%`、`struct −0.7%`）证明零回归，再空载 `--update`，复跑全绿。

## [0.19.0] - 2026-12-28（Wave-16）

**报错说人话：闭包就叫闭包；GUI 的后备字体家族可单独配，中文默认还是真字；泛型声明进了第一步骨架。**

### 修复

- **原生档把闭包报成「函数」**（S41）：`lm_typename()` 的 `T_FN` 一律返回「函数」，解释档 `val_kind()` 却返回「闭包」——同一个错误两种说法。
  这个说法本身建立在错误前提上：本语言没有函数值（`local g = inc` 报 `E3005`），`T_FN` 只由 `lm_mkfn()` 产生、调用点只有闭包字面量。
  现在原生侧报「闭包」，与解释档对齐；`run` / `build` / `build --legacy` / `run --interpret` 四档 stderr 逐字节一致。
  回归网 `lumen/tests/closure_typename.rs`（含跨档对拍、退出码、静态与运行时同句）。
- **内建参数文案的间距口径统一**（S41 附带）：`<内建名> 需要<期望类型>，实际 <实际类型>`，期望类型以 ASCII 开头时空一格
  （`ord 需要 string，实际 闭包`），以中文开头时不空格（`push 需要数组，实际 int`）。`rt.rs` 的 `lm_fatal_builtin_type()`
  按 `want` 首字节判断，不硬编码某个内建；`interp.rs` 的 push 文案同步；静态 `E3003` 与三档运行时报告同一句。
- **GUI 截图测试的竞态**（S42）：`gui_xft_size.rs` 原来是「睡 1.2s → `xdotool search` → `import`」，两路 `cargo test` 并行时
  会撞显示号（`:250+序号`），后起的 Xvfb 起不来、截图全空；窗口销毁后 `import -window` 还会一直阻塞（实测挂 12 分钟）。
  现在显示号按进程分配并跳过已占用/残留锁，Xvfb 等 socket 出现再走（起不来就报错，不再「跳过当通过」），
  截图带硬超时并 kill，被测程序存活 3s→6s。实测：单跑 6/6；两路并发各 6/6，无残留 `import`。

### 新增

- **后备字体家族可配 `LUMEN_GUI_FALLBACK`**（M6b 尾巴）：缺字回退原来写死 `sans-serif:lang=zh-cn`、不吃任何配置；
  现在后备家族单独一个环境变量（剔除 `: , =` 防注入），不设即保持原 CJK 匹配链。
  **没有**把后备绑到 `LUMEN_GUI_FONT`：主字体常是不含中文的拉丁字体，一绑中文就整片成 `.notdef` 豆腐块
  （本机实测 19px 下真字包围盒宽 206px、豆腐块 126px）。`lumen/tests/gui_xft_fallback.rs` 同时钉住「默认后备给真中文」与
  「显式设 `LUMEN_GUI_FALLBACK` 真的接管」两侧，并断言 `.notdef`（U+10FFFD）的实测形态（fg=229，bbox=[22,37,43,62]）。
- **泛型声明 G1 骨架**（S9 第一步）：`function id<T>(x: T): T` 与 `type Pair<T> = struct a: T, b: T end` 可解析，
  类型参数名登记进检查器；本轮**不打开实例化**——调用泛型函数、把泛型结构体当类型用一律报新码 `E3022`
  （`泛型函数 id 尚未实例化（G1 只有骨架，实例化在 G2）`）；空 `<>` 与未闭合 `<T(` 报解析错 `E2001`。
  泛型结构体的**字面量**（`Box { value = 1 }`）与它在泛型函数体内的构造同样报 `E3022`——否则会掉进
  「字段 value 类型 T，实际 int」的错文案，甚至在 `LUMEN_NO_CHECK=1` 下编出字段类型未定的描述符。
  表示上不给 `Type` 加变体，类型参数暂以 `Type::Named` 占位（避免波及 codegen/interp/fmt/lsp 的穷尽匹配），
  理由与 G2 入口写在 `docs/design/generics.md`。回归网 `lumen/tests/generics_skeleton.rs`（6 形状）+ 语法夹具 3 个。

### 验收（本机实跑，2026-12-28 合并后）

- `cd lumen && cargo test --offline`：**264 passed / 0 failed / 3 ignored**（基线 249 + 本轮新增 15：`closure_typename` 3、`gui_xft_fallback` 4、`generics_skeleton` 8）
- `./selfhost/bootstrap.sh`：固定点 **C1 == C2**（C 产物 195190 字节），20 示例全 OK，框架内建冒烟 OK
- `FAST=1 ./verify.sh`：**21/21** 解释档、**21/21** 编译档
- `./bench/fastcmp.sh`：**一致 56 / 跳过 7 / 问题 0**
- `./scripts/fmt-check.sh`：64 个文件全绿，三条负向自测通过
- `./bench/guard.sh`（25% 容差，7 子轮 × 3 次中位数）：九内核全过，最大漂移 `arr +10.8%`、`struct +7.5%`，其余 ≤2.1%
- `python3 selfhost/sync_rt.py` 后 `rt.c` 零 diff；`python3 selfhost/mk.py` 后 `compiler.lm` 零 diff

## [0.18.0] - 2026-12-27（Wave-15）

**同一份程序，四条路给出同一个结果：结构体字段里的闭包能调了，标准库有了命令行解析。**

### 新增

- **`std/cli` 命令行参数解析**（module `cli`）：`type Cli = struct positionals: string[], flags: map[string, string] end`，
  导出 `parse(args: string[]): Cli`、`has_flag(c, name): bool`、`flag_value(c, name): string`（无此旗走错误槽返回空串，不崩）、
  `positionals(c): string[]`。入参是 `string[]`（典型来源 `get_args()`），模块自己不读 argv，便于测试与组合。
  边界口径写进模块头注释并锁进测试：`--key=value` 按首个 `=` 拆分、`--key=` 算空值、`--key value` 的下一个以 `-`
  开头时不吞它（视为空值）、`-abc` 拆成三个布尔短旗（值 `"1"`）、裸 `-` 与 `-o=x` 归位置参数、`--` 之后全部为位置参数、
  重复旗后者覆盖、未知旗不报错只保留。示例 `std/examples/cli_demo.lm`、文档 `docs/std.md` §2.11、测试
  `lumen/tests/stdlib_cli.rs`（12 形状，解释档 == 编译档逐字节一致）。

### 修复

- **结构体字段里的闭包调用不通**（S39，三档行为各不相同）：`type Box = struct f: fn(int) -> int end` 下 `b.f(41)`
  此前 `lumen run` 打印 `42`，`lumen build` 被类型检查挡死（`E3014 函数 main: Box 没有方法 f`），
  而 `LUMEN_NO_CHECK=1` 编出来的二进制**什么都不打印、退出码 0**（`gen_call` 的 `Exp::Field` 分支认不出就返回 `Vvoid()`，
  静默吞掉调用）。现在：`checker.rs` 在方法派发前先看字段类型，字段是 `fn(..) -> ..` 时走闭包调用的既有检查
  （与 `Exp::Call` 的 `Type::Fn` 分支共用同一套参数/返回检查，抽成 `check_fn_sig`）；`codegen.rs` 对闭包字段取字段值后
  统一走 `lm_call_fn`，fast 与 `--legacy` 两档共用；**认不出的成员调用不再静默返回 `Vvoid()`，改为运行期明确报错**。
  `run`（JIT）、`build`、`build --legacy`、`run --interpret` 四档输出逐字节一致（`42`）。
  回归网 `lumen/tests/struct_field_closure.rs`：零捕获 / 标量捕获 / 双参与返回 / `--legacy` / 别名 `local f = b.f; f(1)` /
  同名方法字段 / 嵌套内层闭包 / string 返回，四档对拍；负向路径（非闭包字段仍报 `E3014`、参数个数不符仍报 `E3005`）不变。
- **LSP `documentSymbol` 结构体字段 `range` 越界一行**（S40）：字段的 `range` 会扫到下一个兄弟字段所在行
  （`selectionRange` 一直是对的）。`lsp_index.rs` 的字段扫描改为括号深度感知：深度 0 处的 `,`/`end`/EOF/下一个兄弟字段
  才收边界，`map[K, V]`、`fn(a, b) -> T` 里的逗号不再误截断；多行字段的 `range` 停在本字段声明末行，
  `end.line` 严格小于下一字段 `start.line`。`lumen/tests/lsp_document_symbol.rs` 新增 4 用例（单行紧邻 / 多行字段 /
  字段后紧跟函数 / 单字段末字段不越界），既有 4 用例原样保留。

### 工程

- **`scripts/fmt-check.sh` 负向自测扩到三条**（SYS）：原有「语法坏文件必须判红」之外，新增「语法合法但格式不规范
  （多缩进 / 行内多余空格）必须判红」与「0 字节空文件必须判绿」；自检失败整体非零退出。正向作用域（`std/*.lm`、
  `examples/*.lm`、`apps/**/*.lm`）与既有判定/退出码一字未改，文件数从 62 变为 64（新增 `std/cli.lm` 与
  `std/examples/cli_demo.lm`）。

## [0.17.0] - 2026-12-26（Wave-14）

**工具链不再把坏东西当好东西放行：`lumen fmt` 对坏文件说实话，内建报错三档同一句带类型，LSP 有了大纲与折叠。**

### 新增

- **LSP 大纲与折叠**（S38）：新增 `textDocument/documentSymbol`（函数 kind 12、结构体 kind 23、字段作为
  结构体子节点 kind 8、`extern` 归函数 12）与 `textDocument/foldingRange`（函数体、`if`/`elseif`/`else` 分支体、
  `while`/`for`/`for … in`/`parfor` 体、多行块注释、≥2 行连续 `import` 段）；`initialize` 的 capabilities 相应广告
  `documentSymbolProvider` / `foldingRangeProvider`。大纲是**单文件视图**：被 `import` 进来的文件里的符号不进结果；
  行列换算复用既有 `LineMap`（0-based 行、UTF-16 列），没有另造一套。空文件与纯 `import` 文件返回 `[]`。
- **`scripts/fmt-check.sh` 负向自测**（SYS）：正向判定（62 个手写源、退出码口径）一行未改，在其后新增一步：
  临时目录造一个确定解析失败的 `.lm`，断言 `lumen fmt --check` **必须非零**。自检不过即整体 exit 1，
  不再只打警告——格式化闸门从此有"自己会不会失明"的自检。

### 修复

- **`lumen fmt` 对语法/词法坏掉的文件静默放行**（S36）：此前 `lumen fmt` 与 `lumen fmt --check` 对一个连
  `E1001 字符串字面量不能跨行` 都报出来的文件，会说「已是规范格式」并 **exit 0**——根因是 `format_src()` 在词法/语法
  失败时原样返回，与"本来就规范"不可区分，于是 `scripts/fmt-check.sh` 对坏文件完全失明。现在：新增严格入口
  `format_src_strict()`，错误串与 `build`/`run` **同一套**（`文件:行:列: error[EXXXX]: 文案`）、打到 stderr、**exit 1**、
  **一个字都不写回坏文件**；多文件时坏文件逐个报错、好文件照常格式化、最终 exit 1。`format_src()` 的宽松语义保留给
  LSP（编辑器里格式化的部分文本不该因为文件别处有错就整份拒绝）。0 字节空文件仍是 `exit 0`，不误报。
  回归网 `lumen/tests/fmt_parse_error.rs` 8 个用例（未闭合字符串 / 非法字符 / `else if` 连写 / 漏 `end` / 缺 `then` /
  多余 `end` / 空文件 / 合法文件逐字节不变）。
- **内建参数「类型不符 / 取值非法」文案三档不统一**（S37）：编译档（fast 与 `--legacy`）说 `ord 需要 string`、
  解释档说 `ord 需要 string，实际 1`——而且那个"实际"打印的是**值**不是**类型**；`ord("")` 编译档 `ord("") 非法`、
  解释档 `ord("") 非法：空字符串`。现在统一为 `<内建> 需要 <期望类型>，实际 <实际类型名>` 与
  `<内建>(<实参>) 非法：<原因>`，七个内建全部对齐（`ord` / `parse_int` / `parse_float` / `char_at` / `substr` /
  `find` / `push`），类型名走一张共享词表（native 侧新增 `lm_typename()`，解释档复用既有 `val_kind()`，
  14 个类型名逐字一致），三档 **stderr 逐字节相同**、退出码 1、都带 `[文件:行]`。
  **顺带修掉一个静默 bug**：解释档 `parse_int(1)` / `parse_float(1)` 原来**没有类型检查**，静默返回 `0`、退出码 0，
  而编译档会报错——现在三档都报 `parse_int 需要 string，实际 int`。
  回归网 `lumen/tests/builtin_type_msg.rs` 9 形状 × 三档逐字节比对。**既有 9 个序列化/内建签名一行未改**，只改文案
  与缺失的类型检查；`selfhost/rt.c` 经 `sync_rt.py` 重新生成，自举固定点不变。

### 设计文档（不写代码）

- `docs/design/generics.md`（S9）：泛型第一版走**单态化**而不是类型擦除（后端 `K::I/F/B/Box` 与紧凑数组描述符
  kinds 都是编译期固化的，擦除要在运行期加类型字典，现有运行时没有这东西）；最小子集 `function map<T>(…): T[]`
  与 `type Box<T> = struct …`；分 G1 骨架 → G2 函数单态化 → G3 泛型结构体 → G4 自举前端同步四步，每步挂
  `cargo test` / `verify.sh` / `fastcmp` / `guard` / `bootstrap.sh` 的可判定验收。
- `docs/design/closure-marshalling.md`（S3c2）：核清两侧表示（解释档 `Value::Closure(Rc<…>)`、原生 `lm_fnobj{fp,ep}`
  包成 `T_FN` 的 `lm_val`），实测 10 个跨边界形状，其中**结构体字段持有闭包、经字段调用走不通**
  （`checker.rs` 先入方法分派、`codegen.rs` 的 `gen_call` 排除 `Exp::Field`），登记为 S39。

### 验收（本机真跑，全部在合并树上）

`cargo test` **TESTCOUNT passed / 0 failed**；`./selfhost/bootstrap.sh` 固定点 **C1 == C2（195,190 字节 C）**；
`./verify.sh` 解释档与编译档各 **21/21**；`./bench/fastcmp.sh` 一致 55 / 跳过 7 / **问题无**；
`./dev/verify-framework.sh` **34 项**；`./scripts/fmt-check.sh` **0/62**；`./bench/guard.sh` 九内核全绿。

护栏今日又换宿主：基线录在 `Xeon Platinum 8457C`（steal 412），本次机器是 `Xeon 6986P-C`（steal 6011），
`float +53.0%` / `matmul +32.3%` 报红且脚本自己告警"机器状态不可比"。按纪律先做同机 A/B（`v0.16.0` 与
`v0.17.0` 各编九内核、交替 5 轮取中位数）：九内核 −10.6%~+2.7%（`arr` −10.6%、`fib` −1.9%、`matmul` −0.1%、
`map` +2.7%，其余在 ±1.1% 内），**零回归**，基线过时。空载 `guard.sh --update` 重录后九内核全绿。
证据：`dev/artifacts/2026-12-26/ab-v0160-vs-v0170.sh` + `ab-raw.txt`。

### 遗留

- **S39（今日新登记，已实测）**：结构体字段里存的闭包，`b.f(...)` 被送去方法分派（E3014「没有方法 f」），
  `--legacy`/fast 侧 `gen_call` 又把 `Exp::Field` 排除在兜底之外，运行时静默不调用（无输出、rc=0）。
- **S40**：LSP `documentSymbol` 的结构体字段 `range` 会扫到下一个兄弟字段行（`selectionRange` 正确），待收窄。
- **S41**：native 侧没有独立闭包 tag（`T_FN` 一律报「函数」，解释档报「闭包」）；checker 静态层（如 `push` 的
  `E3003`）文案空格口径未与运行时对齐。
- JIT `__oob` / `oom` 出口仍只对齐文案、端到端不可达（Wave-11 遗留）；M6b 尾巴（后备字体家族吃 `LUMEN_GUI_FONT`、
  `.notdef` 断言）仍排队。

## [0.16.0] - 2026-12-25（Wave-13）

**JSON 能读了，格式化工具不再把自己人写歪，同一个越界只说一句话。**

### 新增

- **`std/json` 解析侧**（S35）：模块之前只会序列化，现在补了读的一侧，共 10 个新 API——
  `json_valid`（严格 RFC 8259 校验）、`json_error`（字节偏移 + 原因）、`json_type`、
  `json_get_raw`（取原始片段）、`json_get_string` / `json_get_int` / `json_get_float` / `json_get_bool`、
  `json_len`、`json_keys`。
  - 路径语法 `a.b[2].c`，根用 `""` 或 `"$"`；取不到/类型不符一律 `set_error` + 文档写明的承诺零值，
    不崩、不返回半截。
  - 转义吃全 `\" \\ \/ \b \f \n \r \t \uXXXX`，含代理对（`\uD83D\uDE00` → 4 字节 UTF-8）。
  - 嵌套上限 200 层；重复键后者覆盖、`json_keys` 按首现去重；解析用显式栈迭代而不是递归下降
    （debug 解释档约 90 层原生栈就溢出，实测踩到过）。
  - **既有 9 个序列化函数一行未改**，两套口径的分工写在模块头注释与 `docs/std.md` 的选型表里。
- **格式化闸门**：新增 `scripts/fmt-check.sh`（只查 `std/*.lm`、`examples/*.lm`、`apps/**/*.lm` 共 62 个
  手写源文件；fixtures 与生成物按脚本注释里写明的理由排除），并接进 `dev/verify-all.sh` 作为独立一步。
  本轮用修好的 `lumen fmt` 把这 62 个文件全部重排，闸门从 31/62 不通过转为 **0/62，全绿**。

### 修复

- **`lumen fmt` 把 `elseif` / `else` 缩进搞坏**（S34）：格式化后 `elseif` 比对应 `if` 深一级、分支体反与
  `elseif` 同层，等于把代码结构画错。原因是缩进记账只认 `end`，没把行首 `elseif` / `else` 当作
  "与 `if` 同层、不改变深度"。修好后：规范输入格式化后逐字节不变、格式化幂等、写乱的代码归一到规范形态
  （`lumen/tests/fmt_else_indent.rs` 4 个用例；`lsp` 的 `rangeFormatting` 走同一套逻辑，自动受益）。
- **字符串越界文案三档统一**（S30）：`s[i]` 越界三档都说 `字符串越界：下标 5，长度 3`，
  `char_at` 越界三档都说 `char_at 越界：下标 5，长度 3`，都带 `[文件:行]`、退出码一致。
  以前 native 是 `字符串越界，下标 5`（没有长度）、解释档是 `字符串越界：下标 5，长度 3`。
  文案句式对齐了既有的 `数组越界：下标 X，长度 N`；`--legacy` 与解释档原本就是目标句式，零改动。
- **护栏基线按新宿主机重录**（有 A/B 证据，不是刷绿）：本机 CPU 从 Xeon 6986P-C 换成 Platinum 8457C，
  `fib` 报 +27.0%。按纪律先做同机 A/B（`v0.15.0` vs `v0.16.0` 各编九内核、交替 5 轮取中位数）：
  九内核全部在 ±2.5% 内，**v0.16.0 零回归**；同机 `v0.15.0` 的 `fib` 也要 5.006 ms（基线 3.642 ms 录在旧机器上）。
  证据：`dev/artifacts/2026-12-25/ab-v0150-vs-v0160.md` + 同名脚本 + `ab-raw.txt`。重录后九内核全绿。

### 验收（本机真跑，全部在合并树上）

`cargo test` **224 passed / 0 failed**；`./selfhost/bootstrap.sh` 固定点 **C1 == C2（195,190 字节 C）**；
`./verify.sh` 解释档与编译档各 **21/21**；`./bench/fastcmp.sh` 一致 55 / 跳过 7 / **问题无**；
`./dev/verify-framework.sh` **34 项**；`./bench/guard.sh` 九内核全绿；`./scripts/fmt-check.sh` 0/62 不通过。

## [0.15.0] - 2026-12-24（Wave-12）

**字号是真的字号，中文不再被切碎，行号三档一致。**

三件用户天天摸得到的事：界面文字只有两档字号（小 14 / 大 19 px）且字体家族写死；`std/string` 全是按字节切，
中文串一刀下去就是半个 UTF-8 序列；同一个越界错误，fast 档报使用行、legacy 与解释档报绑定点。

### 新增

- **GUI 文本字号就是真实像素**（M6b）：`gui_text` / `gui_text_width` 的 `size` 参数改成真实像素字号，
  有效区间 8..96（越界夹紧），`<=0` 取 14。实测 14 / 19 / 28 三档渲染行高 **19 / 26 / 38 px**（28 与 14 之比
  2.000），同串文本宽度 **161 / 219 / 328 px**，与直连 libXft 的 C 对照值一致。字体按字号缓存（8 档 LRU），
  关窗全部释放，不再每次绘制都 `XftFontOpenName`；`gui_text_width` 与 `gui_text` 走同一套选字逻辑，宽度与实际
  绘制同源。
- **字体家族可换、缺字自动换字体**：新增环境变量 `LUMEN_GUI_FONT`（例 `LUMEN_GUI_FONT="DejaVu Sans"`），
  缺省走 fontconfig 匹配链 `sans-serif`；输入会剔除 `:` `,` `=` 三个字符，避免污染 pattern。给一个不存在的家族名
  不会崩，中文仍出字。绘制前用 `XftCharExists` 判主字体覆盖，缺字段换 CJK 后备字体——实测 U+20BB7、U+9F98
  这类主字体没有的字也能画出笔画，而不是画成空白。
- **`std/string` 增加按码点（UTF-8 字符）的 API**（S32）：`utf8_len` / `utf8_valid` / `char_substr` /
  `truncate_chars` / `split_lines` / `replace_all`。`utf8_valid` 判截断序列、非法首字节、超长编码、代理区
  （U+D800–U+DFFF）、超出 U+10FFFF 五类。**既有按字节的函数一行未改**，两套并存：协议解析/纯 ASCII 用字节 API，
  界面文本用码点 API（`docs/std.md` 有选型表）。
- **验收链逐步计时与构建耗时护栏**：`dev/verify-all.sh` 现在给每一步记墙钟耗时并落
  `dev/artifacts/<日期>/timings.json`（各步秒数、通过/跳过、总计、HEAD、机器指纹）。新增 `bench/buildtime.sh`：
  量全量 release 构建与增量构建耗时，写/对照 `bench/build_baseline.json`，支持 `--update` / `--json` /
  `--tolerance`（默认 50%）/ `--strict-state`；机器指纹（核数、CPU 型号、rustc 大版本）不一致时响亮告警。
  本机空载实测基线：**全量 11.868 s、增量 2.543 s**（4 核 + 网络盘；只作基线陈述，不是性能承诺）。
- **官网无障碍**：装饰性图标补 `aria-hidden`，首页终端示例的 Tab 补 `role=tab` / `aria-controls` /
  `role=tabpanel` 接线。

### 修复

- **借用读的越界行号三档统一到绑定点**（S29）：`local p = ps[i]` 后读 `p.x` 越界，fast 档原报使用行（第 9 行），
  legacy 与解释档报绑定点（第 8 行）。现在 `strefs` 记下绑定语句行号，三档同一程序报同一 `[文件:行]`、同一退出码；
  空表、两层嵌套结构体数组、helper 函数内借用读三种形状都一致（`lumen/tests/borrow_oob_line.rs`）。
- **`std/widgets.lm` 的字号调用点迁移**：`wg_titlebar` / `wg_panel` 原来传 `1`（旧语义 = 大字号）。新语义下
  `1` 会被夹到 8 px，标题栏和面板标题直接从 19 px 掉到 8 px——复审在干净基线上实测发现（宽度 92 vs 基线 218），
  决定当日修掉：标题栏 19 px、副标题 14 px、面板标题 19 px，`consoled` 与 `widget-gallery` 一并对齐。
  同时补了一条**像素断言**用例（走真实 `wg_titlebar` API 量 bbox 行高，落在 [18,28] 才算过），
  把"有人又把 1 塞回去"这类回归堵在框架验收之外。
- **主/备字体指针别名的潜伏 double-close**：主字体与后备字体任一打开失败时两者曾指向同一个 `XftFont`，
  淘汰与关窗路径会各 `XftFontClose` 一次。现在任一侧失败即整体关闭并回退核心字体路径，不再共享指针。

### 交付的回归网

`lumen/tests/gui_xft_size.rs`（6 个用例：三档行高单调与比值、宽度单调、`LUMEN_GUI_FONT` 覆盖与非法家族回退、
缺字回退、widgets 标题像素断言、核心字体回退路径）、`lumen/tests/borrow_oob_line.rs`、
`lumen/tests/stdlib_string_utf8.rs`、`bench/buildtime.sh`。本轮验收：`cargo test` 218 passed / 0 failed、
自举固定点 C1==C2（195190 字节的 C）、`verify.sh` 21/21、`fastcmp` 零问题、框架验收 34 项、九内核护栏通过。

## [0.14.0] - 2026-12-23（Wave-11）

**报错都要指到行：`lumen run` 的 JIT 出口与自举编译器都补上位置。**

v0.13.0 只收口了编译两档与解释档的**解释路径**。剩下两个洞是同一件事的两半：`lumen run` 里被 JIT
接手的热函数（标量参数、零捕获）报错既没位置、文案还自成一派；自举编译器 `lumenc` 的"未定义的函数或内建"
"未知方法"只有文件名、没有行号。

### 新增

- **JIT 出口报错带源位置**（S28 遗留）：`lumen run` 里被 JIT 接手的热函数，整数除零 / 取模零报错改为

  ```
  lumen runtime error: 整数除以零  [main.lm:2]
  ```

  改前是 `lumen runtime error: 除法的除数为 0`（无位置）。行号是**出错语句**所在行；实现上把文件名在函数入口
  写一次、行号作为立即数直接进故障调用的实参，热循环里不加全局写。位置不可知时只打原文案，不出现 `[:0]`。
- **自举编译器报错接行号**（S27）：`selfhost` 的 `Node` 末尾追加 `ln: int`，parser 在构造调用/方法节点时填入
  源 token 的行号；`lumenc` 的两类报错从 `（文件）` 变成 `（文件:行）`：

  ```
  lumen runtime error: 未定义的函数或内建 `nosuchfunc`（selfhost/fixtures/err_unknown_call.lm:4）
  ```

  新增 `selfhost/check-errors.sh` 作为闸门（断言退出码非 0、报错含 `（file:line）`、行号与 fixture 调用点一致）。

### 修复

- **JIT 与另两档的文案不一致**：`jit_rt.rs` 的越界文案原本是 `数组下标越界（N 不在 [0, M)）`，与原生档
  `数组越界：下标 N，长度 M` 不一套；本轮统一。`jit_rt.rs` 的致命出口格式收敛到一个 `fatal_msg()`。
- **手册对"默认档不查越界"的后果描述过于乐观**：原文只说"读出垃圾值"。实测结构体数组的借用读在空表上
  是**段错误**（`sa->data == NULL`，退出码 139），已按实测改写 `docs/Lumen-使用手册.md`。

### 交付的回归网

- `lumen/tests/safe_bounds.rs`：`--safe` 下 8 个越界形状（读/写/传参后下标/嵌套/字符串/空结构体数组/
  `for i = 0, #a` 上界/负数下标）三档对拍，外加一个"边界不许误报"的负对照。
- `lumen/tests/structarr_more.rs`：结构体数组剩余 3 形状（空表传参后 push 回读、两层嵌套空表、`--legacy`
  装箱路径混排字段），三档 stdout 逐字节一致。

### 工程侧

- `bench/guard.sh --json` 每内核新增 `cv_pct`（子轮最小值的标准差 ÷ 中位数 × 100）。容差、判定逻辑、
  退出码语义**一律未动**——这条纪律从 v0.10.0 起就没松过。
- 九内核方差实况进 `bench/BENCH.md`：空载下 `struct` 的 CV 从 7 子轮 7.0% 降到 9 子轮 3.0%，
  而 `arr` 7.0%→10.0% 收不窄（访存带宽敏感），结论是 7×3 够用、`arr` 的高方差是内核属性而非采样不足。
- `scripts/package.sh --tag` 补上源码归档 `Lumen-v<ver>-src.tar.gz`（`git archive` 从标签现打）并把
  `SHA256SUMS` 扩到覆盖双包——此前这一步是发版时手工敲的，脚本里没有。

### 验收（本次实跑，2026-12-23）

`cargo test` 全绿（**210 passed / 0 failed**，基线 202 + 本轮新增 8 个用例）；自举固定点 C1==C2（195,190 字节 C）
+ 21 示例 + 框架内建冒烟；`verify.sh` 双档 21/21；`fastcmp` 一致 55 / 问题无；`guard` 九内核在 25% 容差内（7×3，空载起测）。
构建耗时基线（空载，三次中位数）：release 全量 121 s、release 增量 18 s、`cargo test --offline` 289 s。

### 已知问题（本轮登记，未修）

- **`--safe` 对"绑定后从未读取"的借用读不发检查**：`local p = ps[i]` 且 `p` 全程序未被读取时，fast 档把整条
  表达式消掉、连带没了越界检查（legacy/interp 仍报错）。判定为死代码消除、**不构成内存安全缺陷**
  （没有任何对 `sa->data` 的解引用），登记为口径项。
- **同一程序的行号在三档间差一行**：fast 的借用读把越界检查推迟到解引用点，报的是使用行；legacy/interp 报绑定点。
- **字符串越界文案三档不一致**：native `字符串越界，下标 5` vs interp `字符串越界：下标 5，长度 3`（既有差异）。
- JIT 侧 `__oob` / `oom` 出口仍不带位置（JIT 不接管带数组局部的函数，当前路径不可达，仅编译期文案对齐）。

## [0.13.0] - 2026-12-22（Wave-10）

**让出事的时候说得清：错误能定位、工具能看穿、基准不再骗人。**

v0.12.0 之后最缺的不是特性，而是"出事说不清"：编译错误有 `file:line:col`，运行时错误只有一句中文。
这一轮把运行时错误接上源位置，顺手把上一轮护栏的假红查清并堵住，再给标准库补上排序与测试两块。

### 新增

- **运行时错误带源位置**（S28）：数组越界、字符串下标越界、除零、取模零、FFI 符号解析失败等
  全部致命出口，统一在原文案后面追加 `[文件:行]`：

  ```
  lumen runtime error: 数组越界：下标 5，长度 3  [main.lm:12]
  ```

  默认多段后端、`--legacy`、解释档 `lumen run` 三档一致，行号是**出错语句**所在行而不是函数起始行。
  实现上是"只在可能失败的语句前写一次行号"，文件名只在 `main` 入口写一次——全量 A/B 实测九内核最大偏差 +6.7%，
  没有把热循环拖慢。
- **`std/sort.lm`**：`sort_int` / `sort_float` / `sort_str`（原地堆排序，最坏 O(n log n)，不分配临时数组）、
  `bsearch_int`（O(log n)，未命中 -1）、`is_sorted_int/float/str` 自检。`std/list.lm` 原来自带一个冒泡
  `sort_int`，两模块同名会被判重定义，本轮统一为 `list.lm` 转出 `sort.lm` 的实现——**用户侧 `sort_int` 名字不变，
  但复杂度从 O(n²) 变成 O(n log n)**。
- **`std/test.lm`**：`assert_true` / `assert_eq_int` / `assert_eq_str` 失败时打印「期望 vs 实际」并计数，
  `test_summary()` 打印 `PASS n / FAIL m`，`test_exit()` 按失败数退码。计数载体是进程环境变量
  （`LUMEN_TEST_PASS` / `LUMEN_TEST_FAIL`），因为语言没有模块级可变变量——边界写在模块头注释里。
- **闭包 env 按块边界回收**（S24）：此前只有 IIFE 这种窄情形能即时归还 env，绑定名调用的闭包每次创建都漏掉
  `8 × 槽数` 字节。本轮把「闭包只在自己的词法块内按名调用」判定为可回收形状，块结束/`return` 时归还 env：
  同一循环体里 N=10/100/1000 次创建，改前存活 N 个，改后 `live=0`，压力形状（10000 轮 × 2 闭包、while 500 轮、
  三层嵌套句柄）全部 `alloc == free`，stdout 与解释档逐字节一致。**逃逸形状（进容器、跨函数传参、返回、重绑）
  一律不物化 env、退回解释**，宁慢不炸；内层被捕获的 env 本轮仍不连带释放。
- **LSP `[deps]` 传递依赖根**（S26）：A → B → C 三层依赖下，在 A 里对 C 导出的符号请求 definition / hover
  都能跳到 C 的文件与行列；依赖根解析复用编译侧同一个 BFS（canonical 去重 + 环检测），带会话内缓存。
- **`textDocument/references`**：同文件调用、跨文件 import 后的调用、跨传递依赖根的引用一并列出；
  initialize 如实声明 `referencesProvider`；符号不存在返回空数组，不中断会话。

### 修复

- **护栏的假红与脏基线**（S25 结案）：v0.12.0 收工时护栏报 `arr` 慢 299%、`struct` 慢 409%。本轮在**同一会话**
  用 v0.6.0 与 v0.12.0 两个编译器编**同一份**内核源码、交替各跑 5 次取中位数：`arr` 7.603→6.843（−10.0%）、
  `struct` 7.045→4.942（−29.9%）、`matmul` 7.445→7.450（持平）、其余八内核差 ≤2.5%，**九个内核零回归**。
  假红的根因是**基线记在了 7 个 agent 同时编译的负载档**：`arr`/`struct` 是访存带宽敏感内核，被编译负载拖慢 5 倍；
  连代码零改动的 `matmul` 都从基线 5.354 ms 变成实测 7.30 ms，同一份代码不可能这样。
  修法不是"重录了事"：`bench/guard.sh` 现在每次运行都跑一个固定的内存带宽探针，把 `probe_ms` / `cpu_model` /
  `nproc` / `loadavg` 存进 `baseline.json`；读数与基线机器状态不符时告警「本次读数不可比」，
  `--strict-state` 直接 `exit 2`。旧格式基线仍能读，但会明确提示"无指纹、不可比、请空载重录"。
  容差仍是 25%，没有放宽、没有删检查项。
- **`std/list.lm` 与 `std/sort.lm` 的同名 `sort_int`**：并发交付时撞出的集成缺陷（同时 import 两个模块直接报
  `重复定义函数 sort_int`），合并前把 `list.lm` 的冒泡实现退役、改为 `import "sort.lm"` 转出，`list_demo` 黄金输出不变。
- **`lumen/tests/stdlib4.rs` 的并行计数竞态**：`std/test.lm` 用进程环境变量计数，而解释档是进程内调用，
  cargo 并行跑同二进制内多个用例会串计数（单独跑 4/4 过，全量跑退出码不是 2）。已加进程内互斥锁串行化。

### 验收（本次实跑）

`cargo test` 全绿（**202 passed / 0 failed / 3 ignored**，3 个 ignored 是既有逃逸反例）；自举固定点 C1==C2 + 框架内建冒烟；
`verify.sh` 双档 21/21；`fastcmp` 一致 55 / 问题无；`guard` 九内核在 25% 容差内（基线为本轮空载重录，带机器状态指纹）。

## [0.12.0] - 2026-12-21（Wave-9）

**填坑版，不是加功能版**。v0.11.0 把框架层（GUI / TCP / 系统原语 + 10 个语言侧模块）沉进运行时之后，
留下五个"用户一试就撞"的窟窿：界面上打不出中文、跨模块结构体局部变量编不过、单 TU 构建的缓存口径与多段
路径不一致、编辑器里 import 认不到依赖根、以及最严重的一条——**自举出来的编译器会把全部框架内建静默吞掉**。
这一轮把它们全部补上，并给其中最严重的两条加了闸门。

### 修复

- **自举编译器静默吞掉框架内建（最严重）**：`selfhost/codegen_part.lm` 的 `builtin_c()` 只登记了 29 条内建，
  而 `lumen/src/builtins.rs` 在 v0.11.0 已涨到 65 条（GUI 13 / 网络 8 / 系统 14 / `append_file_ok`）。
  于是 `./selfhost/bootstrap.sh` 产出的 `lumenc2` 编译任何用框架内建的程序时，调用点被填成 `Vvoid()`，
  **退出码 0、零报错、程序跑起来是空的**（实测：用 `lumenc2` 编一个 `gui_open/gui_clear/gui_text/gui_present/gui_close`
  的程序，生成的 33 行 C 里一个 `lm_gui_*` 都没有）。修法：`builtin_c()` 改为表驱动单数组，65 条与 `builtins.rs`
  逐条对齐；未知函数名/方法名从"静默 `Vvoid`"改为 stderr 报错 + `exit(1)`（带文件名与名字）。
- **`selfhost/rt.c` 落后一个版本**：仓库里这份运行时只有 1,673 行，而从 `rt.rs` 生成应为 2,362 行——缺了
  v0.11.0 的 GUI/网络/系统原语。`bootstrap.sh` 每次都会 `sync_rt.py` 重写它，于是"跑一次自举就把工作树弄脏"。
  已重新同步（2,511 行），并把"改 `rt.rs` 必须同步提交 `rt.c`"写进 `dev/ORG.md` 红线。
- **跨模块「未初始化类型化局部变量」编不过**（M5）：`codegen.rs` 的 `zero_of()` 里 `Type::Named` 分支还在发
  三参 `lm_st_new("Res", n, lm_fld_Res)` —— 一条没跟上 `lm_st_new(const lm_stdesc*)` 签名变更的化石调用，
  而 `lm_fld_*` 是拥有该结构体的模块才 `static` 定义的文件级表，跨模块必然"未声明 + 参数过多"。
  改为 `lm_stv(lm_st_new(&lm_desc_Res))`（`lm_desc_*` 在非拥有模块是 `extern` 声明，跨模块可用），
  默认多段 / `--legacy` / 解释三档全部编得过。顺带修解释档同类缺陷：`Value::zero_of` 的 `Named` 分支
  原先把字段全填 `Void`，改为按字段类型递归补零。
- **单 TU 构建的缓存口径分叉**（S6）：`--legacy` / `--emit-c` 走单 TU 路径时只按 mtime 判新旧，且两种 codegen
  共用 `.lumen-build/<stem>/main.c`。后果是"改了运行时、单 TU 的 `main.o` 不失效"——v0.11.0 在多段路径上
  刚修过的同一个坑，单 TU 还漏着。manifest 升 v3，新增 `SingleEntry`（模式 / 源码哈希 / 运行时哈希 / cc / 参数 / obj），
  命中条件与多段路径同口径且**模式必须相等**；`--verbose` 打印 `单 TU 缓存命中（legacy|fast）`。
- **`--emit-c` 原本就产不出可执行文件**：`--emit-c` 把 `<stem>.c` 写在仓库根，而生成的 C 里 `#include "lm_rt.h"`
  指向构建目录，`cc` 直接报 `lm_rt.h: No such file or directory`（干净基线上实测 RC=1）。现改为始终编译
  构建目录内的副本、再把用户可见的 `<stem>.c` 镜像出去。
- **GUI 文本只有 ASCII**（M6）：`lm_gui_text` 把非 ASCII 字节统统替换成 `?`，Lumen 写的界面一个字的中文都显示不出来。
  新增 Xft 可选后端（`dlopen("libXft.so.2")` + `libXrender.so.1`，不新增链接依赖）：`XftDrawStringUtf8` 原样渲染
  UTF-8，`XftTextExtentsUtf8` 求宽度，两档字号（14 / 19 px），字体 `Noto Sans CJK SC` → `sans-serif` 回退；
  Xft / XRender 不可用时回退原 X11 核心字体路径（实测回退版与 v0.11.0 截图**整窗 0 像素差**）。
  `LUMEN_GUI_NO_XFT=1` 可强制回退。
- **LSP 的 import 只在同目录找**（S21c）：`load_imported()` 只做 `dir.join(rel)`，而编译器侧 `loader` 早就按
  `lumen.toml` 的 `[deps]` 依赖根解析。带 `[deps]` 的工作区里源码能编过、编辑器里却满屏"找不到定义"。
  解析优先级改为「同目录 → 向上找最近 `lumen.toml` 的 `[deps]` 根」，与编译期同口径；找不到仍返回空结果。
- **验收链"构建 release、验收 debug"**：`dev/verify-all.sh` 先 `cargo build --release`，随后却用
  `FAST=1 ./verify.sh`（debug 二进制）验收，发布产物从未被端到端验证过。已改为验收 release 产物，CI 同步；
  `fastcmp.sh` 改为 release 优先（原来只认 debug）；`package.sh` 补标签版本闸门与二进制内嵌版本闸门（不一致 exit 4）；
  `guard.sh` 补基线口径一致性告警（基线 `rounds` 与当前不符时提示"可能不可比"，但不放宽门槛、不改退出码）。

### 新增闸门

- `tests/builtin_selfhost_parity.rs`：断言 `selfhost/codegen_part.lm` 的内建映射与 `lumen/src/builtins.rs` **逐条**
  对齐（名字 + C 符号名），反向查陈旧条目，并核对 `compiler.lm` 与 `codegen_part.lm` 同步。这条锁住本轮最严重的那类错误。
- `selfhost/bootstrap.sh` 第 6 步「框架内建冒烟」：拿 `lumenc2` 编 `selfhost/fixtures/framework_smoke.lm`（gui/net/sys 内建），
  断言 9 个具体运行时符号与前缀齐全、并 `cc` 出二进制。原来第 5 步只对照 `examples/*.lm`，而那些示例不用框架内建，拦不住。
- `tests/uninit_struct_local.rs`、`tests/single_tu_cache.rs`（7 例）、`tests/lsp_import_deps.rs`（4 例 + 8 个纯函数单测）、
  `tests/gui_xft.rs`（缺 Xvfb/Xft 时明确 skip 并打印原因，不静默当过）。

### 推送后补的一处（CI 拦住的老问题）

- **运行时里 `lm_val` 函数用 `return;` 返回，新 GCC 直接判错**：推上去的第一次 CI 红在
  `tests/barr.rs` 的 `barr_three_modes_agree`，但真正的错误是 C 编译 —
  `error: 'return' with no value, in function returning non-void [-Wreturn-mismatch]`。
  运行时里有 10 处 `if (!W) return;` / `if (n <= 0) return;` / `if (ms <= 0) return;` 落在返回
  `lm_val` 的函数里，全部改为 `return Vvoid()`（语义不变）。本地 gcc 11 只把这条当 `-Wreturn-type`
  警告，所以本地一直是绿的——**这是 v0.11.0 的框架运行时第一次被 CI 编译**（v0.11.0 的两个提交本轮才推到
  origin），不是本轮七个包引入的回归。`selfhost/rt.c` 已同步重生成。

### 验收（本次实跑）

- `cargo test --offline`：**181 passed / 0 failed**（43 个测试二进制；3 个 `#[ignore]` 是既有 JIT 逃逸反例）。
- `./selfhost/bootstrap.sh`：固定点 **C1 == C2 逐字节**（193,954 字节 C）、21 示例全 OK、**第 6 步框架冒烟通过**。
- `./verify.sh`（release 产物）：解释档 21/21、编译档 21/21。
- `./bench/fastcmp.sh`：一致 55、按设计跳过 7、**问题：无**。
- `./dev/verify-framework.sh`：**34/34 PASS**（GUI 截图 PIL 断言 + HTTP curl 断言）。
- `./bench/guard.sh`：九内核全部在 25% 容差内（`fib −0.3% / loop −0.1% / sieve +2.0% / arr −1.0% / float +0.3% /
  map +0.8% / sort +0.8% / struct +6.8% / matmul −0.2%`）。本轮按 `dev/ORG.md` 纪律重录过一次基线：
  首次跑红（`arr +299.1%` / `struct +409.5%`），干净基线树同机复跑同样红（`+311.1%` / `+402.9%`），
  交替 A/B 5 次中位数显示合并树比干净基线**快 1.7% / 1.1%**——判为历史漂移（旧基线记于 v0.6.0）而非本轮回归，
  据此重录；**未放宽容差、未删检查项**，并把"`arr`/`struct` 相对 v0.6.0 慢约 4 倍"作为 S25 记入 `dev/BACKLOG.md`。
- 中文界面像素证据（Xvfb + PIL，区域 x15–230 / y25–55）：Xft 版前景 **694** 像素、bbox `[22,25,133,41]`、中文宽度 114 px；
  `LUMEN_GUI_NO_XFT=1` 回退版前景 **216** 像素、宽度 108（中文退化为 15 个 `?`）；回退版与 v0.11.0 基线整窗差 **0** 像素。

### 已知边界

- Xft 只有两档字号，字体家族写死 `Noto Sans CJK SC` → `sans-serif`，缺字不补字形，不支持 emoji/彩色字形。
- LSP 只做单级 `[deps]` 根解析，未递归传递依赖根（与 `loader::resolve_import` 当前口径一致）。
- 自举编译器的"未知名字"报错**没有行号**：selfhost AST 不保留 token 位置，线程化位置需侵入式改 parser/AST 并危及
  自举固定点，判定风险过大未做。
- 解释档仍无 GUI；HTTP 仍无 keep-alive / chunked / TLS。

## [0.11.0] - 2026-12-20（Wave-8，当日第四轮）

**内置图形与服务框架**：GUI、TCP、系统原语沉进运行时，语言侧 10 个模块 + 3 个演示应用。目标不是「能画一个窗口」，而是**不装任何第三方依赖就能写出一个带界面的服务**——`apps/consoled` 就是这句话的证明：一个进程里 HTTP 服务、GUI 看板、后台采样线程同时在跑。

### 新增

- **GUI 原语 13 条**（`gui_open/gui_close/gui_clear/gui_fill/gui_stroke/gui_line/gui_circle/gui_text/gui_text_width/gui_present/gui_poll/gui_size/gui_should_close`）：X11 后端，**首次 `gui_open` 才 `dlopen("libX11.so.6")`**，所以没有 X11 的机器照样编译、照样跑非 GUI 程序；双缓冲（Pixmap + `XCopyArea`），`gui_open` 内循环等 `MapNotify` 才返回（窗口管理器 reparent 是异步的，不等就会丢第一帧），`gui_poll` 收到 `Expose` 时自动重铺最后一帧再报事件。事件打包 `type<<56 | key<<48 | x<<24 | y<<24`，对外事件号：1 键盘按下 / 2 鼠标按下 / 3 鼠标松开 / 4 移动 / 5 曝光 / 6 尺寸变化 / 7 关窗请求。文本走 X11 核心字体，**只支持 ASCII**。
- **网络原语 8 条**（`net_listen/accept/connect/send/recv/close/timeout/peer`）：POSIX socket + `SO_RCVTIMEO`，`net_accept` 配 `net_timeout` 可以做可停止的服务循环。
- **系统原语 14 条**（`sys_mkdir/remove/rename/list/is_dir/size/mtime_ms/cwd/sleep_ms/mono_ms/pid/hostname/setenv/timefmt`）+ `append_file_ok`。
- **三档一致**：解释档实装 `net_*` / `sys_*`（Rust 标准库），GUI 在解释档 `gui_open` 返回 -1 并在错误槽写明「图形原语只在 C 后端实装」；Windows 是明确报错的桩，不是静默零值。`builtins.rs` 单一来源表 65 条，`tests/builtins_table.rs` 5 项断言全绿。
- **语言侧 10 个模块**：`std/gui.lm`（`UiRect`/`UiEvent`/`UiTheme` + 27 个导出：几何、文字、图表 `gbars/gseries/ggauge/gspark`）、`std/widgets.lm`（`wg_titlebar/panel/label/button/progress/badge/kv/divider/table_head`）、`std/net.lm`（`ne_*` 11 个 + HTTP 客户端）、`std/http.lm`（`ht_*` 17 个：请求读取、路由、序列化、静态文件 + MIME + `..` 逃逸 403）、`std/path.lm`（`pt_*` 9 个）、`std/log.lm`（`lg_*` 9 个，级别/时间戳/尾部读取）、`std/config.lm`（`cf_*` 8 个，`[section]` 前缀 + 环境变量优先）、`std/rand.lm`（`rd_*` 6 个，确定性 LCG）、`std/task.lm`（`tk_*` 11 个：周期调度器 + `chan`/`shared` 线程池）、`std/app.lm`（`ap_*` 7 个：装机信息、uptime、横幅、状态 JSON）。
- **三个演示应用**：`apps/widget-gallery`（控件画廊 + `run.sh`）、`apps/http-lab`（`/health`、`/static/*`、`POST /echo`、畸形请求 400/413/431 全覆盖）、`apps/consoled`（HTTP 服务 + GUI 看板 + 采样线程 + 日志/配置/path/task 全家桶，`--headless` / `--requests N` / `--seconds N`）。
- **`dev/verify-framework.sh`**：一键编译 12 个程序、跑 6 个断言式自测、Xvfb 上真实开窗并用 PIL 做「画面非单色」统计断言、consoled 与 http-lab 的 curl 断言、`/static/../etc/passwd` 必须 403。

### 修复（都是本轮实测逼出来的，不是纸面推演）

- **`read_file` 读 `/proc`、`/sys` 恒为空**：`read_entire` 只按 `stat` 报的 `st_size` 申请缓冲，伪文件报 0 字节，于是读到空串——`consoled` 的内存占用一直显示 0%。改为按块读到 EOF（保留 `st_size` 只作容量提示）。
- **增量编译缓存不跟踪运行时头（最阴的一个）**：`gui_*` 这类 `static inline` 内建是编进每个模块 `.o` 的，但 manifest 的命中条件只看模块源码哈希 / cc 参数，**改了运行时却命中旧 `.o`**，表现为「改了代码没生效」。manifest 升到 v2，新增 `rt` 字段（`lm_rt.h` + `rt.c` 的内容哈希）参与命中判定。
- **错误槽粘滞导致「读成功被当失败」**：`net_accept` 超时、`gui_poll` 空转都会留下错误，`lg_read_tail` / `cf_load` 拿 `has_error()` 当读失败判据，于是看板日志区一片空白、配置加载误报。统一改成「`clear_error()` → 读 → `has_error()`」。
- **`std/string.lm` 的 `substr` 严格越界**：`hi > #s` 直接返回空串并写错误槽，`substr(line, 0, 96)` 把 65 字符的日志行切成空串——同样是看板空白的原因之一，调用侧改为先夹长度。
- **GUI 事件号与文档不一致**：运行时把 X11 原始事件号直接当对外事件号（KeyPress=2、ButtonPress=4），与契约的 1/2/3/4 错位。现按契约映射，键盘松开不对外报，鼠标按下/松开带按钮号。
- **`WM_DELETE_WINDOW` 永远收不到**：`LmXClientEv` 照按键事件的布局写，`data[0]` 读在错误偏移，关窗请求永远匹配不上，点窗口关闭按钮没反应。按 `XClientMessageEvent` 真实布局修正，`kind=7` 现在可端到端复现（自写的 `sendclose` 投递 → 进程干净退出）。
- **`tests/stdlib.rs` 的黄金对拍守门**：新增 `SELF_ASSERT` 豁免表（9 个自断言示例：输出含 cwd / 主机名 / 时间戳 / 线程调度顺序，天然没有稳定黄金输出），并保留「豁免项必须存在对应文件」的僵尸条目检查。

### 验收（本次实跑）

- `cargo test --release`：全部测试二进制绿（含 `builtins_table` 5 项、`stdlib` 2 项、`version` 校验 0.11.0）。
- `dev/verify-framework.sh`：编译 12 个程序 + 自测 6 个 + GUI 4 张截图 + HTTP 13 项断言，全绿（输出见 `dev/waves/2026-12-20-wave8.md`）。
- GUI 截图像素统计：widget-gallery `1000×660`，RGB 标准差 `[32.7, 22.0, 51.4]`；consoled 看板 `980×620` 同上非单色。
- HTTP 实测：`/health` 200、`/api/status` 200（含 pid/uptime/cpu/mem）、`/api/metrics` 200、`/api/logs?n=3` 200、`POST /api/log` 200 且 body 落到日志文件、`/nope` 404、`/static/../etc/passwd` 403。

## [0.10.1] - 2026-12-20（Wave-7 收尾补丁）

测试夹具修复，**二进制与语言语义无任何变化**（发行包只多出本条目与 `tests/` 源码）。

### 修复

- **LSP 跨文件测试在 CI 上假红**：`lumen/tests/common/mod.rs` 的 `tmp_dir()` 只按进程号命名，同一测试二进制里的全部用例共用同一个临时目录；`lsp_hover_cross_file.rs` 的 10 个用例并发往同名文件写夹具，别的用例的 hover 请求可能撞进 `fs::write` 的「先截断、后写入」空窗，读到半个文件，症状是 import 来的类型表凭空消失（`p.tag` / `p.head.r.x` / `arr[0].x` / `d.y` 退回「未知类型」）。本地快盘 20 次 + 单核强制造争 5 次都没复现，GitHub runner 上 10 个用例里稳定红 4 个。
  修法：`tmp_dir()` 改为「进程号 + 原子自增序号」，每个用例一个独立目录；夹具落盘改「写 `.tmp~` 再 `rename`」的原子替换，读侧永远不会看到半截文件。

### 验收（本次实跑）

- `cargo test --offline`：157 passed / 0 failed（同 v0.10.0）
- LSP 三个测试文件 `lsp_hover_cross_file` 10/10、`lsp_definition` 4/4、`lsp_rename` 16/16

## [0.10.0] - 2026-12-20（Wave-7，当日第二轮）

Wave-7：3 个 Rust 代码工作包（S17 / S21b / S3c2 收窄版）+ 工程健康 + 官网 v0.10.0 并行，Rust 程序员当日 3 名（依据：排队区真正「文件互不重叠、彼此不依赖对方产出」的实质包只有三个，S4 与 P1 抢 `rt.rs`、S6 依赖 P1/P2 的口径、S9/S10 受设计面与机器限制）。刻薄项目经理在干净基线 `3ae99f6` 上逐包独立复跑：五包零阻断，两条必修（M1 缺失分支文案缺路径、M2 IIFE 静默零兜底）由总管在合并时修掉。派单见 `dev/waves/2026-12-20-wave7.md`，审查原文见 `dev/reviews/2026-12-20-wave7.md`。

### 新增

- **`io_error_code()` 内建**：只读返回上次非致命 I/O 失败的原因码——`0` 无错误、`2` 不存在（ENOENT）、`13` 权限不足（EACCES）、`21` 是目录（EISDIR）、`1` 其他失败。解释档 / 默认 C 后端（多段）/ `--legacy` 三档同码；`clear_error()` 同时清零原因码；进 `builtins.rs` 单一来源表，并同步 `selfhost/codegen_part.lm` 的内建表（自举固定点保持）。
- **`std/fs` 报错按原因分级**：`read()` 四类文案统一带路径——`fs.read: 文件不存在: <path>` / `fs.read: 权限不足: <path>` / `fs.read: 是目录，不是文件: <path>` / `fs.read: 读取失败（原因码 N）: <path>`；`append()` 读失败时不再发起写、错误槽保留读的原因，写失败报写的原因。**文案变更**：缺失分支补上了 `<path>`（v0.9.0 及以前是裸 `fs.read: 文件不存在`），`std/examples/expected/fs_demo.out` 与该示例的边界断言同步更新。
- **LSP `hover` 跨 import**：字段链 `p.x` / `p.x.y` / `arr[i].x` / `m["k"].x` / `f().x` 的任意一跳，其结构体定义位于 `import` 进来的文件（含两层传递 import）时，现在给出真实字段类型而不是「未知类型」；带 canonical uri 环保护（A↔B 互相 import 不死循环、不 panic）；`chan<T>` / `future<T>` / `shared<T>` 的 `send` / `recv` / `close` / `is_closed` / `len` / `get` / `load` / `store` / `fetch_add` / `compare_exchange` 给出真实签名。拿不到类型仍显示「未知类型」，不臆测。回归 `lumen/tests/lsp_hover_cross_file.rs`（10 用例）。
- **闭包 env 生命周期（S3c2 收窄版）**：新增 `LUMEN_JIT_ENV_STATS=1` 进程级统计开关，正常退出时向 stderr 打印 `env: alloc=N free=M bytes=A`；env 缓冲改为「16 字节头部记负载长度 + 负载」的布局，释放时按头部还原。**可证明安全的窄情形**——闭包字面量直接作被调者 `(function(x) … end)(3)`——调用返回后立即归还 env；会逃逸的形状（绑定名、进容器/结构体字段、作实参/返回值、句柄重绑）一律不释放，保持「泄漏上界 `8*nslots` 字节/次创建」并在 `docs/closure-env-lifetime.md` 写清所有权模型、逃逸点清单与将来做 GC/引用计数需要的前提。
- **性能护栏结构化产物**：`./bench/guard.sh --json <path>` 输出九内核 `{median_ms, baseline_ms, ratio, pct_over, over_threshold, checksum_ok}` 与 `overall` / `exit_code`，供每日留档与次日比对；`--tolerance` / `--update` / 退出码语义不变。CI 把护栏日志与 JSON 用 `actions/upload-artifact` 归档（`guard-report-<run_id>-<sha>`）。

### 修复

- **`lumen version` 报旧版本号**：`lumen/src/main.rs` 自己硬编码了一份版本号，v0.8.0 / v0.9.0 两次升级都漏改，`lumen version` 一直输出 `0.7.0`。现在 `lumen::VERSION` 直接取 `env!("CARGO_PKG_VERSION")`、`main.rs` 引用它，新增 `lumen/tests/version.rs` 把「Cargo 元数据 == 库常量 == `version`/`--version`/`-v` 三条 CLI 输出」钉住。
- **读目录时 `read_entire` 空指针解引用**：`ftell` 对目录返回 `LONG_MAX` 哨兵，`malloc` 失败后仍写 `buf[0] = 0`（崩溃的预存隐患，Wave-7 做 I/O 分级时暴露）。现在先 `stat(2)` 判目录并置 `EISDIR`，`malloc` 失败也走返回 NULL 的失败路径，不再解引用。
- **IIFE 合成函数查不到时的静默零**：JIT 代码生成的 IIFE 分支此前在合成函数名缺失时回落到常量 `0`（一次调用被静默编译成 0 结果）。现在改为生成一条响亮的中止调用（`lumen_jit_iife_unmapped`：stderr 报内部错误 + `exit 1`），并保留扫描层的既有兜底（判否即整只退回解释）。审查确认当前无可触达路径，属防御性加固。

### 工程

- **`bench/guard.sh --json`** + **CI 护栏归档**（见上）。
- **官网 v0.10.0 区块与交互**：白底为主、红色点缀、MiSans 自托管可变字体；新增 v0.10.0 区块（三条能力，不含未经实测的性能数字）；搜索框 `/` 聚焦、Esc 先清空再关闭；`prefers-reduced-motion` 关停过渡；代码块横向滚动不撑破布局。全站无外部 CDN 引用（复核：外部加载资源 0 条）。

### 验收（本次实跑）

见 `dev/waves/2026-12-20-wave7.md` 的「验收」小节与本仓库 CI。

## [0.9.0] - 2026-12-20（Wave-6）

Wave-6：3 个 Rust 代码工作包（S15 / S3c / S21 收窄版）+ 工程闸门 + 官网 v0.9.0 并行，Rust 程序员当日 3 名（依据：真正文件互不重叠且有实质改动的包只有三个）。刻薄项目经理在干净基线 `2e4889b` 上逐包独立复跑：w6p1 / w6p2 / w6p3 / w6ui 通过，w6sys 打回一条必修 M1（`fastcmp.sh` 把 7 个按设计不可原生构建的语法 fixtures 当成真实失败），修掉 M1 后合并。派单与收工记录见 `dev/waves/2026-12-20.md`，审查原文见 `dev/reviews/2026-12-20-wave6.md`。

### 新增

- **墙钟内建 `time_ms()`**：返回 Unix 纪元毫秒（Linux `clock_gettime(CLOCK_REALTIME)`，Windows `GetSystemTimeAsFileTime`）；进 `builtins.rs` 单一来源表、解释档、C 后端 `rt.rs`（经 `sync_rt.py` 同步到 `selfhost/rt.c`）与 `selfhost/codegen_part.lm` 的内建映射，默认 C、`--legacy`、自举编译器三条路径一致。
- **解释档时钟源**：纯解释档（`run_capture` / `lumen run` 的解释路径）现在支持 `extern fn clock(): int64`（进程 CPU tick），`std/time` 的 `now_sec` / `ms_since` / `elapsed_str` 在解释档可跑，不再被明确拒绝。
- **`std/time` 墙钟 API**：`wall_now()` / `wall_ms_since(t0)` / `wall_elapsed_str(t0)`（`S.MMMs` 格式，回拨时钳 0），与 CPU 时钟 API 分列；`docs/std.md` §2.8 同步，`sleep`、日期/星期/时区格式化仍不做。
- **闭包 JIT 阶段三**：`build()` 改为单次深克隆 `Program`，消除「副本的副本」导致的裸地址错配；闭包体内可再次调用同外层作用域提升出的闭包（A→B、A→B→C 链、循环体内创建后调用），新增 `CapTy::EnvPtr` 句柄捕获，仍走直接 `FuncRef`、不引入 `call_indirect`；只声明不调用的闭包不再生成合成入口。容器捕获、闭包进容器、跨函数传递、句柄整体重绑仍安全退回解释。回归 `lumen/tests/jit_closure3.rs`（9 形状三档逐字节一致）。
- **LSP hover 语义补齐**：`. ` 前的后缀链逐段求类型——`f().x`（用户函数返回结构体）、`arr[i].x`、`map[k].x`、`arr[i].x.y` 多段；无注解局部可从结构体 / 数组 / 映射字面量与函数返回、索引结果推断；作用域改为按位置分层的块级精确查找，同名遮蔽命中内层、出块回退外层，闭包形参可遮蔽。拿不到仍是「未知类型」，不臆测。回归 `lumen/tests/lsp_hover_scope.rs`（11 用例 / 14 断言）。
- **官网与 README v0.9.0**：新增 `#v090` 版本区块（五张卡片）、版本标记全站同步、README 补「CPU 时钟 vs 墙钟」示例。

### 修复

- **`bench/fastcmp.sh` 两处闸门缺陷**：缺 debug 二进制此前被 `|| continue` 吞掉、可输出「一致 0 个；问题:无」并 exit 0；对拍问题记入 `bad` 但恒 exit 0。现在缺产物与非零问题均非零退出；同时对 `grammar-tests/valid/` 中 7 个按设计不可原生构建的纯语法/类型 fixtures 显式跳过并打印原因（跳过不是失败）。
- **`lm_parfor` 线程函数签名与新 GCC 兼容**：`selfhost/rt.c`（真源 `rt.rs`）的线程启动例程参数由 `void (*)(void*)` 改为 `void* (*)(void*)`，`codegen` 生成的 `lm_pf_*` 同步改为返回 `void*`（`return NULL;`）；修复 ubuntu 新 GCC 下把不兼容函数指针当错误、导致 CI `barr_three_modes_agree` 红的问题。
- **`scripts/package.sh`**：`--tag` 位于末位时不再因 `set -u` 未绑定变量报错，缺参统一 exit 2。

### 工程

- **CI**：Linux job 补 `bench/fastcmp.sh` 对拍步骤（原先只在本地验收脚本里跑）；`bench/AB-PLAN.md` 记录干净基线树 vs 合并树的交替采样方案与 `--update` 触发条件。
- **护栏**：合并后单轮 `./bench/guard.sh` 九内核全部在 25% 容差内（fib 3.719 / loop 59.467 / sieve 5.495 / arr 7.875 / float 10.749 / map 2.606 / sort 6.881 / struct 4.446 / matmul 7.342 ms），无回退；A/B 重录决定另记系统优化报告。

### 验收（本次实跑）

- `cargo build --release --offline` 通过；`cargo test --offline` **142 passed / 0 failed**（34 个测试目标）。
- `./selfhost/bootstrap.sh`：固定点成立（C1 == C2），21 个示例输出与黄金值一致。
- `FAST=1 ./verify.sh`：解释档 21/21、编译档 21/21。
- `./bench/fastcmp.sh`：一致 55 个、跳过 7 个（设计性不可构建）、问题 0，exit 0。
- `./bench/guard.sh`：九内核全部通过（数字见上）。

## [0.8.0] - 2026-12-19（Wave-5，当日第二轮）

Wave-5：3 个代码工作包（S12 / S19 / S14+S16）+ 工程闸门（S18）+ 官网站内搜索并行开发，刻薄项目经理在干净基线 `a4ce05d` 上逐包独立复跑（五包全部通过，其中 w5p3 附带一条预存在缺陷的复现证据），总管合并后自己修掉该缺陷并补回归。派单与收工记录见 `dev/waves/2026-12-19-wave5.md`，审查原文见 `dev/reviews/2026-12-19-wave5.md`。

### 新增

- **LSP `textDocument/hover`**：`initialize` 声明 `hoverProvider: true`；变量与形参显示类型，用户函数显示签名（含 `->` 返回类型），内建名显示签名与 `builtins.rs` 的文档，`struct` 类型名显示字段摘要，结构体字段访问显示字段类型。位置换算沿用 `LineMap` 的 UTF-16 口径（中文、emoji 行正确）；非符号位置返回 `{"result": null}`，不 panic、服务继续。新增 `lumen/tests/lsp_hover.rs`（8 个用例，真实 JSON-RPC 管道会话）。
- **官网站内搜索**：`index.html` 增加纯前端搜索浮层——索引在加载时从 DOM 现算（78 条标题与关键段落），中文子串匹配，`/` 聚焦、↑↓ 选择、Enter 跳转（带 sticky 导航偏移补偿）、Esc 关闭并回填焦点；`role="dialog"`、`aria-expanded`、`aria-current` 与 skip-link 一并补上。零外链、零第三方脚本、零网络请求。
- **`scripts/package.sh` 真闸门**：非 Linux / 非 `x86_64` 默认拒绝（打印实际 `uname` 值，`--force-platform` 可显式覆盖并告警）；缺 `gh` 或离线时专用报错（exit 5）；`--tag` 校验标签存在且与 HEAD 一致、工作树干净，不一致分别 exit 4 / exit 6。所有闸门都有构造式负向实测记录。

### 修复

- **`--legacy` 结构体数组段错误（本轮审查发现的预存在缺陷）**：`local a: Point[] = []; push(a, …)` 在 `--legacy` 下运行时 SIGSEGV（exit 139），解释档与默认 C 后端正常。根因：legacy 把 `P[]` 声明初始化为通用装箱 `T_ARR`，而 `push` 仍被路由到紧凑结构体数组的槽位路径 `lm_sarr_push_slot`，在 `T_ARR` 值上错解 `u.sa`。修法：紧凑 SARR 布局只在 `fast`（默认多段）后端登记，legacy 一律退回通用装箱数组；`lumen/tests/struct_array.rs` 增加「空字面量起步 + 扩容 + 结构体字段里的空数组」三档回归（共 8 种形状）。
- **三个非致命文件内建的错误文案三档统一**：解释档此前会带 Rust `io::Error` 的 ` (os error N)` 尾缀，C 侧 `strerror(errno)` 不带。现在统一为 C 侧口径，`read_file_ok` / `write_file_ok` 的 `last_error()` 文本在解释 / 默认 C / `--legacy` 三档逐字节一致；既有 fatal `read_file` / `write_file` 的文案与退出码零变化。新增 `lumen/tests/fs_error_text.rs`。

### 重构

- **内建名单收敛为唯一真源**：`BuiltinSig` 增加 `c_name` 字段，`BUILTINS` 27 条逐条补齐；`codegen::builtin_c_name` 的 27 条 `match` 与 `jit::BUILTIN_NAMES` 的 27 条常量一并删除，改查 `builtins::find` / `builtins::names`。`tests/builtins_table.rs` 新增断言：`c_name` 非空、唯一、以 `lm_` 开头，且每个 C 符号都能在 `rt.rs` 里找到同名定义（扫描源码，原型声明不算）。改错一条 `c_name` 已实测判红。

### 已知限制（本轮新增/仍存在）

- hover 只做词法层推断：`f().x` / `arr[i].x` 的 base 类型、数组与映射字面量的元素类型、闭包嵌套与块级遮蔽的精确类型都不猜；跨文件结构体字段不展开。
- 紧凑结构体数组布局只在默认后端启用，`--legacy` 一律通用装箱数组（语义一致、更慢）。
- `package.sh` 的真实联网 `gh release upload` 路径未实测；macOS / Windows 只有静态源码清单，未编译运行；净构建 / 增量构建 / `mm.lm` 峰值 RSS 的实测数字在 3 个并行 cargo 的负载下采集，绝对值不可直接与独占环境对比。
- 官网站内搜索为纯前端子串匹配，无分词 / 拼音 / 纠错 / 命中高亮；动态渲染的性能榜单元格文本未入索引；未在真实移动浏览器点验。
- 闭包 JIT 与 `bench/baseline.json` 的遗留项沿用 v0.7.0 记录（死入口剔除、env 回收、嵌套句柄调用、安静机器 A/B 重录）。

## [0.7.0] - 2026-12-19

Wave-4 三个代码工作包 + 系统健康 + 官网收口并行开发，刻薄项目经理在干净基线上逐包复跑（P1/P2/P5 通过，P3 闭环条件通过，P4 有条件通过，无打回项）。派单与收工记录见 `dev/waves/2026-12-19.md`，审查原文见 `dev/reviews/2026-12-19-wave4.md`。

### 新增

- **非致命文件内建**：运行时新增 `read_file_ok(path) -> string`、`write_file_ok(path, data) -> bool`、`file_exists(path) -> bool`。读失败返回 `""`、写失败返回 `false`，原因写进既有错误槽（`last_error()`），进程继续跑；`file_exists` 走 `stat`，不经过 shell。解释档、默认 C 多段编译、`--legacy` 单 TU、自举编译器四条路径同时认得这三个名字，`builtins.rs` 表与 `jit.rs` 的自由变量分类表同步。
- **`std/fs.lm` 真正返回失败**：`write` / `append` 返回真实 `bool`；`exists` 改走 `file_exists`（路径含单引号不再失效）；`read` 直接用 `read_file_ok`。`append` 仍是读改写、非原子，文件头与 `docs/std.md` 照实写明。旧的 `read_file` / `write_file` 保持原受控退出语义，既有程序行为零变化。
- **LSP 增量文档同步**：`textDocumentSync` 由 1 升为 2；`didChange` 同时接受全量替换与带 `range` 的增量编辑，位置按 LSP 规范以 UTF-16 码元换算（中文、emoji 代理对、CRLF 均覆盖）。越界 range 截断或忽略，不 panic、服务继续。新增 `lumen/tests/lsp_incremental.rs`：真实 JSON-RPC 会话下，连续 4 次增量编辑后的补全帧体与一次性全量替换逐字节一致。
- **闭包进 JIT 第二阶段（标量捕获）**：闭包体只引用标量（`int` / `bool` / `float`）外层变量、且只在声明它的函数体内被直接调用时，闭包升格为带隐藏 `env` 参数的合成函数，捕获值按声明时快照打包进 env 缓冲区，调用点直接调用。捕获容器、闭包进容器、跨函数传递仍安全退回解释。新增 `lumen/tests/jit_closure2.rs`；21 个示例的 `LUMEN_JIT_DEBUG` 集合改动前后逐字节一致，只增不减。
- **性能护栏稳健口径**：`bench/guard.sh` 改为每内核跑 5 个子轮（`--rounds`）× 每子轮 3 次（新参数 `--repeats`），子轮取最小值、再对子轮最小值取中位数作为读数；25% 硬门槛不变，`--tolerance` 未放松。新增方差标注（`CV%`、上抬带 `band%`、`[高方差]` 标签，分类阈值写进 `bench/BENCH.md`），`--update` 会把 `repeats` / 方差字段一并写进基线；新增 `--help`。

### 修复 / 清理

- **删掉误提交的旧副本 `lumen/src/lib.rs.orig`**：v0.4.0 时代的残留文件（版本号还停在 0.4.0，且缺少 `builtins` / `manifest` 两个模块声明），仓库内无任何引用，Wave-3 审查已点名建议单独删除。

### 已知限制（本轮新增/仍存在）

- 三个新内建的错误原因文案三档不完全一致：解释档尾部带 Rust 的 `(os error N)`，C 侧 `strerror` 不带；探针只断言错误槽非空，不锁原因全文（既有 fatal 内建同口径，非本轮引入）。
- `fs.read` 对「文件不存在」以外的 I/O 失败仍沿用 `fs.read: 文件不存在` 文案，原因原文被覆盖。
- 闭包 JIT 仍有四类缺口：无引用合成入口未剔除、env 缓冲区不回收、闭包体内再调闭包（嵌套句柄）仍退回解释、解释器 ↔ JIT 的闭包值封送未扩。
- `bench/baseline.json` 本轮**未**重录：审查指出存量基线偏乐观（人为 +30% 的 `map` 对存量基线只有 +12.7%，未越 25%）。按 `dev/ORG.md` 纪律，需安静机器上干净树 / 合并树各 ≥5 次 A/B 后再决定是否 `--update`，禁止用 `--tolerance` 放水。
- `scripts/package.sh` 仍无显式离线 / 非 x86 闸门与专用诊断；跨平台问题只有静态源码证据，未在 macOS / Windows 实编译。

## [0.6.0] - 2026-12-18

Wave-3 七个工作包并行开发，刻薄项目经理逐包独立复核（P4 的 `std/time.lm` 被打回、由总管修掉编译器侧阻塞项后重新放行）。审查记录见 `dev/reviews/2026-12-18-wave3.md`。

### 修复

- **`bool[]` 元素读写三档打通**：运行时 `lm_push` / `lm_idx_get` / `lm_idx_set` 补齐 `T_BARR` 分支，代码生成补 `for..in` 遍历 `bool[]` 的特化路径。此前结构体字段上的 `bool[]` 在默认 C 后端报「push 的第一个参数必须是数组」、在 `--legacy` 报「该类型不支持下标赋值」，只有解释档正确。`std/map.lm` 的 `used` 槽由 `int[]` 0/1 顶替改回原生 `bool[]`。
- **多段编译 extern 包装重复定义**：分模块编译时每个 `.c` 都带一份 `lm_ext_x` 定义，多模块 + `extern fn` 链接报 `multiple definition`；现改为第一个模块出唯一一份定义、其余模块只出原型声明（`codegen::generate_fast_module_owning`）。
- **`lumen/tests/stdlib.rs` 示例收集口径收紧**：无黄金输出的示例不再被静默跳过，必须显式列入 `NATIVE_ONLY` 豁免表（目前只有 `time_demo`），否则测试直接判失败；豁免表里的僵尸条目同样判失败。

### 新增

- **`[deps]` 传递性依赖**：依赖自己的 `lumen.toml` 也会被读取。顺序为先直接依赖（按声明顺序）、再按层序 BFS 展开间接依赖；去重键是规范化绝对路径（同名不同工程不会互相顶掉），先到先得；成环报错并给出完整环路径；依赖目录没有 `lumen.toml` 当叶子处理。
- **标准库第三批 `std/fs.lm` / `std/time.lm`**：`fs.read/write/append/exists/join/lines`、`time.now_sec/ms_since/elapsed_str`。
- **内建函数名单单一来源**：新增 `lumen/src/builtins.rs` 一张表（名字 / 元数 / 参数类型 / 返回类型 / 说明），checker 的类型判定、解释器的内建识别、LSP 补全三处都从表读；`checker::builtin_names()` 签名与输出不变。附带一致性测试：往表里加名字却不实现，测试会红。
- **闭包进 JIT（第一阶段）**：零捕获闭包 + 直接调用（`local f = function (x: int) -> int …; f(3)`）进入 JIT；有捕获、存进容器、跨函数传递的闭包仍安全退回解释。设计与后续阶段见 `docs/JIT-CLOSURE.md`。
- **`verify-all.sh` 接入性能护栏**：全量验收从 5 项变 6 项，`SKIP_GUARD=1` 可跳过但会明写「护栏被跳过」且不算通过；`scripts/package.sh` 补前置工具检查、`--tag` 存在性校验、包内条目复验与 `SHA256SUMS` 自验；CI 增加 `jq` 预检。
- **官网与 README**：移动端导航、代码块一键复制、滚动目录高亮、`prefers-reduced-motion` 降级、焦点可见与跳转链接；正文灰字对比度从 3.48 提到 4.83（白底，WCAG 公式实测）。

### 已知限制

- `fs.read` / `fs.write` / `fs.append` 的 I/O 失败仍走运行时受控 `fatal`（关系不是崩溃，但 `.lm` 层接不住）；`fs.exists` 靠 `exec("test -e …")` 走 `/bin/sh`，路径不能含单引号。需要运行时补一对「返回错误码而不退出」的文件内建才能收口。
- `time` 是 CPU 时钟（libc `clock()`），不是墙钟；纯解释档没有时钟源，计时用例只在 JIT / C 后端可跑。
- 内建表之外，`codegen.rs` 的 `builtin_c_name` 符号映射与 `jit.rs` 的内建手抄名单仍未并入同一张表。
- 闭包 JIT 只覆盖零捕获直接调用；嵌套闭包调用（闭包体内再调闭包）与闭包作为实参/返回值仍退回解释。
- `T_SARR`（结构体数组）槽位写回路径未纳入本批回归。

## [0.5.0] - 2026-12-18

Wave-2 五个工作包并行开发、刻薄审查全部通过后合并。审查记录见 `dev/reviews/wave-2-review.md`。

### 新增

- **用户定义遮蔽内建**：查找顺序统一为「局部变量/闭包 → 顶层用户函数 → extern → 内建兜底」，调用表达式、标识符当值、checker 签名判定三处口径一致。修掉 `std/string.lm` 的 `substr` 越界在解释档与 C 后端行为分叉的老问题。副作用：遮蔽后**没有**访问原内建的语法，要用就先改个函数名。
- **标准库第二批**：`std/map.lm`（string→int 开放寻址哈希表，线性探测 + 32 位乘法哈希，负载因子 >0.7 双倍 rehash，删除做 Knuth 向后压缩）、`std/set.lm`（int 集合，排序数组 + 二分，union/inter 双指针）、`std/json.lm`（转义与序列化原语）。三个示例三档（解释 / 编译 / golden）逐字节一致。
- **`lumen lsp` 重命名与范围格式化**：`textDocument/rename`（函数 / 类型 / 局部 / 形参，跨 import 文件返回多 uri edits；拒绝关键字、内建、`main`、非法标识符、非标识符位置；同作用域与顶层冲突检测）、`textDocument/rangeFormatting`（只改请求范围内的整行，范围外字节零改动）。`initialize` 如实声明两项能力。
- **`lumen.toml` 的 `[deps]`**：`import "math.lm"` 同目录找不到时，按 `[deps]` 声明顺序在依赖根目录下找；相对路径按 lumen.toml 所在目录解析；dep 不存在报错并指明依赖名；循环 import 与重名检测沿用原逻辑。
- **增量缓存 manifest 落盘**：`.lumen-build/<产物名>/manifest.json` 记录模块源码的 FNV-1a 64 内容哈希、目标 `.o`、cc 参数与 cc 名；命中条件全一致才跳过 cc；manifest 缺失 / 损坏 / 版本不符一律全量重建且不 panic。
- **性能护栏**：`bench/guard.sh`（v2 九内核 × 多轮中位数，默认 25% 容差，超阈值或校验和漂移 exit 1，`--update` 重写 `bench/baseline.json`）。CI 上以 60% 容差、`continue-on-error` 只做趋势观察。

### 修复

- **CI 徽章与官网对 LSP 能力的过期表述**：README / index.html 仍写"没有重命名、range 格式化"，与本轮实现矛盾，已按现状改写。

### 已知限制

- C 后端 `bool[]` 元素赋值缺 `T_BARR` 分支（`lm_idx_set`），`std/map.lm` 的 `used` 槽因此用 `int[]` 0/1 顶替；编译器侧待修。
- 依赖目录里若有自己的 `lumen.toml`，`[deps]` 不递归读取（传递性依赖未做）。
- `--legacy` / `--emit-c` 单 TU 路径未接入 manifest，仍走内容比对 + 时间戳。
- LSP 仍是全量文档同步，无增量同步。

## [0.4.0] - 2026-12-18

Wave-1 五个工作包并行开发、刻薄审查后合并。审查记录见 `dev/reviews/wave-1-review.md`。

### 新增

- **`?` 短路错误传播运算符**：`local v = read_num()?;` / `f()?;`。错误槽非空则按当前函数返回类型的零值提前返回，错误槽保留给调用方；支持 `int/int32/int64/float/bool/string/数组` 零值，结构体等无自然零值类型在检查期拒绝（E3020）；函数体外使用报 E2008，过程函数里作用于非 void 值报 E3021；解释档与 C 编译档逐字节一致，含 `?` 的函数不进 JIT（回退解释）。
- **`lumen fmt` 行内空格规范化**：在缩进/行尾/空行之外，按 lexer token 位置规范化运算符、逗号、括号、注释前间距；token 覆盖不全的行整行跳过；幂等，`--check` 语义不变。
- **`lumen lsp` 补全与跳转定义**：`textDocument/completion`（关键字/内建/函数/类型/形参/局部）与 `textDocument/definition`（同文件与跨 import 文件），位置按 LSP 的 0-based 行 + UTF-16 列换算。
- **标准库 `std/`**：`math.lm`（10 个）、`string.lm`（15 个，字节语义）、`list.lm`（10 个，按元素类型分函数），附示例与逐字节黄金输出、`docs/std.md`。
- **`lumen new <name>` 脚手架**：生成 `lumen.toml` / `src/main.lm` / `.gitignore`，目录已存在退出 1、非法工程名退出 2。
- **GitHub Actions CI**（`.github/workflows/ci.yml`）：Linux 上 build / test / 自举固定点 / `verify.sh` 四个独立 step，Windows 仅 release 编译冒烟。
- **发行打包** `scripts/package.sh`：产出 `dist/lumen-<version>-<triple>.tar.gz` + `SHA256SUMS`，包内含二进制、文档、示例、demo 与 `std/`。

### 修复

- **`fmt` 前缀 `#` 后被插空格**：`#([1,2])` 曾被格式化成 `# ([1, 2])`，规则顺序修正并补回归用例（Wave-1 审查发现）。
- **`fmt` 对"语法合法但检查期非法"用例的处理**：`grammar-tests/invalid` 里新增的 E3020 用例可被正常格式化，测试改为按词法/语法阶段区分断言。

### 已知限制

- `std/string.lm` 的 `len` / `substr` 与语言内建同名：解释档内建优先、C 后端用户函数优先，`substr` 越界分支的错误槽只在编译档生效（待编译器侧统一调用解析优先级）。

## [Unreleased]

## [0.3.1] - 2026-12-18

### 修复（压测工程 tbox：22528 行 / 131 编译单元暴露的三项）

- **编译档数组字面量读错数据**：`local a = [7,8]` 打成 `[1,7]`。修法：字面量按元素类型推断表示；调用点把形参类型传给实参；形参/局部入口加运行时归一化。
- **解释档字符串拼接丢字节**：`..` 改按原始字节拼接，与 C 后端 `memcpy` 对齐（此前逐字节重建中文会出现替换字节）。
- **改公共类型全量重编**：结构体描述符只在拥有者模块生成，其余模块出 `extern`；重编模块从 130 个 / 80.9 s 降到 2 个 / 3.5 s。

> 出处：README.md「v0.3.1 修了什么」；docs/ROADMAP.md「v0.3.1 · 压测后的三项修复」。

## [0.3.0]

### 新增

- **typed slots 默认后端**：标量局部变量与形参分配原生 C 变量（`int`→`i64`、`float`→`double`、`bool`→`int`），只在跨函数边界、进容器、调内建时装箱；`--legacy` 退回旧的 boxed 后端，供双后端对拍。
- **并发原语**：`spawn` 起 pthread；`chan` 是互斥量 + 双条件变量的 MPMC 队列；`shared` 是加锁单元；`parfor` 按 `cpu_count()` 分块到线程。
- **JIT**：解释器把标量函数（int/bool/float）编成机器码（Cranelift 0.115，`LUMEN_NO_JIT=1` 可关）；含闭包的函数自动退回解释执行，结果一致。
- **P0–P6 工程能力**：多文件输入；`import` + 依赖图（菱形去重、循环链路报错）；分单元编译 + 增量缓存；`module ... end` + `export` 命名空间；可恢复错误槽（`set_error` / `last_error` / `has_error` / `clear_error`）；按值捕获的闭包；`lumen.toml`、`lumen fmt`、`lumen lsp`。

### 验收基线（当时实测）

- `cargo test` 全绿；自举固定点一致；`bench/fastcmp.sh` 一致 54 个、问题:无；`FAST=1 ./verify.sh` 21/21 通过。

> 出处：lumen/README.md「typed slots：默认后端」「并发」「调用 C 库（FFI）」及路线表 M6；docs/ROADMAP.md 实施记录 P0–P6 与「验收基线」；stress/REPORT.md 标注编译器 v0.3.0（2026-12-09）。

## [0.2.0]

### 基线状态

- 单文件规模约 4 千行（自举编译器实测 4317 行）；多文件靠人工拼接，尚无命名空间。
- 已实现：Lexer / Parser；Checker（错误码 E3001–E3016）；单线程树遍历解释器；C 后端 + 运行时产出原生可执行文件；FFI（限原语与 string，含 int32/int64 宽度标注）；`spawn` / `future` / `chan` / `shared`；`parfor`；自举固定点验证通过。
- 代码库规模：Rust 编译器 11345 行（codegen 3092 / jit 1570 / rt 1507 / interp 1398 / checker 1162 / parser 884）。

> 出处：docs/ROADMAP.md 现状基线与里程碑表；lumen/README.md「尚未实现（路线图）」M1–M6 表；docs/Lumen-使用手册.md 抬头标注版本 0.2.0。

## [0.1.0]

> 仓库内未保留 0.1 的提交记录与 tag（git log 仅含 v0.3.1 起的三次提交），本节只列仓库文档能印证的早期基础部件，不补写未记录的功能明细。

- 手写词法分析器（`src/lexer.rs`）与递归下降语法分析器（`src/parser.rs`）。
- 类型检查器（`src/checker.rs`）与树遍历解释器（`src/interp.rs`）初版。
- AST → C 代码生成（`src/codegen.rs`）与内置 C 运行时（`src/rt.rs`），产出原生可执行文件。

> 出处：lumen/README.md「目录」表。
