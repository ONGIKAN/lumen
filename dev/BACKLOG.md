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

## 排队（Wave 6 收工后重排，2026-12-20）

| # | 工作包 | 阻塞/风险 | 状态 |
|---|---|---|---|
| S20b2 | ~~`lm_parfor` 与 CI 新 GCC 的完整回归~~ | 2026-12-20 push 后 CI 实跑：Linux 全流程（build/test/bootstrap/verify/fastcmp）2m39s **绿**、Windows 编译冒烟 38s 绿，`barr_three_modes_agree` 不再红 | **已合并** |
| S13b | **基线累计采样**：2026-12-20 静默期 A/B 已做（几何平均 main/base 1.0363，struct 首轮 1.295、复测 0.989），判定**不重录**——现有基线不破损，重录会固化高方差内核的低谷 | 需要多轮静默期累计样本后再评估 struct/arr；禁止 `--tolerance` 放水 | **排队（中）** |
| S3c2 | **闭包 JIT 阶段三收尾**：env 缓冲回收（每次创建 `8×槽数` 字节、JIT 运行期不回收）、闭包跨函数传递 / 进容器 / `Value::Closure` ↔ `lm_fnobj` 封送（原 S12b） | 需要可证明安全的释放时机与边界装箱；阶段三已支持嵌套句柄与死入口剔除 | 排队 |
| S21b | **hover 第二期**：跨 import 文件结构体字段展开、类型别名展开、`chan/future/shared/fn` 内部成员、同条语句内声明先后 | 本期只做块级粒度；跨文件需要 loader 索引 | 排队 |
| S22 | **结构体数组回归覆盖**：传参共享缓冲的空数组、多层嵌套空结构体数组、`--legacy` 关闭紧凑布局后的性能影响 | v0.8.0 已锁 8 形状 + 空字面量崩溃形状，剩余形状未锁定 | 排队 |
| S17 | `fs.read` 对非「不存在」I/O 失败仍写「文件不存在」 | 需要把 `read_file_ok` 的原因分级暴露给 `.lm` 层 | 排队 |
| S18b | `package.sh` 真实联网 `gh release upload` 路径未实测；跨平台仍只有静态清单 | 无 macOS/Windows 机器；发射线上传需真发一次 | 排队 |
| S4 | `lmtypes.h`：跨模块共享 `lm_stdesc` 声明 | 依赖既有 `extern` 路径稳定 | 排队 |
| S6 | `--legacy` / `--emit-c` 单 TU 路径接入 manifest | 缓存口径分叉；注意 legacy 现已不做紧凑 SARR | 排队 |
| S9 | 泛型（`function map<T>` 或类型参数结构体） | 改动面最大，先出设计文档 | 排队 |
| S10 | Windows FFI（`extern` 到 `kernel32`） | 无 Windows 机器，只能出代码 + CI matrix | 排队 |

> S15 / S3c（嵌套句柄 + 死入口剔除）/ S21（收窄版）已于 Wave-6 落地，见「已完成」。S12 / S14 / S16 / S18（主体）/ S19 / S20 / `run_capture` 时钟源与墙钟 API 均已完成；S11 / S7 / S3b（阶段二）/ S13（口径主体）已于 Wave-4 落地；S1 / S2（主表部分）/ S5 / S8 已于 Wave-3 落地。

## 已完成

- Wave 1（v0.4.0）：`?` 运算符、fmt 行内规范化、LSP 补全/跳转、`std/` 第一批、CI 与打包、`lumen new`
- Wave 2（v0.5.0）：内建遮蔽统一、`std/` 第二批（map/set/json）、LSP rename + rangeFormatting、`[deps]` 与 manifest、性能护栏
- Wave 3（v0.6.0）：`bool[]` 三档打通（S1）、内建名单单一来源（S2，还差 codegen/jit 两处）、`[deps]` 传递性（S5）、`std/` 第三批 fs/time（S8）、零捕获闭包进 JIT（S3 阶段一）、多段编译 extern 包装去重、`verify-all.sh` 接入 guard
- Wave 4（v0.7.0）：非致命文件内建 `read_file_ok`/`write_file_ok`/`file_exists` 四档打通 + `std/fs` 真返回失败（S11）、LSP 增量同步 textDocumentSync=2 + UTF-16 换算（S7）、闭包 JIT 阶段二标量捕获进机器码（S3b）、护栏 5 子轮×3 次最小值中位数口径 + 方差标注（S13 主体）、官网交互收口、删除 `lumen/src/lib.rs.orig`
- Wave 5（v0.8.0）：内建名单真正单一来源（S12，`BuiltinSig.c_name` + `codegen`/`jit` 手抄表删除 + `rt.rs` 定义一致性断言）、LSP `textDocument/hover`（S19）、结构体数组 8 形状三档回归（S14）、`--legacy` 结构体数组空字面量 SIGSEGV 修复（S20，审查发现、总管修）、三个非致命内建错误文案三档统一（S16）、`package.sh` 五类闸门（S18 主体）、官网站内搜索 + 无障碍
- Wave 6（v0.9.0）：墙钟内建 `time_ms()` + 解释档 `clock` 时钟源 + `std/time.wall_*`（S15）、闭包 JIT 阶段三单次克隆 + `CapTy::EnvPtr` 嵌套句柄调用 + 死入口剔除（S3c 主体）、LSP hover 后缀链语义 + 分层作用域（S21 收窄版）、`fastcmp.sh` 两处闸门缺陷与 7 个语法 fixture 误判修复（S18c）、CI 补 fastcmp、`package.sh --tag` 缺参防护、`lm_parfor` 线程函数改 pthread 口径修新 GCC CI 红（总管）、官网/README v0.9.0

## 已否决（留档，别重提）

- **把运行时热点函数搬出 `lm_rt.h` 走外部链接**：跨 TU 后 `lm_farr_getf` 无法内联，matmul 慢 90%（v0.3.1 实测）。运行时一律 `static inline`，`rt.c` 只放全局变量。
- **给 `?` 加"自动清空错误槽"**：会让调用方读不到错误原因，Wave-1 已否决。
