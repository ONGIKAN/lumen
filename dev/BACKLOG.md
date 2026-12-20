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

## 排队（Wave 7 收工后重排，2026-12-20 当日第二轮）

| # | 工作包 | 阻塞/风险 | 状态 |
|---|---|---|---|
| S6 | **`--legacy` / `--emit-c` 单 TU 路径接入 manifest**（次日首选） | 缓存口径分叉；注意 legacy 现已不做紧凑 SARR；P1/P2 已落地，口径不再变动 | 排队（最高） |
| S22 | **结构体数组回归覆盖**：传参共享缓冲的空数组、多层嵌套空结构体数组、`--legacy` 关闭紧凑布局后的性能影响 | v0.8.0 已锁 8 形状、v0.10.0 未动 SARR；只剩测试文件，边际价值中等 | 排队（高） |
| S24 | **闭包 env 句柄末使用点分析**：把「绑定名后按名调用」的 env 也回收（现在只回收 IIFE 窄情形，绑定闭包仍是 `8×槽数`/次创建泄漏） | 需要作用域级末使用点 + 块边界判定；`docs/closure-env-lifetime.md` 已写前提 | 排队（中） |
| S21c | LSP 的 import 解析接入 `[deps]` 依赖根目录（现在只在同目录找） | 与 `loader::load_with_deps` 口径对齐即可，工作量小 | 排队（中） |
| S4 | `lmtypes.h`：跨模块共享 `lm_stdesc` 声明 | 依赖既有 `extern` 路径稳定；会动 `rt.rs`，与 S24 需排开 | 排队 |
| S13b | **基线累计采样**：2026-12-20 两轮静默期 A/B 均已判定「不重录」（几何平均 1.0363 / 1.0363 口径未达 `≤1.00`） | 需要更多轮静默期累计样本再评估 struct/arr；禁止 `--tolerance` 放水 | 排队（中） |
| S18b | 跨平台发行清单仍只有静态口径；`gh release upload` 已在 v0.9.0 真联网实测通过 | 无 macOS/Windows 机器 | 排队（低） |
| S3c2 | **闭包跨边界封送**：`Value::Closure` ↔ `lm_fnobj`、闭包进容器/跨函数传递（env 回收部分已由 S24 接手） | 需要边界装箱设计，改动面大 | 排队 |
| S9 | 泛型（`function map<T>` 或类型参数结构体） | 改动面最大，先出设计文档 | 排队 |
| S10 | Windows FFI（`extern` 到 `kernel32`） | 无 Windows 机器，只能出代码 + CI matrix | 排队 |
| M4 | CI 护栏归档产物在真实 runner 首跑确认（`guard-report-<run_id>-<sha>`） | 已确认：run 50636616523 上传 `guard-report-50636616523-44d45f4c536ec3f79edcea3f0af3adb84595a222`（1264 B） | 已完成 |
| M5 | 跨模块结构体的「未初始化类型化局部变量」（`local r: Res;`）codegen 引用未跨单元导出的 `lm_fld_` 表，链接期报符号缺失 | Wave-8 由调用侧以占位初值绕过（`local r = ht_res_text(...)`）；根因在 `zero_of(Named)` 路径，需让字段表随模块导出或改为 memset | 排队 |
| M6 | GUI 文本仅 ASCII（X11 核心字体无 CJK） | 要中文界面得换 Xft/Pango 后端（额外 dlopen + 字体配置），本版未做，文档已声明 | 排队 |

> Wave-7 落地：S17（I/O 原因码 + `std/fs` 分级文案）、S21b（hover 跨 import）、S3c2 收窄（env 统计 + IIFE 归还）。S15 / S3c（嵌套句柄 + 死入口剔除）/ S21（收窄版）已于 Wave-6 落地；S12 / S14 / S16 / S18（主体）/ S19 / S20 / `run_capture` 时钟源与墙钟 API 均已完成；S11 / S7 / S3b（阶段二）/ S13（口径主体）已于 Wave-4 落地；S1 / S2（主表部分）/ S5 / S8 已于 Wave-3 落地。

## 已完成

- Wave 1（v0.4.0）：`?` 运算符、fmt 行内规范化、LSP 补全/跳转、`std/` 第一批、CI 与打包、`lumen new`
- Wave 2（v0.5.0）：内建遮蔽统一、`std/` 第二批（map/set/json）、LSP rename + rangeFormatting、`[deps]` 与 manifest、性能护栏
- Wave 3（v0.6.0）：`bool[]` 三档打通（S1）、内建名单单一来源（S2，还差 codegen/jit 两处）、`[deps]` 传递性（S5）、`std/` 第三批 fs/time（S8）、零捕获闭包进 JIT（S3 阶段一）、多段编译 extern 包装去重、`verify-all.sh` 接入 guard
- Wave 4（v0.7.0）：非致命文件内建 `read_file_ok`/`write_file_ok`/`file_exists` 四档打通 + `std/fs` 真返回失败（S11）、LSP 增量同步 textDocumentSync=2 + UTF-16 换算（S7）、闭包 JIT 阶段二标量捕获进机器码（S3b）、护栏 5 子轮×3 次最小值中位数口径 + 方差标注（S13 主体）、官网交互收口、删除 `lumen/src/lib.rs.orig`
- Wave 5（v0.8.0）：内建名单真正单一来源（S12，`BuiltinSig.c_name` + `codegen`/`jit` 手抄表删除 + `rt.rs` 定义一致性断言）、LSP `textDocument/hover`（S19）、结构体数组 8 形状三档回归（S14）、`--legacy` 结构体数组空字面量 SIGSEGV 修复（S20，审查发现、总管修）、三个非致命内建错误文案三档统一（S16）、`package.sh` 五类闸门（S18 主体）、官网站内搜索 + 无障碍
- Wave 7（v0.10.0）：I/O 失败原因码 `io_error_code()` + `std/fs` 分级文案 + `read_entire` 读目录空指针修复（S17）、LSP hover 跨 import 字段链 + chan/future/shared 签名（S21b）、闭包 env 统计开关 + 16 字节头部布局 + IIFE env 即时归还（S3c2 收窄版）、`bench/guard.sh --json` + CI 护栏归档、`lumen version` 版本号单源化（总管修）+ `tests/version.rs`、IIFE 静默零改响亮中止（M2）
- Wave 6（v0.9.0）：墙钟内建 `time_ms()` + 解释档 `clock` 时钟源 + `std/time.wall_*`（S15）、闭包 JIT 阶段三单次克隆 + `CapTy::EnvPtr` 嵌套句柄调用 + 死入口剔除（S3c 主体）、LSP hover 后缀链语义 + 分层作用域（S21 收窄版）、`fastcmp.sh` 两处闸门缺陷与 7 个语法 fixture 误判修复（S18c）、CI 补 fastcmp、`package.sh --tag` 缺参防护、`lm_parfor` 线程函数改 pthread 口径修新 GCC CI 红（总管）、官网/README v0.9.0

## 已否决（留档，别重提）

- **把运行时热点函数搬出 `lm_rt.h` 走外部链接**：跨 TU 后 `lm_farr_getf` 无法内联，matmul 慢 90%（v0.3.1 实测）。运行时一律 `static inline`，`rt.c` 只放全局变量。
- **给 `?` 加"自动清空错误槽"**：会让调用方读不到错误原因，Wave-1 已否决。
