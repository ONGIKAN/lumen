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

## 排队（Wave 4 起，按序取用；2026-12-19 总管重排）

| # | 工作包 | 阻塞/风险 | 状态 |
|---|---|---|---|
| S12 | **内建名单把 `codegen::builtin_c_name` 与 `jit.rs` 的内建识别并进 `builtins.rs`** | 两张手抄表随本轮又各加了三行（`read_file_ok`/`write_file_ok`/`file_exists`），不收敛就会继续各加各的；要动 `codegen.rs`/`jit.rs`，与 S3c 抢文件 | **排队（最高）** |
| S14 | **`T_SARR`（结构体数组）槽位写回路径的双档回归** | Wave-3 只补了 `T_BARR`，`T_SARR` 至今没有回归；要先造出能复现的探针，确认是真缺口还是已能跑 | **排队（次高）** |
| S15 | `std/time.lm` 墙钟与解释档时钟源（运行时 `time()` 内建 + 解释器时钟） | 现在只有 CPU `clock()`，纯解释档无时钟源；要动 `rt.rs`/`interp.rs`，与 S14 可能抢文件 | 排队 |
| S3c | 闭包 JIT 第三阶段：嵌套句柄调用（指针表改结构编号稳定映射）、无引用合成入口剔除、env 缓冲回收 | 阶段二已支持标量捕获；嵌套句柄是「闭包体内再调闭包」，根因是指针表对不齐克隆副本 | 排队 |
| S12b | 解释器 ↔ JIT 的闭包值封送（`Value::Closure` ↔ `lm_fnobj` 装箱/拆箱） | 依赖 S3c 的调用约定定型后再做 | 排队 |
| S13b | **存量基线偏乐观**：+30% 的 `map` 对存量基线仅 +12.7%，护栏对真回退可能无感 | 需安静机器上干净树/合并树各 ≥5 次 A/B 后按 ORG 纪律决定 `--update`；禁止 `--tolerance` 放水 | **排队（改口径收尾）** |
| S16 | 三个新内建的错误原因三档对齐（解释档 `(os error N)` vs C 侧 `strerror`） | 既有 fatal 内建同口径，属跨档文案统一工程 | 排队 |
| S17 | `fs.read` 对非「不存在」I/O 失败仍写「文件不存在」 | 需要把 `read_file_ok` 的原因分级暴露给 `.lm` 层 | 排队 |
| S18 | `scripts/package.sh` 离线 / 非 x86 闸门与专用诊断 | 无 macOS/Windows 机器，只能代码 + 明确报错 | 排队 |
| S4 | `lmtypes.h`：跨模块共享 `lm_stdesc` 声明 | 依赖既有 `extern` 路径稳定 | 排队 |
| S6 | `--legacy` / `--emit-c` 单 TU 路径接入 manifest | 缓存口径分叉 | 排队 |
| S9 | 泛型（`function map<T>` 或类型参数结构体） | 改动面最大，先出设计文档 | 排队 |
| S10 | Windows FFI（`extern` 到 `kernel32`） | 无 Windows 机器，只能出代码 + CI matrix | 排队 |

> S11 / S7 / S3b（阶段二）/ S13（口径主体）已于 Wave-4 落地，见「已完成」。S1 / S2（主表部分）/ S5 / S8 已于 Wave-3 落地。

## 已完成

- Wave 1（v0.4.0）：`?` 运算符、fmt 行内规范化、LSP 补全/跳转、`std/` 第一批、CI 与打包、`lumen new`
- Wave 2（v0.5.0）：内建遮蔽统一、`std/` 第二批（map/set/json）、LSP rename + rangeFormatting、`[deps]` 与 manifest、性能护栏
- Wave 3（v0.6.0）：`bool[]` 三档打通（S1）、内建名单单一来源（S2，还差 codegen/jit 两处）、`[deps]` 传递性（S5）、`std/` 第三批 fs/time（S8）、零捕获闭包进 JIT（S3 阶段一）、多段编译 extern 包装去重、`verify-all.sh` 接入 guard
- Wave 4（v0.7.0）：非致命文件内建 `read_file_ok`/`write_file_ok`/`file_exists` 四档打通 + `std/fs` 真返回失败（S11）、LSP 增量同步 textDocumentSync=2 + UTF-16 换算（S7）、闭包 JIT 阶段二标量捕获进机器码（S3b）、护栏 5 子轮×3 次最小值中位数口径 + 方差标注（S13 主体）、官网交互收口、删除 `lumen/src/lib.rs.orig`

## 已否决（留档，别重提）

- **把运行时热点函数搬出 `lm_rt.h` 走外部链接**：跨 TU 后 `lm_farr_getf` 无法内联，matmul 慢 90%（v0.3.1 实测）。运行时一律 `static inline`，`rt.c` 只放全局变量。
- **给 `?` 加"自动清空错误槽"**：会让调用方读不到错误原因，Wave-1 已否决。
