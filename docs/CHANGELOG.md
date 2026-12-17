# Changelog

本文件记录 Lumen 各版本的用户可见改动。条目只摘自仓库内 README.md、`docs/ROADMAP.md` 实施记录、git log 与配套文档；仓库未保留更早版本的提交明细。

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
