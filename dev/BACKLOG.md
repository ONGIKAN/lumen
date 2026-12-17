# 开发积压表（总管维护，唯一优先级来源）

> 排序依据：先"解锁规模最大"，再"能验证"，最后"好看"。
> 状态：`排队` / `本轮` / `已合并` / `打回待重做` / `否决`

## 本轮 Wave 1（v0.4.0-alpha，5 个文件不重叠的工作包）

| # | 工作包 | 主要文件 | 验收要点 | 状态 |
|---|---|---|---|---|
| W1 | `?` 短路错误传播 | `parser.rs` `ast.rs` `token.rs` `checker.rs` `interp.rs` `codegen.rs` + 规格/用例 | `expr?` 在两档行为一致；函数外使用报编译错 | 本轮 |
| W2 | `lumen fmt` 行内空格规范化 | `fmt.rs` `tests/fmt_*.rs` | 幂等、`--check` 语义不变、21 示例格式化后输出不变 | 本轮 |
| W3 | `lumen lsp` 补全 + 跳转定义 | `lsp.rs` + 新文件 | `textDocument/completion`、`textDocument/definition` 真实 JSON-RPC 会话测试 | 本轮 |
| W4 | 标准库 `std/` 首批模块 | 新增 `std/*.lm` `tests/stdlib.rs` `docs/std.md` | `math/string/list` 双档输出一致，示例可 `lumen run` | 本轮 |
| W5 | CI + 发行打包 + `lumen new` | `.github/workflows/ci.yml` `scripts/*.sh` `main.rs` `docs/CHANGELOG.md` | CI 能跑；`lumen new foo` 出可构建工程 | 本轮 |

## 排队（Wave 2 起，按序取用）

| # | 工作包 | 阻塞/风险 | 状态 |
|---|---|---|---|
| S1 | 闭包进 JIT（现在整段退回解释） | 需先有 JIT 侧 `lm_fnobj` 调用约定文档 | 排队 |
| S2 | `lmtypes.h`：跨模块共享 `lm_stdesc` 声明 | 依赖 v0.3.1 的 `extern` 路径稳定 | 排队 |
| S3 | 泛型（`function map<T>` 或类型参数结构体） | 改动面最大，需先出设计文档再动手 | 排队 |
| S4 | 线程安全数据竞争检测（parfor 写同一变量告警） | 静态分析，需 AST 层可变性追踪 | 排队 |
| S5 | Windows FFI（`extern` 到 `kernel32`） | 无 Windows 机器，只能出代码 + CI matrix | 排队 |
| S6 | LSP：重命名 + range 格式化 + 增量同步 | 依赖 W3 的索引 | 排队 |
| S7 | `lumen.toml` 的 `[deps]` + 落盘增量 manifest | 依赖稳定缓存格式 | 排队 |
| S8 | 标准库第二批：`map`/`set`/`json` | 依赖 W4 的模块约定 | 排队 |

## 已否决（留档，别重提）

- **把运行时热点函数搬出 `lm_rt.h` 走外部链接**：跨 TU 后 `lm_farr_getf` 无法内联，matmul 慢 90%（v0.3.1 实测）。运行时一律 `static inline`，`rt.c` 只放全局变量。
