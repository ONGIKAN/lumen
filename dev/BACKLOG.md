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

## 排队（Wave 3 起，按序取用）

| # | 工作包 | 阻塞/风险 | 状态 |
|---|---|---|---|
| S11 | **运行时非致命文件内建**（`read_file_ok` / `write_file_ok` 之类返回错误码而不 fatal），`std/fs.lm` 的 `write/append` 才能真返回 `false`，`exists` 才能不借 shell | 要同时改 `rt.rs`、interp、checker、codegen 四档；ABI 不能破 | **排队（最高）** |
| S12 | **内建名单把 `codegen::builtin_c_name` 与 `jit.rs` 的内建识别并进 `builtins.rs`** | 两张手抄表的符号名与识别条件要和 LSP/类型判定对齐 | 排队 |
| S3b | 闭包进 JIT 第二阶段：嵌套句柄调用 + `lm_fnobj {code, env}` 调用约定（设计见 `docs/JIT-CLOSURE.md`） | 现在零捕获直接调用已通；嵌套闭包因指针表对齐问题仍退回解释 | 排队 |
| S13 | **护栏对高方差内核的判定口径**：`struct` 同机单轮 4.9–10.6 ms，7 轮中位数会误报；改成 N 轮最小值或按方差加权 | 直接放宽容差是掩盖问题，不许这么干 | 排队 |
| S4 | `lmtypes.h`：跨模块共享 `lm_stdesc` 声明 | 依赖既有 `extern` 路径稳定（extern 包装已去重，可动） | 排队 |
| S6 | `--legacy` / `--emit-c` 单 TU 路径接入 manifest | 缓存口径分叉 | 排队 |
| S7 | LSP 增量文档同步（textDocumentSync=2） | 需增量偏移换算 | 排队 |
| S14 | `T_SARR`（结构体数组）槽位写回路径的双档回归 | Wave-3 只补了 `T_BARR`，`T_SARR` 未覆盖 | 排队 |
| S15 | `std/time.lm` 墙钟与解释档时钟源（运行时 `time()` 内建 + 解释器时钟） | 现在只有 CPU `clock()`，纯解释档无时钟源 | 排队 |
| S9 | 泛型（`function map<T>` 或类型参数结构体） | 改动面最大，先出设计文档 | 排队 |
| S10 | Windows FFI（`extern` 到 `kernel32`） | 无 Windows 机器，只能出代码 + CI matrix | 排队 |

> S1 / S2（主表部分）/ S5 / S8 已于 Wave-3 落地，见「已完成」。

## 已完成

- Wave 1（v0.4.0）：`?` 运算符、fmt 行内规范化、LSP 补全/跳转、`std/` 第一批、CI 与打包、`lumen new`
- Wave 2（v0.5.0）：内建遮蔽统一、`std/` 第二批（map/set/json）、LSP rename + rangeFormatting、`[deps]` 与 manifest、性能护栏
- Wave 3（v0.6.0）：`bool[]` 三档打通（S1）、内建名单单一来源（S2，还差 codegen/jit 两处）、`[deps]` 传递性（S5）、`std/` 第三批 fs/time（S8）、零捕获闭包进 JIT（S3 阶段一）、多段编译 extern 包装去重、`verify-all.sh` 接入 guard

## 已否决（留档，别重提）

- **把运行时热点函数搬出 `lm_rt.h` 走外部链接**：跨 TU 后 `lm_farr_getf` 无法内联，matmul 慢 90%（v0.3.1 实测）。运行时一律 `static inline`，`rt.c` 只放全局变量。
- **给 `?` 加"自动清空错误槽"**：会让调用方读不到错误原因，Wave-1 已否决。
