# Changelog

本文件记录 Lumen 各版本的用户可见改动。条目只摘自仓库内 README.md、`docs/ROADMAP.md` 实施记录、git log 与配套文档；仓库未保留更早版本的提交明细。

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
