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

## 排队（Wave 10 开盘重排，2026-12-22 → v0.13.0）

| # | 工作包 | 阻塞/风险 | 状态 |
|---|---|---|---|
| S28 | **运行时错误带源位置**（编译三档 + 解释档统一 `[文件:行]`）。今天最像"用户一试就撞"的洞 | 已合并（Wave-10 P1，v0.13.0）；遗留：JIT 除零/取模零出口位置仍是桩 | 已合并 |
| S22 | **结构体数组回归覆盖**：传参共享缓冲的空数组、多层嵌套空结构体数组、`--legacy` 关闭紧凑布局后的性能影响 | v0.8.0 已锁 8 形状；只剩测试文件，边际价值中等 | 排队（高） |
| S24 | **闭包 env 句柄末使用点分析**：把「绑定名后按名调用」的 env 也回收（现在只回收 IIFE 窄情形，绑定闭包仍是 `8×槽数`/次创建泄漏） | 已合并（Wave-10 P2，v0.13.0，块边界回收）；遗留：内层被捕获 env 不连带释放、逃逸形状不覆盖 | 已合并 |
| S26 | **LSP `[deps]` 传递依赖根**：v0.12.0 只做了单级依赖根解析（S21c），`loader::resolve_import` 侧的 `resolved_deps_transitive` BFS 未在 LSP 复制 | 已合并（Wave-10 P3，v0.13.0，含 `textDocument/references`） | 已合并 |
| S27 | **自举编译器报错接入行号**：v0.12.0 让未知函数/方法响亮报错，但只能给文件名+名字，没有行号（selfhost AST 不保留 token 位置） | 要改 parser/AST 携带位置，危及自举固定点，须单独立项设计 | 排队（中） |
| S4 | `lmtypes.h`：跨模块共享 `lm_stdesc` 声明 | 依赖既有 `extern` 路径稳定；会动 `rt.rs`，与 S24 需排开 | 排队 |
| S13b | **基线累计采样** | 结论变了：S25 已证伪（零回归），基线问题的真因是"记基线时的机器负载"，已由 Wave-10 SYS 的机器状态指纹接手；本行不再单独追 | 并入 SYS |
| S18b | 跨平台发行清单仍只有静态口径；`gh release upload` 已在 v0.9.0 真联网实测通过 | 无 macOS/Windows 机器 | 排队（低） |
| S3c2 | **闭包跨边界封送**：`Value::Closure` ↔ `lm_fnobj`、闭包进容器/跨函数传递（env 回收部分已由 S24 接手） | 需要边界装箱设计，改动面大 | 排队 |
| S9 | 泛型（`function map<T>` 或类型参数结构体） | 改动面最大，先出设计文档 | 排队 |
| S10 | Windows FFI（`extern` 到 `kernel32`） | 无 Windows 机器，只能出代码 + CI matrix | 排队 |
| M6b | Xft 细粒度：当前只有两档字号（14/19 px），字体家族写死 `Noto Sans CJK SC` → `sans-serif`，缺字不补字形，emoji/彩色字形不支持 | 需要字号参数化 + fontconfig 匹配链，接口要改内建签名 | 排队（中） |

> Wave-9 落地：M5（跨模块未初始化结构体局部变量，三档 + 解释档零值）、M6（GUI 文本 Xft 中文，含回退）、S6（单 TU 接入 manifest 同口径 + 顺带修 `--emit-c` 头文件路径）、S21c（LSP 接 `[deps]` 根）、**自举内建表 65/65 对齐 + 未知名字响亮报错 + bootstrap 框架冒烟闸门**（v0.11.0 漏项，本轮补）。S17 / S21b / S3c2（收窄）/ S15 / S3c（主体）/ S21（收窄版）/ S12 / S14 / S16 / S18（主体）/ S19 / S20 / S11 / S7 / S3b（阶段二）/ S13（口径主体）/ S1 / S2 / S5 / S8 均已完成，别再重提。

## 已完成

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

## 已否决（留档，别重提）

- **把运行时热点函数搬出 `lm_rt.h` 走外部链接**：跨 TU 后 `lm_farr_getf` 无法内联，matmul 慢 90%（v0.3.1 实测）。运行时一律 `static inline`，`rt.c` 只放全局变量。
- **给 `?` 加"自动清空错误槽"**：会让调用方读不到错误原因，Wave-1 已否决。
