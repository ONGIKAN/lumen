# Lumen 走向"能建大型项目"的可执行路线图

> **实施状态（2026-12-09）**：P0–P6 已按顺序全部落地，验收基线全绿。下面各阶段保留的是**当时的计划原文**，实际做了什么、踩了哪些坑、实测数据是多少，统一记在文末「实施记录」里。看计划看各章，看结果看文末。

| 阶段 | 状态 | 关键交付 |
|---|---|---|
| P0 多文件输入 | ✅ 完成 | `build a.lm b.lm -o app`；`Program::merge`；重名报错指明两个文件 |
| P1 import | ✅ 完成 | `import` 关键字（第 35 个）、`loader.rs`、菱形去重、循环链路报错 |
| P2 分单元编译 + 增量 | ✅ 完成 | 运行时刻成 `lm_rt.h` + `rt.o`；每模块 `mNN.o`；内容比对 + 时间戳双缓存；`--verbose`/`--force` |
| P3 命名空间 | ✅ 完成 | `module ... end` + `export`（第 37 个关键字）；AST 改名 `{mod}__{name}` |
| P4 错误传播 | ✅ 完成（廉价版） | `set_error`/`last_error`/`clear_error`/`has_error`；错误槽跨 `.o` 全局唯一；**没有做 `?`** |
| P5 闭包 | ✅ 完成 | 表达式位置 `function(...) end`；按值捕获；复用 parfor 的 env 思路；可作参数/返回值/进数组 |
| P6 工程化 | ✅ 完成 | `lumen.toml`、`lumen fmt`、`lumen lsp` |


面向当前 v0.2.0 代码库（Rust 编译器 11345 行：codegen 3092 / jit 1570 / rt 1507 / interp 1398 / checker 1162 / parser 884）。

先说清一件事：**这份路线图排序的依据是"哪一步解锁的规模最大"，不是"哪个特性最酷"。** 当前卡死的不是性能，也不是类型系统，而是**编译单元只有一个**——所有符号挤在一张平坦表里，多文件只能靠 `selfhost/mk.py` 切片硬拼。所以 P0–P2 全部围绕"拆开编译"，闭包、异常排在后面。

---

## 现状基线（改造前必须记住的四条约束）

| 位置 | 现状 | 对改造的含义 |
|---|---|---|
| `lumen/src/main.rs` `build()` | 只取一个 `.lm`，生成一份 `.c`，一次 `cc` 直接出可执行 | 没有 `.o` 中转，一改全重编 |
| `lumen/src/rt.rs` | 运行时是 `pub const RT: &str`，1507 行 C 作为字符串常量**内联进每份产物** | 一旦拆成多个 `.o`，运行时会在每个 `.o` 里重复定义 → 链接期炸 |
| `lumen/src/codegen.rs:674,695` | 函数一律 `static lm_val lm_fn_{name}(...)` | `static` 是内部链接，跨 `.o` 调用会找不到符号 |
| `lumen/src/checker.rs` | `check(&prog)` 单入口，`scopes: Vec<HashMap<String, Type>>` 扁平 | 没有"模块"这一层，同名即冲突 |

这四条决定了顺序：**不能先做增量编译，必须先把运行时和符号从"每份产物一个整体"里拆出来**，否则 P2 会卡在链接错误上反复打补丁。

---

## P0 · 多文件输入，先不引入语法（1–2 天）

**目标**：`lumen build a.lm b.lm c.lm -o app` 直接接受多个文件，把 AST 合并后走原有单文件流程。语言不变，只是入口能收多个。

**为什么放最前**：零语法改动、零后端改动，一天内就能删掉 `selfhost/mk.py`——那是当前最大的技术债，也是"多文件靠外挂"的活证据。做完立刻暴露真实的重名冲突，为 P3 提供一份真实符号清单。

改动：

- `main.rs` `main()`：`argv[1]` 改为收集所有非 `-` 开头的参数，逐个 `read_to_string` + `parse_program`
- `ast.rs`：新增 `Program::merge(Vec<Program>)`，按出现顺序拼接 `items`，遇到重名 `Func`/`Struct` 报 `E30xx` 并附两个来源文件名
- `main.rs` `build()`：错误信息里的 `path` 从单值改成 `file:line:col` 三元组

验收（P0 只要求"合并"这件事成立，不要求能吃下 selfhost）：

```bash
# 1) 把 examples 里任意一个程序按顶层项拆成两个文件，分别编译与合并编译，输出必须逐字节相同
./target/debug/lumen build examples/wordcount.lm -o /tmp/a
./target/debug/lumen build /tmp/split/part1.lm /tmp/split/part2.lm -o /tmp/b
diff <(/tmp/a) <(/tmp/b)

# 2) 先重名撞墙，确认报错带两个来源文件名而不是沉默覆盖
./target/debug/lumen build /tmp/dup/a.lm /tmp/dup/b.lm -o /tmp/c   # 期望 error 指出 a.lm 与 b.lm 各有一个 f()
```

`selfhost` 四文件合并**不作为 P0 验收**：`lexer.lm` 里带着自己的 `type Tok` 和 `main`，`mk.py` 是靠字符串下标把它们切掉的，AST 合并没法用位置表达"排除"。这件事要等 P1 的 import + 显式重命名机制，放到 P1 验收里做。

风险与实测：这份债有多深我数过了——`parser.lm` 与 `lexer.lm` 一共 9 个同名函数，其中 6 个（`from_bytes`、`is_alnum`、`is_alpha`、`is_digit`、`is_hex`、`make_kw`）**逐字节相同**，是纯复制粘贴；真正冲突的只有 5 个符号：`lex`、`skip_ws`（两份不同实现）和 `main`（三个文件各一个）。

所以 P0 撞墙后的第一件事不是加语言特性，而是**把这份重复消掉**：把 6 个逐字相同的函数只留一份、`lex`/`skip_ws` 保留 lexer 版（parser 里那份是早期拷贝）、两个多余 `main` 删掉。这一步是纯体力活，但必须先做，否则 P0 的验收无处落脚。顺带说明：这份重复本身就是"没有模块系统"的直接产物，代码复制是唯一可用的复用手段。

---

## P1 · `import` 与模块发现（3–5 天）

**目标**：顶层允许 `import "lexer.lm";`，编译器递归解析、去重、按依赖顺序合并。

改动：

- `token.rs` / `lexer.rs`：新增关键字 `import`（34 → 35 个关键字，需同步 `docs/Lumen-语法规格.md`、`grammar-tests/`、自举侧 `selfhost/lexer.lm`）
- `ast.rs`：`Item::Import { path: String, pos: Pos }`
- `parser.rs`：`item()` 增加 `import` 分支，只接受字符串字面量
- 新增 `lumen/src/loader.rs`：以入口文件为根做 DFS，`canonicalize` 后去重、检测循环 import（报 `E2001` 环形依赖）、记录每个 item 的来源文件
- `checker.rs`：报错位置从"全局"变成"来自哪个文件"，需要给每个 `Item` 挂 `src_file` 字段

验收：

- `examples/` 里挑一个程序拆成 `lib.lm` + `main.lm`，两档输出与拆前逐字节一致
- `selfhost/` 去重（P0 做掉的 6 个重复 + 2 个多余 main）之后改成互相 `import`，删掉 `mk.py`，`bootstrap.sh` 仍输出"完全一致"——这是 P1 真正的验收，也是整份路线图第一个"看得见的成果"
- 循环 import 用例：`a.lm` ↔ `b.lm`，期望 `error[E2001]` 且不栈溢出

风险：类型检查顺序。当前 `check(&prog)` 一次过全部 items，函数之间没有顺序要求（都是先收集签名再检查体）。加入 import 后若按文件顺序检查，会出现"用到了后面文件的 struct"误报；修法是保持现有的"两遍"结构（先收集全局签名表，再逐个检查函数体），只是签名表带上来源模块。**这一点必须在 P1 就做对，P3 的命名空间才有地方挂。**

---

## P2 · 分单元编译与增量（8–15 天，最大的一块）

**目标**：每个模块产出 `.o`，只重编改动的模块，最后链接。这是"大型项目"的物理前提——5 万行项目每次全量走 `cc -O2 -march=native` 是不可接受的。

**已实测的部分（本轮）**：`rt.rs` 增加了 `split_rt()`，把 1502 行运行时切成"胖头 + 瘦 .o"。两只方案都试过，数据如下（4 vCPU Debian 12，各取 3 次最好值，比值 = 拆分 / 单 TU）：

| 内核 | 单 TU | A 方案：重 .o + 瘦头 | B 方案：胖头 + 瘦 .o |
|---|---|---|---|
| fib | 6.2 ms | 6.4 ms（1.03×） | 6.2 ms（1.001×） |
| arr | 27.0 ms | 28.5 ms（1.06×） | 26.5 ms（0.982×） |
| matmul | 11.9 ms | **22.2 ms（1.90×）** | 11.6 ms（0.973×） |

A 方案把非 inline 的 `static` 函数搬进 `rt.c` 做成外部链接、头里只留原型，matmul 直接慢 90%——热点 `lm_farr_getf/setf` 在双循环里被调用，跨 TU 后编译器没法内联。所以**结论是 B 方案**：所有函数留在头文件里作为 `static inline`（每个 TU 各复制一份，因为 static 所以不冲突），`rt.c` 只放全局变量定义，切出来不到 20 行。

代价：每个模块多解析约 1600 行头、目标文件变大；换来热点内联与零链接冲突。`tests/rt_split.rs` 已锁死这件事：切出的头能被独立 TU 使用、瘦实现能编成 `.o`、两者链接后行为正确。

这一阶段要连带解决三个必须先拆开的东西：

1. **运行时独立成 `rt.o`（方案已定并验证）**。`rt.rs::split_rt()` 产出 `lm_rt.h`（宏 + 类型 + 全部 `static inline` 函数 + 全局变量 extern 声明）与 `rt.c`（只定义全局变量）。编译时先 `cc -c rt.c -o rt.o` 一次，各模块 C 改写成 `#include "lm_rt.h"` 而不是内联 1500 行。**不做这一步，多 `.o` 链接必然 `multiple definition`。**
2. **符号链接性**。`codegen.rs:674,695` 的 `static` 要去掉，改成普通外部链接；内部辅助函数（`lm_pf_*` 并行闭包、字符串字面量表）保留 `static` 并加模块前缀避免跨模块撞名。
3. **结构体定义去重**。`type P = struct ... end` 现在在每个产物里 `typedef` 一次。多模块共用同一结构体时，需要把 struct 定义提到 `<build>lmtypes.h`，或给 typedef 加 include guard。

改动：

- 新增 `lumen/src/link.rs`：`build_objects(modules, build_dir)` → 每个 `.lm` 一份 `.c` + `.o`；用 `mtime` + 源文件内容哈希做缓存判断；串行 `cc -c`，后续可换 `-j`
- `codegen.rs`：`generate_fast()` 增加参数（`is_root: bool`），非根模块不生成 `int main`（第 637–640 行那段）；函数声明段改为写进 `rt.h`/`lmtypes.h` 而不是各文件重复
- `main.rs` `build()`：从"写一个临时 `.c` 然后删掉"改成"写进 `<build>/`，编 `.o`，最后 `cc *.o -o out -lm -ldl -pthread"`；`--emit-c` 保留（输出全部 `.c`）
- `rt.rs`：新增 `fn split_rt() -> (header, body)`，用一次人工切分 + 单测锁定（header 里的原型必须与 body 中的定义一一对应，用一个测试比对符号集合）

验收（这三条必须全过，缺一条都算没做完）：

```bash
# 1) 全量正确性不变
./verify.sh                       # 21/21 双档
./selfhost/bootstrap.sh           # 完全一致
./bench/fastcmp.sh                # 一致 51 个；问题:无

# 2) 真增量：改一个模块，只重编它（--verbose 是 P2 要新增的选项，打印每条 cc 命令）
touch src/b.lm && ./lumen build src/main.lm -o app --verbose
# 期望：只出现 b.o 的编译命令，其余命中缓存

# 3) 链接冒烟：同项目里 20 个模块互相调用，运行结果与单文件编译一致
```

风险（按踩坑概率排序）：

- `multiple definition`：RT 拆分不彻底，尤其是 `static` 全局数组和 `__thread` 变量
- `-march=native` 与增量缓存的冲突：换机器后旧 `.o` 仍命中缓存 → 必须把编译器名 + 完整参数哈希写进缓存键
- 并行闭包 `lm_pf_*_ctx` 的 `static` 函数在跨模块重名 → 加模块前缀
- 调试信息：现在没有任何 `-g` 与行号映射，`.o` 拆开后 `gdb` 只能看到 C 行号，这是后续 P6 的事，别在这里开分支

---

## P3 · 命名空间与可见性（3–5 天）

**目标**：`module lexer ... end`，模块内符号默认私有，`export` 的才对外。做完两个模块可以各有一个 `helper()`。

改动：

- `ast.rs`：`Item::Module { name, items }`；`FuncDef` 加 `is_export: bool`
- `checker.rs`：`scopes` 从 `Vec<HashMap>` 进化成"模块表 → 符号表"两级；顶层查名顺序 = 本模块 → 显式 `import` 的模块（不做链式传递，避免变成 Python 的隐式全局）
- `codegen.rs`：`lm_fn_{name}` → `lm_fn_{module}__{name}`（第 581/588/674/695/2331/2431 行共 6 处拼接点，集中成一个 `fn csym(module, name)` 函数，别散着改）
- `interp.rs` + `jit.rs`：解释器与 JIT 的全局符号表同样需要加模块维度；JIT 的 `Entry` 已经是按名字索引，加前缀即可

验收：两个模块定义同名 `helper()` 编译通过且各自调各自的；未 `export` 的函数跨模块调用报 `E3003`。

---

## P4 · 错误传播（4–6 天）

**目标**：二选一，不要两个都做——推荐 `Result` 风格（`type Result = struct ok: bool, val: T end` 不行，没有泛型；所以走**返回码 + `?` 短路**）：

```
function read_all(p: string) : string {
    local f = open(p)?;      // 失败则整个函数按零值返回，并把 errno 带出去
    ...
}
```

改动跨三个后端（checker 推断"可能失败"、interp 抛内部异常对象、codegen 用 `goto fail` + 统一出口标签），是这份路线图里"改动面 / 收益"比最差的一项，所以放在模块化之后。

替代方案（成本 1/3）：只加 `error(...)` + `last_error()` 两个内建，靠手写检查。够用，但 5 万行项目里会到处都是 `if err != 0 { return ... }`。**建议先做替代方案，观察真实项目里错误处理代码占比，再决定要不要上 `?`。**

---

## P5 · 闭包（8–12 天）

**目标**：`function(x) { ... }` 作为表达式，捕获外层局部变量。

改动：

- `ast.rs`：新增 `Expr::Closure { params, ret, body }`
- `checker.rs`：捕获分析（自由变量集合），做"按值捕获、捕获后不可写"的保守规则，避免引入引用计数
- `codegen.rs`：生成 env struct + 函数指针，**已有现成雏形**——`parfor` 的 `lm_pf_{id}_ctx`（第 1237–1282 行）就是"捕获上下文 + 函数指针"的手工版，把它泛化即可，别从零设计
- `interp.rs`：环境链；`jit.rs`：闭包调用走解释器兜底（先不做 JIT，别一次改两个引擎）

为什么排在 P4 后：闭包一旦能做回调，就会立刻需要"回调里怎么报错"，两者绑定。

---

## P6 · 工程化外围（按需，1–2 周起）

按投入产出排序，前两项优先：

1. **`lumen.toml` + 工作区**：`[package] name/version`、`[deps]`（先只支持本地路径依赖与 git，不做注册中心）、`lumen build` 无参数时读配置
2. **`lumen fmt`**：自己写（不依赖 tree-sitter），输入 token 流重排缩进，风险低、体感提升大
3. **LSP**：复用 parser + checker，提供跳转、补全、实时诊断；工作量最大，建议等前面稳定后再开
4. **增量缓存持久化**：把 P2 的缓存从"每次跑重新算 mtime"升级成磁盘上的 manifest 文件

---

## 里程碑：做到哪一步，能扛多大项目

| 完成到 | 单项目规模上限 | 卡点 |
|---|---|---|
| 现在（v0.2.0） | 单文件 ~4 千行（自举编译器实测 4317 行） | 全靠人工拼接、无命名空间 |
| P0 + P1 | 多文件 1–2 万行 | 每次全量重编；符号仍全局唯一 |
| P2 | 3–5 万行 | 命名靠人工前缀；无错误传播 |
| P3 + P4 | 5–10 万行 | 无闭包，回调式代码写不动 |
| P5 | 10 万行以上，可以做解释器/服务这类真项目 | 生态（标准库、包管理） |

规模数字是**按"每千行需要多少个独立符号"折算的估算**，不是实测——真正确认要靠一个压力测试项目：把 `selfhost` 之外再造一个 2 万行的东西（比如一个 JSON/TOML 解析库 + 一个模板引擎 + 一个 CLI），每完成一个阶段就重编一次，记录编译时间与撞墙次数。

## 建议的动手顺序

先做 **P2 的第 1 步（RT 拆成 `rt.c` + `rt.h`）**，看起来反直觉——它不产生任何用户可见功能，但它是唯一一个"晚做就要推翻重做"的决定：如果等到 P3 命名空间做完再拆运行时，`lmtypes.h` 和模块前缀会跟现在内联的 RT 纠缠在一起，返工量翻倍。

一句话版本：**先让运行时和符号能跨文件存在（P2 的第 1、2、3 步），再让文件能互相 import（P1），两者顺序可以对调，但都必须在做命名空间之前完成。**

## 明确不建议做的

- 在这个阶段做泛型（没有模块系统，泛型实例化会立刻要求跨单元单态化，成本爆炸）
- 一次性重写 codegen 换成 LLVM（现在的 typed slots 后端已经能到 C 的 0.9×，收益远小于模块化）
- 做 `-O3`/PGO 这类性能微调（v9 基准已证明九项里五项顶到 0.9 以下，剩下的差距是内核规模而非编译参数）
- 引入 GC（`lm_val` + `lm_clone` 的引用计数模型已经在跑，换 GC 会推翻整个运行时）
---

# 实施记录（P0–P6，2026-12-09）

这一节只写**已经跑过的**东西：改了什么、踩了什么坑、拿什么数据验收。计划里没做到的、做偏的，一并标出来。

## 验收基线（每阶段收尾都跑一遍）

| 项 | 命令 | 结果 |
|---|---|---|
| 单元/集成测试 | `cd lumen && cargo test` | 全绿（9 个套件） |
| 自举一致性 | `./selfhost/bootstrap.sh` | 自举成功，产出与原编译器完全一致 |
| 双后端对拍 | `./bench/fastcmp.sh` | 一致 54 个；问题:无 |
| 端到端 | `FAST=1 ./verify.sh` | 21/21 通过，全部通过 |
| 语法用例 | `cargo test --test grammar` | valid 32 个 / invalid 27 个全过 |

## P0 · 多文件输入

- `ast.rs`：`Program::merge(Vec<(String, Program)>)`，函数名/类型名全局唯一，冲突报错并指出两个文件；`extern` 允许重复声明（同一 C 符号被头文件带进来很正常）。
- `main.rs`：`collect_inputs()`（跳过 `-o` 的取值、`-` 开头的选项，`--` 之后算程序参数）+ `load_program()`。
- 验收：`a.lm` 定义 `twice`、`b.lm` 是 `main`，两文件输出 42；重名报 `c.lm: 重复定义函数 twice（已在 a.lm 定义）`。

## P1 · import

- `token.rs`：`Kw::Import`（34→35）；`ast.rs`：`Import { path, pos }`、`Program.imports`；`parser.rs：importdef()`（分号可省，路径必须是 STR，否则 E2001）。
- 新增 `lumen/src/loader.rs`：canonicalize 去重、循环 import 报 E2001 并打印链路、路径相对发起 import 的文件解析。
- 坑：`if let Some(at) = stack.iter().position(...)` 遮蔽了同名的 `at` 参数，报错前缀打成 `0:`；改名 `idx` 正常。
- 坑：`parse` 子命令不能走 loader——`grammar-tests` 里有指向不存在文件的 import 用例，改回纯语法层。
- 验收：基本 import、菱形依赖（只展开一次）、缺文件、循环链路、跨文件重名五种情况都对。

## P2 · 分单元编译 + 增量

**运行时切分**：实测两套方案（4 vCPU Debian 12，各 3 次最好值，比值 = 拆分/单 TU）：

| 内核 | 单 TU | A：重 .o + 瘦头 | B：胖头 + 瘦 .o |
|---|---|---|---|
| fib | — | 1.03× | 1.001× |
| arr | — | 1.06× | 0.982× |
| matmul | — | **1.90×** | 0.973× |

A 方案把非 inline 函数搬进 `rt.c` 走外部链接，热点 `lm_farr_getf/setf` 跨 TU 后无法内联，matmul 直接慢 90% → 否决。**采用 B**：所有函数留头文件当 `static inline`，`rt.c` 只放全局变量定义（不到 20 行）。

- `rt.rs`：`RtSplit { header, body }` + `split_rt()`；`tests/rt_split.rs` 锁死"头能被独立 TU 使用、瘦实现能编成 `.o`、链接后行为正确"。
- `codegen.rs`：`only: Option<HashSet<String>>`、`emit_main: bool`，头部改 `#include "lm_rt.h"`，原型与定义去掉 `static`；新增 `generate_fast_module()`。
- `ast.rs`：`Segment { file, funcs, is_entry }`，`loader.rs` 在 merge 后按"谁定义 main 谁 is_entry"标注。
- 坑：初版按"第一个输入文件"标 is_entry，导致两个模块都生成 C 的 `main`；`if !emit_main { return Ok(out + &bodies) }` 又重复拼了一次 bodies，报 redefinition。两处都已修。
- 增量：`write_if_changed` 内容比对 + 时间戳判断；`--verbose` 打印每条 cc 命令与"模块 N 个：重编 a，命中缓存 b"，`--force` 全量重编。
- 验收：两文件项目生成 2 个 `.o`；内容不变"重编 0，命中缓存 2"；改 `b.lm` 只重编 1 个；改造后 fib 1.010×、arr 0.952×、matmul 1.051×（抖动范围内）。
- 副作用：仓库根会出现 `.lumen-build/<产物名>/`，打包发布时需要忽略。

## P3 · 命名空间

计划写的是"codegen 加 `csym(module, name)`"，**实际换了做法**：在 AST 层做重命名（新增 `names.rs`），三个后端一行没改。

- `token.rs`：`Kw::Module`、`Kw::Export`（35→37）；`FuncDef` 加 `module` / `exported`；`parser.rs` 的 `funcdef(module, exported)` 加参数，新增 `module_block()`（缺 `end` → E2004，`export` 后不是 function → E2001）。
- `names.rs::resolve(&mut Program)`：收集每个模块的私有函数（非 export 且非 main），定义名改成 `{module}__{name}`，并把函数体内所有引用（Name/Call/Spawn/赋值目标/LValue.base）同步替换，最后修 `segments.funcs` 里的旧名。
- **顺序坑**：`resolve` 必须在 loader 的 `parse` 之后、`merge` 之前（每个文件单独 resolve），否则 merge 的重名检测先炸，直接报 `重复定义函数 helper`。
- 语义边界（已写进手册 2.2 与语法规格）：导出函数保持原名且全局唯一；私有函数可跨模块同名；`main` 永不改名；结构体不参与命名空间。
- 验收：两模块各有 `helper()` 分别输出 11/22，两档一致；同名 `export` 报重名。

## P4 · 错误传播（廉价版，没上 `?`）

- `rt.rs`：`lm_set_error` / `lm_last_error` / `lm_clear_error` / `lm_has_error` 四个函数 + 一个 256 字节槽。
- **关键设计**：槽写成 `static char lm_errbuf[256]`，靠 `split_rt()` 切成"头里 `extern` + `rt.o` 里唯一实例"。这样 `set_error` 在 A 模块写、`last_error` 在 B 模块读，拿到的是同一块内存；如果写成各 TU 的 static，多模块下语义直接断掉。
- 坑：`has_error` 初版返回 `i64`，而 C 后端把它当 `lm_val` 用，链接期报 `incompatible types`；改回 `Vint(...)`。
- 坑：`extern char lm_errbuf[256];;` 双分号——`split_rt` 拼接时没剥掉原声明的 `;`。
- 接入四处：`checker` 内建签名、`interp` 内建分支 + `is_builtin` 名单（+ `Interp.errbuf` 字段）、`codegen` 的 `builtin_c_name`、自举侧 `codegen_part.lm` 的同一张表。
- 验收：解释档与编译档输出逐字节一致（`5 / 0 / 出错: 除数为零 / 0`）；跨模块用例（`lib.lm` 里 set、`main.lm` 里读）两档都是 `跨模块出错 / 1`。
- 没做的：`?` 短路、`Result` 风格、errno 传递。计划里本来就建议"先别上 `?`"，这一版就是那个替代方案。

## P5 · 闭包

复用 parfor 的 `lm_pf_*_ctx` 思路，但没有复用代码——它是"一次性、单线程、不逃逸"的特例，闭包要能嵌套、能存变量、能返回。

- `ast.rs`：`Exp::Closure { params, ret, body }`；新增 `free_vars()`（保守候选集：体内引用到的名字减掉形参/体内局部声明）。
- `parser.rs`：`primary` 加 `function` 分支（`closurelit()`）；`starts_exp()` 加 `Kw::Function`（否则 `return function...` 被当成空 return）；`base_type` 加 `(T)`（为了写出 `(fn() -> int)[]`）。
- `checker.rs`：闭包表达式推 `Type::Fn(参数类型, 返回类型)`；`check_call` 支持"变量是函数类型"与"`fs[0](...)` 这种表达式形式的可调用值"。
- `interp.rs`：`Value::Closure(Rc<ClosureVal>)`，创建时把自由变量从作用域里按值拷进 `caps`，`call_closure` 建新作用域跑。
- `codegen.rs`：每个闭包生成 `lm_cl_N_env` 结构体 + `static lm_val lm_cl_N(void* ep, i64 argc, lm_val* a)`；创建点 `malloc` 一块 env、逐字段 `lm_clone` 装进去，值是 `lm_mkfn(lm_cl_N, envN)`。闭包体一律走装箱值（先保证正确，不追性能）。
- `rt.rs`：加 `T_FN`、`lm_fnobj { fp, ep }`、`lm_mkfn()`、`lm_call_fn()`——闭包就是个普通 `lm_val`，所以能存变量、进数组、当参数/返回值。
- 坑：`local f = function...` 之后 `f(10)` 生成成 `Vvoid()`——`vtypes` 只登记了形参类型，没登记闭包字面量的类型。在 `Stat::Local` 生成处补登记后正常。
- 坑：`[]` 空数组推不出元素类型（`E3015`），闭包数组必须先标注 `local fs: (fn() -> int)[] = [];`。
- 验收：`/tmp/p5` 两组用例（捕获、高阶、返回闭包、循环里建多个闭包、数组存闭包）解释档与编译档输出一致：`42 / 13 / n=7 / 0 / 20`。
- 没做的：JIT 编译闭包（含闭包的函数自动退回解释）；闭包作为结构体字段；自引用递归。

## P6 · 工程化

三件都做了，都是"够用"而不是"完整"：

1. **`lumen.toml`**（新增 `src/toml.rs`，手写解析，不引 serde）：`[package] name/version`、`[build] entry/sources/out/safe`。`build` / `run` / `fmt` 在没有文件名时自动读它。验收：`src/main.lm` + `import util.lm` 的项目，`lumen build` 不带参数 → 2 个模块 → 输出 `demo` → 运行 42。
2. **`lumen fmt`**（新增 `src/fmt.rs`）：只做三件不改变语义的事——按块深度重排缩进、删行尾空白、连续空行压成 1 行；`--check` 只报不改。块深度用**词法层**统计（`function`/`if`/`while`/`for`/`parfor`/`module`/`type` 开，`end` 闭），不碰行内空格与分号。验收：乱缩进文件 → `--check` 返回 1 → 格式化后 `run` 输出不变 → 再跑 `--check` 返回 0（幂等）。
3. **`lumen lsp`**（新增 `src/lsp.rs`）：stdio + JSON-RPC 2.0，手写迷你 JSON（继续零依赖）。支持 `initialize`/`initialized`/`shutdown`/`exit` + `didOpen`/`didChange`/`didSave`/`didClose`，全量同步，诊断=编译器前端（语法优先，过了再跑 checker）。验收：脚本化会话跑通——类型错 `E3003`、修好后诊断为空、语法错 `E2001`、`shutdown` 回 null、`exit` 退出码 0。
   没做：补全、跳转、重命名、range 格式化、增量文档同步。

## 与计划不一致的地方（如实记录）

1. **P3 没动 codegen**：计划写"集中成 `csym(module, name)`，别散着改"，实际是 AST 改名，后端零改动——因为三个后端都要改，而 AST 只有一处。
2. **P4 没做 `?`**：按计划里的"替代方案"执行，只加了错误槽。
3. **P2 的 `link.rs` 没单独建**：逻辑写进了 `main.rs` 的 `build()`（`write_if_changed` + `single_fresh`）。模块化更好看，但当时改动面更小。
4. **`lmtypes.h` 没做**：结构体仍是每个模块各自 `typedef`。目前不冲突（都是 `static`），代价只是头文件重复解析；跨模块共享结构体定义等真需要时再做。
5. ~~**P6 的 `[deps]` 与增量缓存持久化没做**~~ **本轮（w2p4）已补**：`[deps]` 本地路径依赖与 `manifest.json` 落盘缓存见文末「实施记录 · w2p4」。

## 下一步真正该做的（按收益排）

1. ~~用这套工具链写一个 2 万行的真项目，压力测试撞墙点~~ **已完成**：`stress/` 的 tbox 工程，22528 行 / 131 编译单元 / 24 个子命令，实测数据与 8 条撞墙点见 `stress/REPORT.md`。
2. `lmtypes.h`：结构体描述符已改成"定义模块生成、其余模块 `extern`"（v0.3.1），跨模块共享布局这条路已经走通，剩下的只是把 `lm_stdesc` 的声明也提到公共头。
3. 闭包进 JIT（现在含闭包的函数整段退回解释，写回调很吃亏）。
4. `?` 短路——但要先有真项目统计"错误处理代码占比"，别凭感觉上。

## v0.3.1 · 压测后的三项修复

压测（`stress/REPORT.md`）暴露的 8 条撞墙点里，前 3 条已修：

| 问题 | 根因 | 改动 |
|---|---|---|
| 编译档数组字面量读错数据 | `int[]` 有 `T_IARR`（紧凑）与 `T_ARR`（装箱）两种表示，字面量在推不出元素类型时退成装箱，形参却按 `i64*` 直读 | 字面量按元素类型推断表示；调用点把形参类型传给实参；形参/局部入口加运行时归一化 |
| 解释档字符串拼接丢字节 | `..` 走 `format!` → `from_utf8_lossy`，单字节被替换成 3 字节 U+FFFD | 改按原始字节拼接，与 C 后端 `memcpy` 对齐 |
| 改公共类型全量重编（80.9 s） | 每个模块各背一份全量结构体描述符 | `Segment` 加 `structs`，描述符只在拥有者模块生成，其余出 `extern`；降到 2 个模块 / 3.5 s |

同时暴露一条新的语言约束：**结构体字段顺序是 ABI**。同一个字段追加在末尾只重编 2 个模块，插在开头就是 112 个——因为紧凑结构体按字段下标访问。已写进 `README.md` 的「已知边界」。

## v0.4.0 · Wave-1（2026-12-18）

本轮合并的能力均可在仓库内直接核对（语法用例 `grammar-tests/valid/v32_question.lm`，标准库示例与黄金输出在 `std/`，清单见 `docs/std.md`）：

- **`?` 短路错误传播**：`local v = read_num()?` / `f()?`；错误槽非空时按返回类型零值提前返回，错误槽保留给调用方；含 `?` 的函数不进 JIT，自动退回解释执行。
- **`lumen fmt` 行内规范化**：按 lexer token 位置规范化运算符、逗号、括号与注释前间距；token 覆盖不全的行整行跳过；幂等，`--check` 语义不变。
- **`lumen lsp` 补全与跳转定义**：关键字/内建/函数/类型/形参/局部补全，函数与类型/局部支持同文件及跨 import 文件跳转定义。
- **标准库 `std/` 第一批**：`math` 10 个、`string` 15 个（字节语义）、`list` 10 个（按元素类型分函数），附示例与逐字节黄金输出。
- **`lumen new <name>` 脚手架**：生成 `lumen.toml` / `src/main.lm` / `.gitignore`；目录已存在退出 1，非法工程名退出 2。
- **CI 与打包**：Linux 上 build / test / 自举固定点 / `verify.sh` 四个独立 step，Windows 仅 release 编译冒烟；`scripts/package.sh` 产出带 SHA256SUMS 的发行包。

## v0.10.0 · Wave-7（2026-12-20，当日第二轮）

三个代码工作包（S17 I/O 原因分级 / S21b hover 跨 import / S3c2 收窄版闭包 env 生命周期）+ 工程健康 + 官网 v0.10.0 并行，Rust 程序员当日 3 名（理由：S4 要改 `rt.rs` 与 P1 抢文件，S6 依赖 P1/P2 的口径，S22 只剩测试、S9 需先设计、S10 无 Windows 机器；真正互不重叠的实质包正好三个）。刻薄项目经理在干净基线 `3ae99f6` 上逐包复跑：五包零阻断、两条必修，总管合并时修掉。审查原文 `dev/reviews/2026-12-20-wave7.md`，派单与收工记录 `dev/waves/2026-12-20-wave7.md`。

- **S17 I/O 失败原因可辨别**：新内建 `io_error_code()`（`0/2/13/21/1` 五档码）进 `builtins.rs` 单一表 → 解释档 `io_err_code` 槽与 `classify_io_errno`、C 后端 `lm_io_err_code` 全局槽与 `lm_fs_classify`（沿用 `lm_errbuf` 的 `split_rt` 口径）、`selfhost/codegen_part.lm` 内建映射；`std/fs.read()` 四类文案统一带路径、`append()` 不再吞读原因。顺带修掉 `read_entire` 读目录时 `ftell` 返回 `LONG_MAX` 导致的空指针解引用。
- **S21b hover 跨 import**（接 v0.9.0 的 S21 收窄版）：hover 的类型解析从「只看当前文档 AST」扩成「当前文档 + 传递 import 的工作区」，canonical uri 入 seen 集合做环保护；`chan/future/shared` 的真实方法签名进 hover；`fn` 接收者仍写「不支持」。
- **S3c2 收窄版**：先把事实变成可观测量——`LUMEN_JIT_ENV_STATS=1` 报 `env: alloc/free/bytes`；env 缓冲改「16 字节头部记长度 + 负载」布局；只有「闭包字面量直接作被调者」这一**静态可证**的窄情形在调用返回后归还 env，逃逸形状一律保持泄漏并写进 `docs/closure-env-lifetime.md`（含上界与将来做 GC/RC 的前提）。
- **工程**：`bench/guard.sh --json`；CI 归档 `guard-report-<run_id>-<sha>`；`lumen version` 死代码修复（版本号单源到 `CARGO_PKG_VERSION`，新增 `tests/version.rs`）；IIFE 合成函数缺失时的静默零改为响亮中止。
- **验收**：见 `dev/waves/2026-12-20-wave7.md` 的验收表（本轮实跑）。

## v0.9.0 · Wave-6（2026-12-20）

三个代码工作包（S15 墙钟 / S3c 闭包 JIT 阶段三 / S21 收窄版 hover）+ 工程闸门 + 官网 v0.9.0 并行，Rust 程序员当日 3 名（理由：S17 与 P1 抢 `rt.rs`/`interp.rs`，S22 只剩测试文件边际价值低且 4 核要留给编译与复核，真正互不重叠的实质包只有三个）。刻薄项目经理在干净基线 `2e4889b` 上逐包复跑，四包通过、w6sys 因 M1 打回，修掉后合并。审查原文 `dev/reviews/2026-12-20-wave6.md`，派单与收工记录 `dev/waves/2026-12-20.md`。

- **S15 墙钟与解释档时钟源**：新内建 `time_ms()` 进 `builtins.rs` 单一表 → 解释档 `SystemTime`、C 后端 `lm_time_ms`（`CLOCK_REALTIME` / Win32 `GetSystemTimeAsFileTime`）、`selfhost/codegen_part.lm` 映射；解释档 `call_extern` 补 `clock()`；`std/time` 增 `wall_now/wall_ms_since/wall_elapsed_str`。四档探针（解释 / 默认 C / `--legacy` / lumenc2）实测一致。
- **S3c 闭包 JIT 阶段三**：根因是「副本的副本」——合成函数体再次克隆后，内层闭包字面量地址与 `clo_map` 对不上。改为 `build()` 开头深克隆一次 `Program`，提升/扫描/代码生成共用同一份 AST；新增 `CapTy::EnvPtr` 表示被捕获的闭包句柄（env 槽存内层 env 指针，编译期解析合成名直接 `FuncRef`）；传递闭包后剔除无引用的死入口。`jit_closure3.rs` 9 形状三档一致，v2 内核 JIT 集合逐个不掉。
- **S21 hover 收窄版**：后缀链（调用 / 索引 / 字段）逐段求类型 + 位置分层作用域；`f().x`、`arr[i].x`、`map[k].x`、多段链、字面量推断、块级与闭包形参遮蔽全部覆盖；未知保持「未知类型」，不编造。`lsp_hover_scope.rs` 11 用例 / 14 断言，既有 LSP 测试零改动。
- **工程**：CI Linux job 补 fastcmp；`fastcmp.sh` 修掉「缺产物/问题恒 exit 0」两处闸门缺陷，并显式跳过 7 个设计性不可原生构建的语法 fixtures；`package.sh --tag` 缺参防护；`lm_parfor` 线程函数改为 pthread 口径的 `void* (*)(void*)`，修 ubuntu 新 GCC 下 CI 红。
- **验收**：`cargo test` 142/0；自举固定点成立 + 21 示例；verify 21/21 双档；fastcmp 55 一致 / 7 跳过 / 0 问题；guard 九内核全在 25% 内。

## v0.8.0 · Wave-5（2026-12-19，当日第二轮）

三个代码工作包（S12 / S19 / S14+S16）+ 工程闸门（S18）+ 官网站内搜索并行，Rust 程序员当日 3 名（理由：S15 `time()` 与 S3c 都必须动 `builtins.rs` / `jit.rs`，与 S12 抢同一批文件；真正文件互不重叠的只剩 S12、LSP hover、运行时语义回归三个包）。刻薄项目经理逐包在干净基线 `a4ce05d` 上复跑，五包通过；合并后总管修掉审查发现的预存在缺陷。审查原文 `dev/reviews/2026-12-19-wave5.md`，派单与收工记录 `dev/waves/2026-12-19-wave5.md`。

- **S12 内建名单真正的单一来源**：`BuiltinSig` 增 `c_name`，`codegen::builtin_c_name` 与 `jit::BUILTIN_NAMES` 两张 27 条手抄表删除；`builtins_table` 增加「每个 `c_name` 在 `rt.rs` 真有定义」的断言，并实测改错一条会判红。
- **S19 LSP hover**：`hoverProvider: true`；变量 / 形参 / 函数 / 内建 / 结构体类型 / 结构体字段六类符号，空白处 `null`；复用 `LineMap` 的 UTF-16 换算；`lumen/tests/lsp_hover.rs` 8 用例。
- **S14 结构体数组写回回归**：`lumen/tests/struct_array.rs` 覆盖 8 种形状（元素字段赋值、整元素重赋值、传参共享缓冲、嵌套结构体数组、`for..in`、扩容后写回、空字面量起步、结构体字段里的空数组），三档逐字节比对。
- **S20 `--legacy` 结构体数组段错误（本轮发现并修复）**：紧凑 SARR 登记改为只在 `fast` 后端生效，legacy 退回通用装箱数组；`local a: Point[] = []; push(a, …)` 从 exit 139 变为三档一致。
- **S16 错误文案三档统一**：`read_file_ok` / `write_file_ok` 的 `last_error()` 去掉解释档的 `(os error N)` 尾缀，与 C 侧 `strerror` 逐字节一致；`lumen/tests/fs_error_text.rs` 锁死。
- **S18 `package.sh` 闸门**：平台 / 离线 / 缺 `gh` / 工作树脏 / 标签不一致各有专用诊断与退出码，`--force-platform` 显式覆盖并告警。
- **官网与 README**：纯前端站内搜索（DOM 现算索引、`/` 聚焦、键盘导航、焦点回填）、skip-link 与 `aria-current`；README 章节顺序对齐官网导航。

## v0.7.0 · Wave-4（2026-12-19）

三个代码工作包（S11 / S7 / S3b）+ 系统优化（S13）+ 官网收口并行，Rust 程序员当日 3 名（理由：S11 一次占住 `rt.rs`/`interp.rs`/`checker.rs`/`codegen.rs`/`builtins.rs`/`selfhost` 六处，把 S4/S12/S14/S15 全挡住，真正互不重叠的只剩三个包）。刻薄项目经理逐包在干净基线复跑，无打回项。审查原文 `dev/reviews/2026-12-19-wave4.md`，派单与收工记录 `dev/waves/2026-12-19.md`。

- **S11 非致命文件内建**：`read_file_ok` / `write_file_ok` / `file_exists` 进 `builtins.rs` 表、解释档、`codegen::builtin_c_name`、`rt.rs`（`static inline`，经 `sync_rt.py` 同步到 `selfhost/rt.c`）与 `selfhost/compiler.lm`；失败写错误槽返回零值，旧 `read_file`/`write_file` 的 fatal 语义原样保留。`std/fs.lm` 的 `write`/`append`/`exists`/`read` 全部改为可返回失败，`exists` 不再经 shell。回归 `lumen/tests/fs_ok.rs`（三档逐字节）。
- **S7 LSP 增量同步**：`textDocumentSync = 2`，`didChange` 支持带 range 的增量编辑，位置按 UTF-16 码元换算（复用 `LineMap::offset_at`），越界截断/忽略不 panic。回归 `lumen/tests/lsp_incremental.rs`：4 次增量编辑后的补全帧体与一次性全量替换逐字节一致；含中文、emoji、CRLF、越界、全量替换五类用例。
- **S3b 闭包 JIT 阶段二**：捕获标量（int/bool/float）的闭包升格为带隐藏 `env` 首参的合成函数，捕获值按声明时快照打包（`jit_rt::lumen_jit_env_new` 分配）；调用点直接调用。容器捕获 / 进容器 / 跨函数传递仍退回解释。回归 `lumen/tests/jit_closure2.rs`；21 个示例 `LUMEN_JIT_DEBUG` 集合前后逐字节一致。
- **S13 护栏稳健口径**：`bench/guard.sh` 改为「5 子轮 × 3 次、子轮取最小、再取中位数」，新增 `--repeats`、`--help`、方差标注（CV% / 上抬带 / 高方差标签）；25% 门槛不动。误报与检出两组实验（噪声满载、人为 +30% 拖慢）写在 `bench/BENCH.md` 与本轮 wave 记录里。
- **官网/README 收口**：移动端菜单 `Esc` 关闭与外部点击关闭、复制失败降级提示（Clipboard API → `execCommand` → 文案提示）；外链集合零新增、内联 JS `node --check` 通过。
- **仓库清理**：删除误提交的 `lumen/src/lib.rs.orig`。

## v0.6.0 · Wave-3（2026-12-18）

七个工作包并行（5 个 Rust 包 + 系统优化 + 官网版式），刻薄项目经理逐包在干净基线上复跑。一个包被当场打回（`std/time.lm`，卡在编译器侧重复符号），由总管修完编译器后重新放行。审查原文见 `dev/reviews/2026-12-18-wave3.md`，派单见 `dev/waves/2026-12-18.md`。

- **`bool[]` 三档打通**：运行时 `lm_push` / `lm_idx_get` / `lm_idx_set` 补 `T_BARR` 分支，codegen 补 `for..in` 的 `bool[]` 特化；`std/map.lm` 的 `used` 回到 `bool[]`。回归 `lumen/tests/barr.rs`。
- **`[deps]` 传递性**：`Manifest` 新增 `resolved_deps_transitive()`（先直接、再层序 BFS，canonicalize 去重，环报错带完整路径，无 toml 当叶子）；`main.rs` 只在「用 lumen.toml 取 entry/sources」的分支切换，显式给文件名时仍不读 toml。
- **`std/` 第三批**：`fs.read/write/append/exists/join/lines`、`time.now_sec/ms_since/elapsed_str`，边界（I/O 失败受控退出、`exists` 经 shell、CPU 时钟）写在文件头与 `docs/std.md`。
- **内建名单单一来源**：`lumen/src/builtins.rs` 一张表驱动 checker 类型判定、interp 识别、LSP 补全；反向测试防"加表不实现"。
- **闭包进 JIT（阶段一）**：零捕获闭包 + 直接调用编进机器码，其余形状继续安全退回解释；A/B 对比证明原有可 JIT 集合未缩小。设计与后续阶段见 `docs/JIT-CLOSURE.md`。
- **多段编译 extern 包装去重**：`generate_fast_module_owning` 增加 `own_wrappers`，只有第一个模块出 `lm_ext_x` 定义，其余只出原型；修掉 `multiple definition`，`std/time.lm` 因此在默认 `lumen build` 路径可用。
- **工程健康**：`dev/verify-all.sh` 接入 `bench/guard.sh`（第六项，`SKIP_GUARD=1` 会明写跳过）；`scripts/package.sh` 补前置检查、`--tag` 校验、包内条目复验与 `SHA256SUMS` 自验；CI 增加 `jq` 预检。
- **官网与 README**：移动端导航、代码块复制、滚动高亮、`prefers-reduced-motion`、焦点可见与跳转链接，灰字对比度 3.48 → 4.83。

## v0.5.0 · Wave-2（2026-12-18）

五个工作包并行：修掉 Wave-1 审查定级最高的编译器缺陷，并把工程化再往前推一格。

- **内建遮蔽统一**：用户定义优先于内建（局部 → 顶层用户函数 → extern → 内建兜底），调用表达式、标识符当值、checker 签名判定三处口径一致；`std/string.lm` 的 `len`/`substr` 因此在解释档与 C 后端行为一致。
- **标准库 `std/` 第二批**：`map`（string→int 开放寻址哈希表，负载因子 >0.7 双倍 rehash）、`set`（int 集合，排序数组 + 二分）、`json`（转义与序列化原语），三示例三档（解释 / 编译 / golden）逐字节一致。
- **`lumen lsp` 重命名与范围格式化**：`textDocument/rename`（函数/类型/局部/形参，跨 import 文件的双 uri edits，拒绝关键字、内建、`main`、非法名）、`textDocument/rangeFormatting`（只改请求范围内的整行，范围外字节零改动）。
- **性能护栏**：`bench/guard.sh` 用 v2 九内核跑 N 轮取中位数，对照 `bench/baseline.json` 本机实测基线，超阈值（默认 25%）或校验和漂移即 exit 1；CI 上加 60% 容差、`continue-on-error` 的观察 step。
- **`[deps]` 与增量 manifest**：见下。

### `[deps]` 与 manifest 细节

### 做了什么

1. **`[deps]` 解析**（`src/toml.rs`）：`Manifest` 新增有序 `deps: Vec<(String, String)>`；`resolved_deps()` 把相对路径按 lumen.toml 所在目录拼绝对路径，目录不存在/不是目录时报错并指明依赖名。loader（`src/loader.rs`）新增 `load_with_deps`：import 先在发起文件同目录找，找不到再按 `[deps]` 顺序搜依赖根目录；循环 import 检测、visited 去重、重名函数/类型检测全部沿用原逻辑，没有另写一套。
2. **manifest 落盘**（新增 `src/manifest.rs`，手写最小 JSON，继续零第三方依赖）：`.lumen-build/<产物名>/manifest.json` 记录每个模块的源码 FNV-1a 64 内容哈希、目标 `.o` 名、cc 参数与 cc 名。哈希只依赖源码字节，不含系统时间/随机数，可跨机器复现。命中条件：`--force` 未置位、`.o` 存在、哈希/目标名/参数/cc 全一致；拿不到源码内容时保守判未命中，宁可多编不许错编。manifest 缺失、损坏、JSON 解析失败或版本号不符 → 忽略并全量重建，解析过程不 panic。
3. **测试**：`tests/deps.rs`（跨工程正向构建 + dep 不存在报错 + 相对路径按 toml 目录解析）、`tests/manifest.rs`（命中 0 重编 / 单文件改动只重编 1 / 损坏 manifest 全量 / 版本不符全量）。

### 实测记录（release 二进制，4 核）

- 独立工程 A + 依赖目录 `std/`：`import "math.lm"` 命中 `std/math.lm` 的 `gcd`，`gcd(12,18)=6`、`gcd(-12,-18)=6`。
- 同一工程连续构建：无改动 → `重编 0，命中缓存 2`；改 `main.lm` 一个文件 → `重编 1，命中缓存 1`；删掉 manifest.json → `重编 2，命中缓存 0`；写乱码 manifest 与版本号 99 的 manifest 均全量重建。
- 回归：`cargo test --offline` 59 项（原 52 项未删未改）全绿；`FAST=1 ./verify.sh` 解释档/编译档各 21/21；`selfhost/bootstrap.sh` 固定点成立、21 个示例输出与黄金值一致。

### 边界与没做的

- 依赖目录里若有自己的 `lumen.toml`，本轮不递归读取其 `[deps]`（传递性依赖留待后续）。
- `--legacy` / `--emit-c` 单 TU 路径仍走原来的内容比对 + 时间戳判断，未接入 manifest。
- 命中缓存时前端代码生成仍按既有流程跑一遍（生成的 `.c` 由 `write_if_changed` 内容比对保留），manifest 跳过的是 cc 编译与时间戳比对。
- dep 名目前只用于报错信息，还没有命名空间隔离；两个依赖目录提供同名 `.lm` 时按声明顺序先到先得。

---

## 实施记录（v0.11.0）：内置框架层

**做了什么**：把 GUI（X11）、TCP、系统原语作为**编译内置**沉到运行时（`rt.rs` 的 C 块 + `interp.rs`
的解释档实装 + `builtins.rs` 单一来源表 65 条），再在语言侧写 10 个框架模块和一个「超大型」演示
（`apps/consoled`：HTTP 服务 + GUI 看板 + 采样线程）。设计取舍、原语签名、模块清单、约束与验收
证据全部在 `docs/framework.md`。

**为什么这么切**：语言没有全局变量、没有指针算术、没有结构体布局控制，`XEvent`（192 字节联合体）、
`sockaddr`、`DIR*` 这类东西不可能在 Lumen 侧拼出来——唯一诚实的位置就是运行时。反过来说，凡是
「靠 int/string 就能表达」的（事件解码、路由表、日志格式、配置解析、调度器）都在 `.lm` 里写，
这样它们能被同一套断言式自测覆盖，也能被用户直接改。

**实测**：`lumen build` 出 12 个原生程序全部运行；6 个自断言演示 PASS/FAIL 全过；Xvfb 截图做像素
统计断言；curl 断言 13 项。**代价**：无头环境必须自带 Xvfb，GUI 截图断言依赖 Pillow；文本只支持
ASCII；HTTP 无 keep-alive。

**踩的坑已记入 `docs/CHANGELOG.md`**，其中「增量缓存不跟踪运行时头」是本层暴露出的最严重问题：
`static inline` 内建编进模块 `.o`，改运行时却命中旧对象，表现为「改了没生效」。

---

## 实施记录（v0.12.0）：填坑与"界面说中文"

**做了什么**：不加新框架，把 v0.11.0 留下的五个窟窿补掉——自举编译器的内建表（29/65 → 65/65）、
`selfhost/rt.c` 与 `rt.rs` 的 689 行同步缺口、跨模块未初始化结构体局部变量、单 TU 构建的缓存口径、
LSP 的 `[deps]` 依赖根解析；再把 GUI 文本从 X11 核心字体换成 Xft 可选后端，让界面能显示中文。

**为什么先把这些做完**：v0.11.0 交付了 10 个框架模块和 3 个演示应用，但那批能力有一条是"只有 Rust
编译器这条链能用"——自举出来的编译器不认框架内建，调用点被静默填成 `Vvoid()`，退出码 0、零报错、
程序跑起来是空的。一个"编过了、跑起来是空的"的自举链，比少一个模块严重得多：它会让后面每一轮的
自举验证都变成假绿。所以本轮的第一优先级不是新功能，而是让自举链重新诚实，并把这条错误做成闸门
（`tests/builtin_selfhost_parity.rs` + `bootstrap.sh` 第 6 步框架冒烟）。

**中文界面为什么值得单独做**：项目文档一直是中文，但 GUI 示例只能显示英文——`lm_gui_text` 把非 ASCII
字节统统替换成 `?`。Xft 走 `dlopen`，不新增链接依赖，缺库时回退核心字体（实测回退版与 v0.11.0 的
截图整窗 0 像素差），所以"能不能显示中文"变成了运行时环境问题而不是编译期硬依赖。

**实测**：`cargo test` 181 passed / 0 failed；自举固定点 C1==C2（193,954 字节 C）+ 21 示例 + 框架冒烟；
`verify.sh` 双档 21/21；`fastcmp` 一致 55 / 问题无；`verify-framework` 34/34；`guard` 九内核全在 25% 容差内。

**代价与遗留**：Xft 只有两档字号、单字体家族回退链、不支持 emoji/彩色字形；自举编译器的未知名字报错
没有行号（AST 无位置信息）；LSP 只做单级 `[deps]`（未递归传递依赖根）。另外本轮发现 `arr` / `struct`
两个内核相对 v0.6.0 基线慢约 4 倍，已用交替 A/B 证明不是本轮引入，重录基线恢复护栏可用，并把定位
这件事作为 **S25** 交棒给下一轮——**重录基线不等于这笔账不用还**。

## 实施记录（v0.13.0）：错误能定位、基准不再骗人

**做了什么**：运行时错误统一带 `[文件:行]`（三档一致）；LSP 接上 `[deps]` 传递依赖根并新增
`textDocument/references`；标准库补 `std/sort.lm`（原地堆排序 + 二分）与 `std/test.lm`（断言家族 + 计数）；
护栏加机器状态指纹并把上一轮的"9 内核慢 4 倍"查清——那是量测伪影，不是回归。

**为什么先做错误定位**：编译期错误早就有 `file:line:col`，运行时错误却只有一句中文。几十行的程序还能靠猜，
几百行就只能 `print` 大法。这条是"用户一试就撞"的洞，比再加一个框架模块优先。代价是每语句可能要写一次位置，
所以实现上只在**可能失败的语句**前写行号、文件名只在入口写一次——实测九内核最大偏差 +6.7%（红线 8%）。
JIT 出口本轮没接（`jit.rs` 归别的包），已在 BACKLOG 留痕。

**S25 的账怎么算的**：v0.12.0 收工记录把 `arr` / `struct` 慢 4 倍列为次日首选，并按纪律做了 A/B
（在打补丁的树上比"干净基线树"），两边都是 38 ms，于是判定"不是本轮引入"，重录基线了事。
本轮换成**跨版本** A/B：同一会话里用 v0.6.0 与 v0.12.0 两个编译器编同一份内核源码，交替各 5 次取中位数，
结论是九个内核零回归（`arr` 快 10%、`struct` 快 30%）。真正的线索是 `matmul`：代码零改动，基线记 5.354 ms、
实测 7.30 ms——同一份代码不可能这样，只能是**基线本身与今天不可比**。根因是基线记在 7 个 agent 同时编译的
负载档，而 `arr` / `struct` 是访存带宽敏感内核。所以这一轮的修法不是重录，而是让护栏能识别机器状态：
固定的内存带宽探针 + `cpu_model` / `nproc` / `loadavg` 指纹，读数与基线状态不符就明说"不可比"。

**实测**：`cargo test` 187 passed / 0 failed / 3 ignored；自举固定点 C1==C2 + 21 示例 + 框架冒烟；
`verify.sh` 双档 21/21；`fastcmp` 一致 55 / 问题无；`guard` 九内核全在 25% 容差内（基线本轮空载重录，带指纹）。

**代价与遗留**：JIT 编译出口的除零/越界仍只有原文案（本轮 `jit.rs` 被另一包占用）；原生档非 `main` 函数
出错时文件标签沿用入口文件名（行号准确）；`std/test.lm` 的计数载体是进程环境变量（语言没有模块级变量），
同进程多套件要先清键；`references` 是词法层匹配，不做遮蔽/类型推导；依赖根缓存不监听 toml 热改。
`std/sort.lm` 只有 int / float / string 三套，没有泛型（S9 未做）。

## 实施记录（v0.14.0）：报错都要指到行

**做了什么**：`lumen run` 里被 JIT 接手的热函数，整数除零 / 取模零出口补上 `[文件:行]` 并把文案统一成
`整数除以零` / `整数取模零`（改前是 `除法的除数为 0`、无位置）；自举编译器 `lumenc` 的"未定义的函数或内建"
"未知方法"报错接上调用点行号；`--safe` 边界检查与结构体数组剩余形状锁成回归网。

**为什么这轮只做这件事**：v0.13.0 把运行时错误的位置补了一半，但用户真正天天用的是 `lumen run`——
解释器会把热函数交给 JIT，而 JIT 的故障出口是另一套代码（`jit.rs` / `jit_rt.rs`），一句话都没带位置。
"编译出来报得出、`run` 起来报不出"是最难解释给用户的那种不一致。另一半是自举链：`lumenc` 是给
`selfhost/` 用的编译器，它报"未定义的函数"只说文件名，一个两千行的 `compiler.lm` 里靠人眼找等于没有。

**JIT 侧怎么做的**：位置信息沿 `gen_block/gen_stat/gen_exp` 透传，故障调用带上"行号（立即数）+
文件名（指针，函数入口写一次）"两个实参，`jit_rt::fatal_msg()` 统一格式化，`line <= 0 || file == NULL`
就优雅降级。这样热循环里没有新增全局写，护栏九内核在 25% 容差内。

**自举侧怎么做的**：`selfhost` 的 AST 一直不存位置，但 `Node` 的构造只有三个工厂（`nd` / `nd_s` / `nd_i`），
且 Lumen 支持命名式部分字面量，所以"末尾追加 `ln: int`"是零成本的（结构体字段只能追加在末尾是项目 ABI 纪律）。
`parser.lm` 在构造调用/方法节点时把 token 行号填进去，`codegen_part.lm` 的两处 `error(...)` 取 `call.ln`。
`compiler.lm` 是 `mk.py` 的生成物，改完重跑生成并一起提交（复核时用"重跑 mk.py 后 git diff 必须为空"验过）。

**实测**：`cargo test` 210 passed / 0 failed（基线 202 + 新增 8）；自举固定点 C1==C2（195,190 字节 C）+ 21 示例
+ 框架冒烟；`verify.sh` 双档 21/21；`fastcmp` 一致 55 / 问题无；`guard` 九内核 25% 容差内。
自编译耗时未见回归（bootstrap 改前 12.1 s / 改后 8.9–9.0 s，差异在噪声内）。

**代价与遗留**：JIT 只接了除零/取模零两个出口（`__oob`/`oom` 当前端到端不可达，只对齐了文案）；
自举侧只接了行号没有列号，其他报错路径仍是文件名级；`--safe` 对"绑定后从未读取"的借用读不发检查
（死代码消除，非内存安全缺陷）；同一程序 fast 报错行号比 legacy/interp 晚一行（借用读把检查推到解引用点）；
字符串越界文案三档仍不一致。后三条已进 `dev/BACKLOG.md`（S29 / S30）。

## 实施记录（v0.16.0）：工具别自己添乱，标准库把话说全

**三件事：JSON 能读了、格式化工具不再把 `elseif` 写歪、同一个越界只说一句话。**

### 1. `std/json` 补解析侧（S35）

模块头原来自己写着"只做序列化，不做解析"——框架里 `std/http` 拿回来的响应体在 Lumen 里没有任何办法取值。
本轮补了 10 个 API：`json_valid` / `json_error` / `json_type` / `json_get_raw` /
`json_get_string|int|float|bool` / `json_len` / `json_keys`，路径语法 `a.b[2].c`，根用 `""` 或 `"$"`。

两个实现层面的坑，都是实测踩出来的：

- **递归下降在 debug 解释档约 90 层就原生栈溢出**（`lumen/tests` 跑测试进程直接崩）。改成显式栈迭代，
  嵌套上限定 200 层，超过就 `set_error` 而不是崩。
- **`null` 的字面量是 4 个字节**，第一版写成 `i+3` 判类型，`json_type` 对 `null` 永远返回空——测试当场抓到。

边界全写进 `docs/std.md`：非法序列（`{`、`[1,`、`"abc`、`{"a":}`、尾随逗号、`01`、`1.`、`1e`）一律 `set_error` +
承诺零值；重复键后者覆盖、`json_keys` 按首现去重；转义含代理对。**既有 9 个序列化函数一行未改**
（`git diff` 只有新增），两套口径的分工写在模块头注释里。

### 2. `lumen fmt` 的 `elseif` / `else` 缩进（S34）

格式化工具格式化不了自家标准库：`std/*.lm` + `examples/*.lm` 31 个文件全过不了 `fmt --check`，
而 `fmt` 自己跑两遍结果一致——坏的不是幂等性，是缩进口径本身。根因是缩进记账只认行首 `end`，
没把 `elseif` / `else` 当成"与 `if` 同层、且不改变深度"，于是它们被多缩一级、分支体反与它们同层，
格式化后的代码结构看着就是错的。

修法是给 `scan()` 加行首关键字分类（`End` / `Alt`）：`Alt` 本行对齐上一层、行尾深度不变。
验收测试 `lumen/tests/fmt_else_indent.rs` 四条：规范输入逐字节不变、写乱版归一到规范版、幂等、
三层块嵌套核对，且每条都显式断言"解析成功"——否则解析失败原样返回也会造成假幂等。

修好之后仍有 30 个文件因**其它**既有规则（花括号内侧空格、`) :` 类型标注等）不通过；本轮把这 62 个
手写源文件（`std/` 38 + `examples/` 21 + `apps/` 3）用修好的 `fmt` 全部重排，闸门 0/62 全绿。
新闸门 `scripts/fmt-check.sh` 只查这三个目录：`grammar-tests/**` 的 invalid 夹具是**故意写坏**的、
`stress/**` 是畸形样本、`selfhost/*.lm` 里 `compiler.lm` 是 `mk.py` 生成物（格式化会污染自举固定点）、
`bench/**` 另有自己的口径——排除理由写在脚本头注释里。

### 3. 字符串越界文案三档统一（S30）

`rt.rs:1108` 是 `字符串越界，下标 5`（没有长度），`interp.rs:796` 是 `字符串越界：下标 5，长度 3`。
现在三档统一成后者的句式，并对齐既有数组样板 `数组越界：下标 X，长度 N`：

- `s[i]` 越界 → `字符串越界：下标 5，长度 3`
- `char_at` 越界 → `char_at 越界：下标 5，长度 3`

都带 Wave-10 的 `[文件:行]`，退出码都是 1。audit 顺带确认 `substr` 的两端是**夹紧**语义（不是越界错误），
`substr` 反区间返回空串，因此不进这条文案。`selfhost/rt.c` 由 `sync_rt.py` 重新生成后一起提交，
自举固定点不变（195,190 字节）。

### 4. 护栏基线按新宿主机重录（有 A/B 证据）

本机 CPU 从 `Xeon 6986P-C`（steal 9405）换成 `Xeon Platinum 8457C`（steal 400），`fib` 报 +27.0% 超阈值。
按纪律先做同机 A/B：`v0.15.0` 与 `v0.16.0` 各编九内核、交替 5 轮取中位数，九内核全部在 ±2.5% 内
（`fib` −1.0%、`loop` +0.1%、`sieve` −1.5%、`arr` −2.2%、`float` +0.9%、`map` −1.1%、`sort` −2.1%、
`struct` +0.3%、`matmul` −0.6%）。同机 `v0.15.0` 的 `fib` 也要 5.006 ms，基线 3.642 ms 是旧机器上录的。
**结论：零回归，基线过时**。证据落 `dev/artifacts/2026-12-25/ab-v0150-vs-v0160.md` + 脚本 + `ab-raw.txt`，
空载 `guard.sh --update` 重录后九内核全绿（`guard.json` 总体 pass）。

### 5. 验收

`cargo test` **224 passed / 0 failed**（含 GUI 6 + 1，Xvfb 下）；`bootstrap.sh` 固定点 **C1 == C2**（195,190 字节 C）；
`verify.sh` 双档 **21/21**；`fastcmp.sh` 一致 55 / 跳过 7 / **问题无**；`verify-framework.sh` **34 项**；
`guard.sh` 九内核全绿；`fmt-check.sh` **0/62**。`dev/verify-all.sh` 全绿（逐步计时落
`dev/artifacts/2026-12-25/timings.json`）。

### 6. 遗留

- `ord("")` 三档文案仍不一致（不是越界路径，本轮未动）；内建类型不符文案 native 缺 `，实际 <类型>` 后缀。
- JIT 的 `__oob` / `oom` 出口仍只对齐文案、端到端不可达（Wave-11 遗留）。
- `std/json` 不做通用对象模型（无 `json_set` / 无迭代器），只有路径取值；深层修改仍要重新拼串。
- fmt 的 `else if` 连写仍按两个关键字各自缩进，与 `elseif` 的观感不完全一致（不影响正确性，未改）。

## 实施记录（v0.17.0）：别把坏东西当好东西放行

三件事同一个毛病：工具链对"自己有毛病"这件事不说实话。

### 1. `lumen fmt` 对语法/词法坏掉的文件静默放行（S36）

**现象**（总管当场复现两次）：`print("abc);` 这种未闭合字符串，`lumen run` 明确报
`oops.lm:2:9: error[E1001]: 字符串字面量不能跨行`，而 `lumen fmt oops.lm` 与 `lumen fmt --check oops.lm`
都输出「oops.lm: 已是规范格式」并 **exit 0**。解析错误（`else if` 连写触发 `E2004 块未闭合`）同样被说成"已是规范格式"。
**后果**：上一轮刚上线的 `scripts/fmt-check.sh` 闸门对坏文件完全失明——一个连解析都过不了的文件能绿灯过闸。

**根因**：`format_src()` 在 `lexer::lex` / `parser::parse_program` 失败时 `return src.to_string()`，
与"本来就规范"不可区分；`do_fmt()` 只比字符串是否相等。

**修法**：新增严格入口 `format_src_strict(src, file) -> Result<String, String>`，错误串复用 lexer/parser 的
`SynError` 原文、前缀补文件名，格式与 `build`/`run` 完全一致（`文件:行:列: error[EXXXX]: 文案`）。
`do_fmt` 改用 strict：坏文件 stderr 报错、**一字节不写回**、整体 exit 1；多文件时坏文件逐个报、好文件照常格式化。
`format_src()` 的宽松语义原样保留——LSP 的 `rangeFormatting` 要的是"能改就改，不能改就跳过"，
不该因为文件别处有错就整份拒绝。0 字节空文件仍是 exit 0（不误报）。

**回归网**：`lumen/tests/fmt_parse_error.rs` 8 个用例，7 个形状（未闭合字符串 / 非法字符 `&` / `else if` 连写 /
漏 `end` / 缺 `then` / 多余 `end` / 空文件）+ 合法文件逐字节不变。

### 2. 内建参数「类型不符 / 取值非法」文案三档统一（S37）

**现象**：`ord(1)` 在编译档说 `ord 需要 string`、解释档说 `ord 需要 string，实际 1`——那个"实际"打印的是
**值**不是**类型**；`ord("")` 编译档 `ord("") 非法`、解释档 `ord("") 非法：空字符串`。

**修法**：统一为 `<内建> 需要 <期望类型>，实际 <实际类型名>` 与 `<内建>(<实参>) 非法：<原因>`。
七个内建对齐（`ord` / `parse_int` / `parse_float` / `char_at` / `substr` / `find` / `push`，`find` 拆成首参/次参两次检查）；
类型名走一张共享词表：native 侧新增 `lm_typename(lm_val)`（按 `T_*` 枚举），解释档复用既有 `val_kind()`，
14 个类型名逐字一致（int / float / bool / string / 数组 / map / 结构体 / 指针 / 函数 / 闭包 / chan / future / shared / void）。

**顺带修掉一个静默 bug**：解释档 `parse_int(1)` / `parse_float(1)` 原来**没有类型检查**，静默返回 `0`、退出码 0，
编译档却会报错——三档同输入不同结论。现在三档都报 `parse_int 需要 string，实际 int`。

**留观**（本轮明确没做）：算子/表达式类型错误（条件 bool、算术数值、下标、字段）三档现状部分对齐，本次不扩大改动面；
chan/future/shared 的方法派发路径错误形态本就不同（解释档按接收者派发），同样未动。

**回归网**：`lumen/tests/builtin_type_msg.rs` 9 形状 × 三档 stderr 逐字节比对。`selfhost/rt.c` 经 `sync_rt.py`
重生成（幂等，`git diff` 为空），自举固定点不变。

### 3. LSP 有了大纲与折叠（S38）

`initialize` 的 capabilities 之前只有 completion / definition / hover / references / rename / rangeFormatting。
现在加 `documentSymbolProvider` 与 `foldingRangeProvider`：

- `textDocument/documentSymbol`：函数（kind 12）、结构体（23）、字段作为结构体 `children`（8）、`extern` 归函数；
  `range` 覆盖整符号、`selectionRange` 落在名字上；行列复用既有 `LineMap`（0-based 行、UTF-16 列），没有另造换算。
  **大纲是单文件视图**：不加载 `import` 的文件，被导入文件里的符号不进结果。
- `textDocument/foldingRange`：函数体、`if`/`elseif`/`else` 分支体、`while`/`for`/`for … in`/`parfor` 体、
  多行块注释（kind `comment`）、≥2 行连续 `import` 段（kind `imports`）。

**回归网**：`lumen/tests/lsp_document_symbol.rs`（4 用例）+ `lumen/tests/lsp_folding.rs`（6 用例），走真实
JSON-RPC stdio 会话。

### 4. 格式化闸门补了负向自测（SYS）

`scripts/fmt-check.sh` 的正向判定（62 个手写源、退出码口径）一行未改，后面新增一步：`mktemp -d` 造一个确定
解析失败的 `.lm`，断言 `lumen fmt --check` **必须非零**。自检不过即整体 exit 1，不再只打警告。
两个方向都实测过：只打 SYS 补丁（不含 P1）时自检报红 exit 1，证明"缺陷真实存在"；叠上 P1 后自检转绿、
62 个文件仍全绿。

### 5. 设计文档（S9 泛型 / S3c2 闭包封送）

- `docs/design/generics.md`：第一版选**单态化**（后端 `K::I/F/B/Box` 与紧凑数组 kinds 编译期固化，擦除要运行期类型
  字典，现有运行时没有）；最小子集 `function map<T>(…): T[]` 与 `type Box<T> = struct …`；
  G1 骨架 → G2 函数单态化 → G3 泛型结构体 → G4 自举前端同步，每步挂可判定验收。
- `docs/design/closure-marshalling.md`：核清两侧表示并实测 10 个跨边界形状，其中**结构体字段持有闭包、经字段调用
  走不通**（`checker.rs` 先入方法分派报 E3014、`codegen.rs` 的 `gen_call` 把 `Exp::Field` 排除在兜底外，
  运行时静默不调用）——登记为 S39，是下一轮的真缺陷候选。

### 6. 验收

`cargo test` **243 passed / 0 failed**（含 GUI 套件）；`bootstrap.sh` 固定点 **C1 == C2**（195,190 字节 C）；
`verify.sh` 双档 **21/21**；`fastcmp.sh` 一致 55 / 跳过 7 / **问题无**；`verify-framework.sh` **34 项**；
`fmt-check.sh` **0/62**（负向自测通过）；`guard.sh` 九内核全绿；`dev/verify-all.sh` 全绿，总耗时 **386.904 s**
（`dev/artifacts/2026-12-26/timings.json`）。

**护栏又换宿主**：基线录在 `Xeon Platinum 8457C`（steal 412），本次机器 `Xeon 6986P-C`（steal 6011），
`float +53.0%` / `matmul +32.3%` 报红且脚本自报"机器状态不可比"。按纪律先同机 A/B（`v0.16.0` vs `v0.17.0`
各编九内核、交替 5 轮取中位数）：九内核 **−10.6%~+2.7%**，`arr` 反而快 10.6%、`fib` 快 1.9%、`matmul` 持平，
**零回归**；空载 `guard.sh --update` 重录后九内核全绿。证据 `dev/artifacts/2026-12-26/ab-v0160-vs-v0170.sh`
+ `ab-raw.txt`。

### 7. 遗留

- **S39**：结构体字段里的闭包调用走不通（三档行为还各不一样：解释档报 E3014、native 静默不调用）。
- **S40**：LSP 大纲里结构体字段的 `range` 会扫到下一个兄弟字段行（`selectionRange` 正确），待收窄。
- **S41**：native 侧没有独立闭包 tag（`T_FN` 报「函数」，解释档报「闭包」）；checker 静态层文案（如 `push` 的 `E3003`）
  空格口径未与运行时对齐。
- JIT `__oob` / `oom` 出口仍只对齐文案、端到端不可达（Wave-11 遗留）；M6b 尾巴（后备字体家族吃 `LUMEN_GUI_FONT`、
  `.notdef` 断言）仍排队。
- **S4 关账**：BACKLOG 里「`lmtypes.h` 跨模块共享 `lm_stdesc`」的前提经复核不成立（语言没有 `extern` 结构体声明、
  结构体重复声明在 `Program::merge` 就被响亮拒绝、字段顺序改一只需重编不需改两处），证据见
  `dev/waves/2026-12-26.md` 文末。

## 实施记录（v0.18.0）：同一份程序，四条路给出同一个结果

上一轮修的是"坏文件被当成好文件"，这一轮修的是"同一份好文件被四条路当成四件事"。

### 1. 结构体字段里的闭包调用不通（S39）

**现象**（总管当场复现）：`type Box = struct f: fn(int) -> int end`，`main` 里 `b.f(41)`

- `lumen run` → `42`，rc=0；
- `lumen build` → `7:3: error[E3014]: 函数 main: Box 没有方法 f`，rc=1（类型检查直接挡死）；
- `LUMEN_NO_CHECK=1 lumen build` → 编得过，跑起来**什么都不打印**，rc=0。

**根因两处**：`checker.rs` 的 `Exp::Call` 只要 callee 是 `Exp::Field` 就无条件走 `check_method`（只认 chan/future/shared），
字段类型是 `fn(..)` 也照走，于是报"没有方法"；`codegen.rs` 的 `gen_call` 把 `Exp::Field` 排除在闭包兜底之外，
方法名匹配不上就 `return "Vvoid()"`——**静默吞掉调用**，比报错更危险。

**修法**：`checker.rs` 在方法派发前先查字段类型（`field_type_of`），字段是 `fn(..) -> ..` 时用 `check_fn_sig`
（与 `Exp::Call` 里既有 `Type::Fn` 分支同一套参数个数/类型/返回值检查，抽出来避免两套）；`codegen.rs` 对闭包字段
取字段值后统一走 `lm_call_fn`，fast 与 `--legacy` 共用同一段；**认不出的成员调用不再返回 `Vvoid()`，改成
`lm_fatal` 明确运行期报错**。`interp.rs` 实测本来就通，一行未改。

**回归网**：`lumen/tests/struct_field_closure.rs` 8 形状（零捕获 / 标量捕获 / 双参与返回 / `--legacy` /
别名 `local f = b.f; f(1)` / 同名方法字段 / 嵌套内层闭包 / string 返回），四档逐字节对拍；
负向路径不变（非闭包字段仍 `E3014`、参数个数不符仍 `E3005`，fast 与 legacy 两档都验过）。

**遗留**：JIT 侧闭包句柄分派目前只认 `Exp::Name` 局部变量闭包，结构体字段闭包由解释器兜底执行
（输出正确、未崩，但没有直接代码生成）；闭包字段再作参数/返回值传递未补测试。

### 2. LSP 大纲里字段 `range` 越界一行（S40）

**现象**：`textDocument/documentSymbol` 的结构体字段 `range` 会扫到下一个兄弟字段行（`selectionRange` 正确）。

**修法**：`lsp_index.rs` 的字段扫描改为**括号深度感知**——深度 0 处的 `,`、`end`、EOF、下一个兄弟字段（名字紧跟 `:`）、
语句开头关键字才收边界，`map[K, V]` 与 `fn(a, b) -> T` 里的逗号不再误截断；多行字段 `range` 停在字段声明末行，
`end.line` 严格小于下一字段 `start.line`；末字段不越界到父节点末行或 EOF。

**回归网**：`lumen/tests/lsp_document_symbol.rs` 新增 4 用例（单行紧邻 / 多行字段 / 字段后紧跟函数 / 单字段末字段），
断言写死期望行号；既有 4 用例原样保留。

### 3. 标准库补上命令行解析（`std/cli`）

`module cli` + `type Cli = struct positionals: string[], flags: map[string, string] end`，导出
`parse(args: string[]): Cli`、`has_flag`、`flag_value`（无此旗走错误槽返回空串，不崩）、`positionals`。
入参是 `string[]`（典型来源 `get_args()`），模块自己不读 argv——这样示例可以自构造入参、测试可以纯函数对拍。

边界口径（写进模块头注释、`docs/std.md` §2.11、测试三处锁死）：`--key=value` 按首个 `=` 拆分；`--key=` 算"有此旗、值为空串"；
`--key value` 的下一个以 `-` 开头时不吞它（视为空值）；`-abc` 拆三个布尔短旗（值 `"1"`）；裸 `-` 与 `-o=x` 归位置参数；
`--` 之后全部位置参数；重复旗后者覆盖；未知旗不报错只保留。

**回归网**：`std/examples/cli_demo.lm` + 黄金输出（三方对拍），`lumen/tests/stdlib_cli.rs` 12 形状（解释档 == 编译档逐字节）。

### 4. 闸门自测再补两条（SYS）

`scripts/fmt-check.sh` 原有「语法坏文件必须判红」一条自测；本轮再加两条：**语法合法但格式不规范必须判红**
（证明闸门真的在比格式，而不只是能解析）、**0 字节空文件必须判绿**（空文件不是坏文件）。自检失败整体非零退出。
正向作用域（`std/*.lm`、`examples/*.lm`、`apps/**/*.lm`）与既有判定/退出码一字未改，文件数 62 → 64（新增两个 `.lm`）。

### 5. 验收

`cargo test` **249 passed / 0 failed / 3 ignored**（基线 243；增量 +6：S39 新测试 1、`stdlib_cli` 1、LSP 4）；
`bootstrap.sh` 固定点 **C1 == C2**（195,190 字节 C）；`verify.sh` 双档 **21/21**；`fastcmp.sh` 一致 55 / 跳过 7 / **问题无**；
`verify-framework.sh` **34 项**；`fmt-check.sh` **64 个文件全绿 + 3 条负向自测通过**；`guard.sh` 九内核全绿
（单跑最大 `arr +12.5%`；`verify-all.sh` 里最大 `struct +22.5%`，两次都在 25% 容差内，CV 均记在 `dev/artifacts/2026-12-27/`）；
`dev/verify-all.sh` 全绿，总耗时 **427.759 s**（`dev/artifacts/2026-12-27/timings.json`）。

**护栏与耗时的口径**：SYS 在并发负载档先跑过一次，读数不可比，**如实标注"本轮测量不可用"、未 `--update` 基线**；
总管在空载窗口复跑取得上面的数字，`bench/baseline.json` 与 `build_baseline.json` 本轮零改动。

**复核更正项**：独立复核判 UI「有条件通过」——页面缺 `std/cli` 真实签名。合并时总管已把四个签名
（`parse` / `has_flag` / `flag_value` / `positionals`）与四档真实输出补进 `index.html` 与 `README.md`，
并对 `lumen build` 两档输出做了本机复验（四档均为 `42`）。

### 6. 遗留

- **S41**：native 侧没有独立闭包 tag（`T_FN` 报「函数」，解释档报「闭包」）；checker 静态文案（如 `push` 的 `E3003`）
  空格口径未与运行时对齐。
- **M6b 尾巴**：后备字体家族固定 `sans-serif:lang=zh-cn`，不吃 `LUMEN_GUI_FONT`；后备也缺时 `.notdef` 形态未断言。
- **S42**：`lumen/tests/gui_xft_size.rs` 的截图竞态——被测程序 3 秒后 `gclose`，`import -window` 抢不到窗口会挂死；
  本轮验收时并发跑真挂了 12 分钟，`kill` 掉 `import` 后单跑 6/6 通过。属既有环境竞态，不是本轮引入。
- **S9 G1 / S3c2**：设计文档已在 `docs/design/`，等排期；G1 只落骨架、不产生代码。

## 实施记录（v0.19.0）：报错说人话，字体别画豆腐块，泛型先立骨架

这一轮不加语法糖，只清三笔债：口径债（同一个错误在原生档和解释档不是一个说法）、配置债（缺字回退的字体家族写死）、地基债（泛型连声明都解析不了）。**排期原则**：先做"改了立刻能在报错里看见"的，再做"看不见但会咬人"的。

### 1. 原生档把闭包报成「函数」（S41）

**现象**：`function take(f: fn(int) -> int): int return ord(f) end`，传闭包进去：
`lumen run` 报 `ord 需要 string，实际 闭包`，`LUMEN_NO_CHECK=1 lumen build` 出来的二进制报 `…实际 函数`。

**根因**：`rt.rs` 的 `lm_typename()` 把 `T_FN` 一律报「函数」，注释还写着「T_FN 同时在原生侧承载普通函数指针与闭包环境句柄」。这个前提是错的——本语言**没有函数值**（`local g = inc` 报 `E3005`），`T_FN` 只由 `lm_mkfn()` 产生、调用点只有闭包字面量（`codegen.rs` 两处）。所以每个 `T_FN` 都是闭包。解释档 `val_kind()` 早就报「闭包」。

**修法**：`T_FN` 改报「闭包」，注释按事实重写。顺带统一内建参数文案的间距口径：`<内建名> 需要<期望类型>，实际 <实际类型>`，期望类型以 ASCII 开头空一格（`ord 需要 string`）、以中文开头不空格（`push 需要数组`）；`lm_fatal_builtin_type()` 按 `want` 首字节判断，不为 `push` 硬编码。四档 stderr 逐字节一致，静态 `E3003` 与运行时同一句。

**回归网**：`lumen/tests/closure_typename.rs`（3 个用例：四档对拍、`push` 三档对拍、静态与运行时同句）。

### 2. 后备字体家族从写死变可配（M6b 尾巴）

**现象/根因**：`lm_xf_get()` 的主字体读 `LUMEN_GUI_FONT`，缺字回退却写死 `sans-serif:lang=zh-cn`，配置管不到回退；`fc-list :charset=10FFFD` 为空，说明没有任何字体覆盖私用区末端，`.notdef` 形态此前从未断言。

**第一个实现被总管当场否决**：把后备家族绑到 `LUMEN_GUI_FONT`。理由不是风格问题，是实测代价——主字体常是不含 CJK 的拉丁字体，一绑中文整片变 `.notdef` 豆腐块（同一探针 19px：基线真字包围盒宽 205px，绑定后 125px、8 个方框）。**用"配置统一"换掉"中文能看"是本末倒置。**

**最终修法**：后备单独一个变量 `LUMEN_GUI_FALLBACK`（剔除 `: , =` 防注入），不设即保持原 CJK 匹配链。`gui_xft_fallback.rs` 两侧都钉住：主字体换 DejaVu、后备不设 → 中文必须出真字（宽 ≥180px，实测 206）；显式设 `LUMEN_GUI_FALLBACK=DejaVu Sans` → 退化成豆腐块（宽 ≤160px，实测 126），证明变量真的接管了回退链；`.notdef`（U+10FFFD）按实测形态断言（fg=229，bbox=[22,37,43,62]）。

### 3. 泛型 G1 骨架（S9 第一步）

**做了什么**：`FuncDef`/`StructDef` 末尾追加 `typarams`；`function id<T>(x: T): T`、`type Pair<T> = struct …` 可解析；类型参数名登记进检查器；调用泛型函数、把泛型结构体当类型或当字面量用，一律报新码 `E3022`；空 `<>`、未闭合 `<T(` 报 `E2001`。

**两处总管裁定**：
1. **不给 `Type` 加 `Var` 变体**（与设计文档原案不同）。加变体要同步改 `codegen`/`interp`/`lsp_index`/`fmt` 里所有对 `Type` 的穷尽匹配，风险远大于 G1 收益；G1 改用「类型参数名集合 + 既有 `Type::Named` 占位」，实例化留 G2/G3。理由已写进 `docs/design/generics.md`。
2. **结构体字面量必须一起拦**（复核抓到的旁路）：`Box { value = 1 }` 不走类型标注那条守卫，会掉进「字段 value 类型 T，实际 int」的错文案；在泛型函数体内（实参也是 `T`）更会静默放行，`LUMEN_NO_CHECK=1` 下编出字段类型未定的描述符。已补 `Exp::StructLit` 守卫 + 2 个回归用例（含泛型函数体内构造）。

**回归网**：`lumen/tests/generics_skeleton.rs`（8 形状）；`grammar-tests/valid/v33_generic_skeleton.lm` + 两个 `E2001` invalid 夹具。

### 4. GUI 截图竞态（S42，系统优化）

Wave-15 验收时 `gui_xft_size` 挂死 12 分钟。三重脆弱点：固定 `sleep 1.2s`、显示号固定 `:250+序号`（两路并行必撞）、窗口销毁后 `import -window` 无限阻塞。现在：显示号按进程分配 + 碰到占用/残留 `lock` 就换号重试（最多 40 个候选）；Xvfb 等 socket 真出现（起不来直接报错，**不再"跳过当通过"**）；截图轮询找窗口 + 8s 硬超时后 kill；被测程序存活 3s→12s。

**一个自己踩的坑**：改完先只做了单跑验证（6/6），跑全量 `cargo test` 才发现 6 个 GUI 用例并发抢 CPU 时窗口 3s 内可能还没出来——按全量口径把预算放宽后复跑才稳。**纪律：测试健壮性必须在"全量并发"口径下验收，单跑绿不算。**

### 验收（2026-12-28 合并后实跑）

| 项目 | 结果 |
|---|---|
| `cd lumen && cargo test --offline` | 264 passed / 0 failed / 3 ignored（基线 249 + 本轮 15） |
| `./selfhost/bootstrap.sh` | C1 == C2（C 产物 195190 字节），20 示例 OK，框架冒烟 OK |
| `FAST=1 ./verify.sh` | 21/21（解释档）/ 21/21（编译档） |
| `./bench/fastcmp.sh` | 一致 56 / 跳过 7 / 问题 0 |
| `./scripts/fmt-check.sh` | 64 文件全绿，三条负向自测通过 |
| `./bench/guard.sh`（25% 容差） | 九内核全过，最大 `arr +10.8%`、`struct +7.5%` |
| 生成物同源 | `sync_rt.py` 后 `rt.c` 零 diff；`mk.py` 后 `compiler.lm` 零 diff |

### 遗留（下一轮入口）

- **G2 入口**：检查器已能区分泛型原型与普通函数；G2 从收集调用点实参类型集合入手，`codegen.rs` 按实参类型克隆并 mangle，`interp.rs` 同步；`Type::Named("T")` 占位届时必须换成真类型变量。
- **`.notdef` 断言的区间脆弱**：bbox ±2–3px，换机器/字体版本可能漂移；下一轮可改成"tofu 方框长宽比 + 与真字宽度的相对关系"。
- **S41 遗留三处未动**（只记录）：`rt.rs` 被调闭包仍说「不是函数的值」；`fetch_add` 原生/解释两侧文案形状不一致；解释档 `Value::Func` 词表仍留「函数」。

## 实施记录（v0.20.0）：泛型函数第一次能跑，工具不再改坏源码

上一轮把泛型"认得出、拒绝得干净"的骨架立起来（G1），这一轮把它接通（G2），并把 G1 上线第二天暴露的
`fmt` 缺陷一起补掉。排期原则没变：先做"改了立刻能用"的，再做"看不见但会咬人"的。

### 1. 泛型函数单态化（G2，S9 第二步）

**做了什么**：新增单态化 pass `lumen/src/mono.rs`，管线变成「解析 → 原型层检查 → 单态化 → 实例层补查 → 后端」。
在调用点按实参类型推断类型实参（`infer_exp` 静态类型近似 + `match_typarams` 结构对齐填 σ），按 σ 逐叶子替换
类型、克隆函数体，实例名 `{proto}__{类型签名}`，同签名去重，深度与个数上限 64。两个后端消费同一份
单态化后的 `Program`，因此三档不可能出现"各有各的答案"。

**错误码分配**：`E3023` 推断失败 / 实参冲突 / 实例化超限；`E3024` 显式类型实参 `f<int>(x)` 暂不支持
（`parser.rs` 在 `postfix` 里识别 `Name < 类型列 > (` 这个形状，识别不到就还原词法位置交回比较表达式——
不允许 `id<int>(7)` 静默变成 `id < int > (7)`）。泛型**结构体**仍是 `E3022`（G3）。

**实测**：`id(7)` / `id("hello")` / `pick(2.5, "ignored")` / `head([10,20,30])` / `head(["a","b"])`
在 `run` / `build` / `build --legacy` 三档输出逐字节一致；实例内类型错误（`add1("s")` 的 `x + 1`）在编译期
按具体类型报 `E3003`，错误信息带实例名 `add1__string`。

**已知边界（写清楚，不粉饰）**：泛型结构体实例化（G3）、`spawn` 泛型、同名普通函数与泛型函数共存
（直接判重复定义，不静默误绑）、深层嵌套容器类型实参未覆盖；JIT 实例名播种路径本轮无头环境未验证。

### 2. `lumen fmt` 打碎泛型声明（新缺陷，G1 上线第二天发现）

**现象**：`function id<T>(x: T): T` 被 `fmt` 改写成 `function id < T > (x: T): T`。`fmt` 是
`dev/verify-all.sh` 的硬闸门——**闸门把合法源码改坏**，比"少一个功能"严重。

**根因**：`fmt.rs` 的 `is_binop()` 把 `<` / `>` 一律当比较运算符，`gap_between()` 的二元运算符分支无条件
给两侧插空格，没区分"声明/类型位置的泛型尖括号"与"表达式位置的小于号"。

**修法**：加泛型上下文认定与行内配对规则，规范化形式固定为 `function id<T, U>(x: T): T`——
`<` 紧贴名字、`<>` 内侧不留空格、逗号后一个空格；`Box<int>`、`T[]`、`fn(T) -> T` 同样不动；
比较运算符仍两侧各一空格。`scripts/fmt-check.sh` 加第 4 条负向自测：**泛型样本格式化后必须仍能
`lumen build` 通过**（闸门要能证明自己没把语义改坏）。

### 3. `std/date`：epoch 毫秒 ↔ 日历

**做了什么**：`std/time` 只有 CPU 时钟与墙钟毫秒，"日期/星期/格式化"一直是文档里明写的空白。新增 16 个导出：
`dt_is_leap` / `dt_days_in_month` / `dt_days_from_civil` / 七个取值函数 / `dt_weekday`（0=周日）/
中英星期名 / `dt_format_iso` / `dt_format`（`YYYY MM DD hh mm ss SSS`）/ `dt_parse_iso`（失败返回 -1 并写错误槽）。

**实现要点**：Howard Hinnant 民用日历整数算法；语言内建的 `/` `%` 向零截断，负数不等价 floor，
因此自写 `floor_div`（余数符号回退一格）——这是负毫秒最容易错的地方，`-1` 必须落在
`1969-12-31 23:59:59`；纯整数、不用浮点。双档（`run` / `build`）与黄金输出逐字节一致。

### 4. 工程

- `.notdef` 形态断言抗漂移（S43）：`gui_xft_fallback.rs` 不再钉死绝对像素区间，改为「方框宽高比 +
  填充率 + 高度与字号同量级 + 宽度与同轮真字宽度同量级」，绝对像素只打印作诊断。
- 护栏基线按纪律重录：本轮宿主机从 Intel 6986P-C 换成 AMD EPYC 9Y24，`guard.sh` 报
  `arr +73.6%` / `struct +48.6%` 并自己告警"不可比"。先做同机交替 A/B（v0.19.0 vs v0.20.0 各 5 次中位数），
  九内核全部落在 ±3% 内（`arr −1.0%`、`struct −0.7%`），证明零回归后空载重录，复跑全绿。
  证据：`dev/artifacts/2026-12-29/ab-v0190-vs-v0200.md`。

### 验收（2026-12-29 合并后实跑）

| 项目 | 结果 |
|---|---|
| `cd lumen && cargo test --offline` | **287 passed / 0 failed / 3 ignored**（基线 264 + 本轮 23：mono 13 + fmt 9 + date 1 文件多断言） |
| `./selfhost/bootstrap.sh` | 固定点 **C1 == C2**（C 产物 195190 字节），20 示例 OK，框架内建冒烟 OK |
| `FAST=1 ./verify.sh` | **21/21**（解释档）/ **21/21**（编译档） |
| `./bench/fastcmp.sh` | **一致 56 / 跳过 7 / 问题 0** |
| `./scripts/fmt-check.sh` | 66 文件全绿 + 4 条负向自测 |
| `./bench/guard.sh`（25% 容差） | 九内核全过：`map +3.1%`、`struct +3.0%`，其余 ≤1%（重录后） |

### 遗留（下一轮入口）

- **G3 泛型结构体**：`Type::Named("T")` 占位 + σ 叶子替换这套机制已在 `mono.rs` 里跑通，泛型结构体
  还差"描述符按实例生成 + `owned_structs` 登记"；`docs/design/generics.md` 的 G3 段有入口。
- **实例名泄漏到用户可见报错**：`add1__string` 出现在错误信息里（`函数 add1__string: …`），
  应回显用户写的 `add1<T>` 或 `add1<string>`。小口径、体验相关。
- **S41 遗留三处**：`rt.rs` 被调闭包仍说「不是函数的值」；`fetch_add` 原生/解释两侧文案形状不一致；
  解释档 `Value::Func` 词表仍留「函数」。
- **S3c2 闭包跨边界封送**：`docs/design/closure-marshalling.md` 的剩余形状清单还没切。

## 实施记录（v0.21.0）：泛型能装东西了，报错不再吐内部名

上一轮把泛型"函数"接通（G2），这一轮做三件事：把泛型装进**结构体**（G3），把内部实例名从用户
报错里清出去，再把泛型的实际价值第一次落到标准库（`std/seq`）。另有一个"不动代码"的包：把闭包
跨边界封送的剩余形状切成可派活的矩阵。

### 1. 泛型结构体实例化（G3，S9 第三步）

**做了什么**：`Type` 加 `Inst(原型, 实参列)` 变体，`Exp::StructLit` 从二元组变三元组（多一列显式
类型实参）。`parser.rs` 的 `base_type` 认 `Name<…>`，`primary` 里加 token 级平衡配对探测认
`Name<…>{` 字面量（配不到就交回比较表达式，`a < b > c` 不受影响）。`mono.rs` 新增
`instantiate_struct`（克隆原型描述符、按 σ 替换字段类型、实例名 `{proto}__{类型签名}`、去重键
`proto|签名`、登记进 `struct_instances` 即后端 `owned_structs` 口径）与 `rewrite_inst`（递归嵌套实例，
把 `Inst` 改写成普通 `Named(mangle)`）。后端只做解构适配，没有为泛型新开代码路径。

**错误码**：`E3025`（实参个数不符 / 普通结构体带实参 / 未知泛型结构体 / 实例名冲突 / 深度与个数
超限 64）；裸用泛型结构体仍 `E3022`；未知实参类型 `E3008`、未知字段 `E3006`、字段类型不符 `E3003`
（既有码文案未改）。

**实测**：`Box<int>` / `Box<string>` 同程序共存，`Box<Box<int>>`、`Bag<T>{items: T[]}` 的 push / `#len` /
下标读写、`Box<int>[]` 实例数组、泛型函数穿过泛型结构体（`get<T>(b: Box<T>): T`）三档逐字节一致。

### 2. 内部 mangle 名不进用户报错

`mono.rs` 新增友好名表（实例名 → 用户写法），`main.rs` 的 `friendly_errs()` 按长度降序把报错文本里
的实例名替换回去：`add1__string` → `add1<string>`、`Box__int` → `Box<int>`。只动文案来源，判定逻辑
一行未改；反查不到的名字原样保留（宁可露内部名，也不猜错名字）。

### 3. `std/seq`：泛型第一次进标准库

8 个导出：`sq_sum` / `sq_contains` / `sq_index_of` / `sq_reverse` / `sq_take` / `sq_skip` /
`sq_min` / `sq_max`，一份代码对 `int[]` / `string[]` 成立（`sq_sum` 另支持 `float[]`）。
`docs/std.md` 里"无泛型，数组工具只能按类型分函数"那句改成事实：函数级泛型已可用，容器**类型级**
泛型仍待 G4 之后；旧 API 原样保留。

**顺带发现（记入积压）**：负字面量直传泛型函数（`sq_take(xs, -2)`）报 `E3023`——`infer_exp` 对
`Neg(Int)` 没给 `int` 推断，导致实例名去重键失配。标准库用带标注的局部变量规避，根因留给 G2 收口。

### 4. 闭包跨边界封送形状矩阵（S3c2，只读探测）

14 个新形状四档实跑：9 条全档一致（固化为回归用例），4 条档间不一致（闭包经返回的结构体传到调用方
后类型未推断；env 槽名与 helper 形参 C 标识符冲突），1 条 `spawn` 不接受闭包且两档报错口径不同。
0 条静默错误。矩阵与"下一轮 3 条最小修复切法"写在 `docs/design/closure-marshalling.md` §9。

### 验收（2026-12-30 合并后实跑）

| 项目 | 结果 |
|---|---|
| `cd lumen && cargo test --offline` | **303 passed / 0 failed / 8 ignored**（基线 287 + P1 14 + P2 1 + P3 1；ignored 3 既有 + P2 5 缺陷形状） |
| `./selfhost/bootstrap.sh` | 固定点 **C1 == C2**（C 产物 195190 字节），示例与框架冒烟 OK |
| `FAST=1 ./verify.sh` | **21/21**（解释档）/ **21/21**（编译档） |
| `./bench/fastcmp.sh` | **一致 56 / 跳过 7 / 问题 0** |
| `./scripts/fmt-check.sh` | **68 文件**全绿 + 4 条负向自测 |
| `./bench/guard.sh`（25% 容差） | 九内核全过（宿主机换型后先 A/B 再重录，见 `dev/artifacts/2026-12-30/ab-v0200-vs-v0210.md`） |

### 遗留（下一轮入口）

- **G4**：泛型结构体的类型擦除 / 共享实体、`spawn` 泛型原型、同名普通/泛型函数共存、嵌套实参深层形状。
- **P1-D1/D2/D3**（复核观察）：调试打印仍出实例名、`run` 兜底路径的"不是泛型结构体"文案精度、
  泛型函数返回嵌套泛型结构体后对局部再取字段被拒（E3006，无静默错）。
- **S3c2 修复**：按矩阵 §9 的三条切法派活（先修 env 槽名冲突，改动面最小、命中 2 条形状）。
- **G2 负字面量推断**：`infer_exp` 为 `Neg(Int)` 补 `int`，消掉 `sq_take(xs, -2)` 的 E3023。

## 实施记录（v0.22.0）：推断收口，标准库有了第一个泛型容器

Wave-18 收盘时把「次日首选」切成三处不同文件域，Wave-19 按这三处派活，另加一个只动新增 `.lm` 的包。
这一轮没有引入新的执行路径，改的全是**推断与代码生成的既有口径**——所以验收的重点不是"新功能能跑"，
而是"同一份程序四条路给出同一个结果"。

### 1. G2 推断缺口收口（`mono.rs` + `checker.rs`）

**做了什么**：三处。

- `infer_exp` 的 `Exp::Unary` 原本只处理 `Len`，`Neg` 落到 `unknown()`。后果比"推不出"严重：
  同一泛型函数先传 `3`、再传 `-2`，两次推出的实例键不同、mangle 出的名字却相同，单态化报
  `E3023 实例化名 take__int 与既有函数冲突`。现在 `Unary(Neg, e)` 按 `e` 的数值类型推断。
- `process_exp` 会把 `StructLit("Box", [Int])` 改写成 `StructLit("Box__int", [])`，而 `infer_exp` 无条件回
  `Type::Inst(n, args)`，空实参时得到 `Inst("Box__int", [])`，`rewrite_inst` 当泛型原型查表，报
  `E3025 未知泛型结构体 Box__int`。现在空类型实参的 `Inst` 一律视为 `Named`。
- **第三处是这一轮自己补的**：修完前两处后 `get(Box<int>{…})` 在 `run` 能跑、在 `check` / `build` 仍报
  `E3006 函数 main: T 没有字段 value`——检查器对泛型调用只回 `sig.return_type`，`T` 原样漏到下游。
  `check_call` 的泛型分支新增 `unify_typaram_best_effort`，按实参静态类型做尽力而为的 σ 推断回填返回类型
  （冲突 / 未知一律跳过、不报错），真正的推断失败仍由 mono 报 `E3023`。副作用：`local si: Stack<int> = st_new(0)`
  这类"注解 = 泛型函数返回值"的写法也不再误报 `E3003`。

**自证**：两条主修复都做过"拿掉守卫必挂"的突变——回退 Neg 推断复现 `E3023`、回退空实参 `Inst` 复现 `E3025`。
记录在 `docs/design/generics.md` §9，用例 `lumen/tests/generics_infer.rs`（9 例：6 正向四档对拍 + 3 负向）。

### 2. 闭包跨边界两刀（`codegen.rs`，矩阵 S3/S5/S7/S9）

- **env 槽名隔离**：`gen_closure` 的 env 字段 / helper 局部 / env 填值三处统一 `cap_<原名>` 前缀，
  与 helper 固定形参 `ep / argc / a` 和闭包形参局部 `a0 / a1 / …` 隔离。原先捕获 `a` 会生成
  `lm_val a = …` 与 `static lm_val lm_cl_1(void* ep, i64 argc, lm_val* a)` 的形参重名，C 编译直接失败。
- **返回结构体局部类型**：新增 `fn_ret` 表（Func / Extern 声明的返回类型），`Local` 初值为具名函数调用时
  把返回类型登记进 `vtypes`。原先 `local w = store(f)` 之后 `w.f(21)` 落 `lm_fatal("codegen: 无法识别的成员调用 f")`。
  未改检查器，认不出的成员调用仍运行期明确报错（没有回退成静默 `Vvoid()`）。

矩阵 14 形状至此**全部四档一致**：13 条全档一致通过、1 条全档一致编译期拒绝。

### 3. `spawn` 拒绝口径四档统一（`checker.rs` + `main.rs`）

`spawn` 目标是局部闭包而不是顶层函数时，原先 `run` / `jit` 走到运行时才报 `spawn 的目标函数 f 不存在`，
`build` 却在编译期报 `E3013`。改法：从检查器抽出窄检查 `check_spawn_targets`，`run` 兜底分支在执行前
**只调它**；`check` / `build` 路径一字未动。理由是 `main.rs` 那条既有注释——原型层检查不在解释前强制中止，
`builtin_type_msg.rs` 等回归网依赖解释档走到运行时才报错，把整条检查器塞进 `run` 会把这些口径一起改掉。

### 4. `std/stack`：标准库第一个泛型容器

`type Stack<T> = struct items: T[], top: int end`，导出 `st_new` / `st_push` / `st_pop` / `st_peek` /
`st_len` / `st_empty`。值语义照 `std/map` 的老口径：结构体按值拷贝、数组字段共享缓冲、标量 `top` 不回写，
所以写操作都返回新栈。空栈 `st_pop` / `st_peek` 写全局错误槽。`Stack<int>` 与 `Stack<string>` 同程序共存，
三档输出与 `std/examples/expected/stack_demo.out` 逐字节一致。

**一条语言限制被暴露出来**：零参泛型构造器 `st_new<T>(): Stack<T>` 的 `T` 只出现在返回位置，实参侧无从推断，
仍报 `E3023`，所以 `st_new` 保留一个仅承载类型推断、函数体不读取的 `sample: T` 形参。这是语言限制，
不是 API 偏好，已进积压（G2-infer-2：预期类型驱动）。

### 验收（2026-12-31 合并后实跑）

| 项目 | 结果 |
|---|---|
| `cd lumen && cargo test --offline` | **316 passed / 0 failed / 4 ignored**（基线 303/0/8；+9 `generics_infer`、+3 `spawn_reject`、+1 `stdlib_stack`；ignored 从 8 降到 4——矩阵 S3/S5/S7/S9 挪进 AGREED） |
| `./selfhost/bootstrap.sh` | 固定点 **C1 == C2**（C 产物 **195190 字节**，lumenc1 174920 / lumenc2 177392），21 示例黄金输出 + 框架冒烟 OK |
| `FAST=1 ./verify.sh` | **21/21**（解释档）/ **21/21**（编译档） |
| `./bench/fastcmp.sh` | **一致 56 / 跳过 7 / 问题 0** |
| `./scripts/fmt-check.sh` | **70 文件**全绿 + 4 条负向自测（新增 `std/stack.lm`、`std/examples/stack_demo.lm`） |
| `./bench/guard.sh`（25% 容差） | 九内核全绿。**宿主机再次换型**（6986P-C → Platinum 8457C），`guard.sh` 自己报「机器状态与基线不可比」；按纪律先同机 A/B：干净基线树（`87ce3e8`）与合并树在同一台机上 fib `4.575` vs `4.575`、loop `65.990` vs `65.962`、sieve `6.250` vs `6.206`、sort `8.524` vs `8.492`——零回归，再 `--update` 重录基线，复跑全绿（最大偏差 `arr -9.2%`） |
| 四档探针（README 示例 + 复核 7 条对抗探针） | 解释 / JIT / fast / legacy stdout+stderr+rc 逐字节一致 |


### 遗留（下一轮入口）

- **G2-infer-2**：泛型实参推断扩到字段 / 下标表达式（`get(b.value)` 今日实测仍 `E3023`）；零参构造器改
  预期类型驱动。两条今天新量出来的用户可见缺口，明日首选。
- **std/queue**：把 `std/stack` 的口径照抄一遍就是第二个泛型容器；顺手把 `Stack<Stack<int>>` 的三档实测
  固化成回归（今天实测可用，但没进用例）。
- **G4 第一步**：同名普通/泛型函数共存、类型擦除——先交设计增量，不直接写码。
- **P1-D1**：调试打印仍出实例名（`Box__int {value = 5}`）；`run` 兜底文案精度不如 check / build。
- **S41 遗留三处**：`rt.rs` 被调闭包文案、`fetch_add` 两档形状、解释档 `Value::Func` 词表。

## 实施记录（v0.23.0）：推断二期，check 不再和 build 打架

Wave-19 收盘把「次日首选」切成三处不同文件域（`mono.rs`+`checker.rs` / 新增 `.lm` / 设计文档），
Wave-20 就按这三处派活；S41 遗留三处（`rt.rs`+`interp.rs`+`selfhost/rt.c`）与那三处零交集，是数得出来的第 4 个包。
这一轮的主题不是新能力，而是**把「同一个程序，四条路给出同一个答案」从字面变成口径**——四档 + `lumen check` 五路对拍。

### 1. G2-infer-2：字段 / 下标当实参 + 期望类型通道（`mono.rs` + `checker.rs`）

- **字段访问的静态类型**：`infer_exp` 原先对 `Field` 只按局部类型猜，`get(b.value)` 推断成 unknown、报
  `E3023 实参类型无法确定`，而 `lumen check` 同时说 ok。现在单态化侧查两张表：泛型实例走 `struct_instances`，
  普通结构体走 `struct_fields`；「字段 → 字段」「字段 → 数组下标」混合形状（`Box<Box<int>>` 内层、`bag.items[1]`）照样填得出。
- **期望类型通道**：新增 `want` 形参贯通 `process_block → process_stat → process_exp → instantiate`，
  `instantiate` 用 `fill_from_expected` 把标注类型对齐原型返回类型、回填 σ。`local s: Stack<int> = st_new()`
  因此能定出 `T = int`；**无期望类型时仍报 `E3023`**，不默认成 `int`。
- **三情形口径（`checker.rs::check_call`）**：死原型（从未被调用）仍由声明层拦 `E3023`；有期望类型放行；
  被调用但无期望类型、实参也推不出 → 与单态化同句 `E3023`。基线那条「`check` 绿 / `build` 红」的裂缝就此关掉。
- **合并态补正（复核提出，总管当场修）**：① `Mono::new` 把 `struct_fields` 局部表填好却给构造器传了空表 →
  普通结构体的字段推断恒 unknown（`type Outer = struct inner: int end` 的 `id(o.inner)` 仍 check 绿 / run 红），
  改为把表移进字段；② `Stat::Return` 分支传 `None` → `function f(): Stack<int> return mk() end` 仍 E3023，
  改为以 `Mono::cur_ret`（本函数返回类型，已按 σ 改写，实例化时保存 / 恢复）当期望类型下传。
  两处都补了四档 + check 级回归（`generics_infer2.rs` ⑦⑧，该文件 11 例）。

### 2. `std/queue`：标准库第二个泛型容器

`type Queue<T> = struct items: T[], head: int, tail: int end`，导出 `qn_new` / `qn_push` / `qn_pop` /
`qn_peek` / `qn_len` / `qn_empty`。口径与 `std/stack` 同构：值语义（写操作返回新队列、必须接回）、
空队列写错误槽后按契约返回。**实现如实登记为非环形**（`head` 只前进、弹出槽位写零值不回收，
缓冲长度 = 生命周期内累计压入数），代价写进模块头注释与 `docs/std.md` §2.15，不硬凑环形。
同轮把 `Stack<Stack<int>>` 从「实测可用、未固化」补进 `stdlib_stack.rs`。

### 3. S41 遗留三处文案统一（`rt.rs` + `interp.rs` + `selfhost/rt.c`）

- `fetch_add 需要 int，实际 <类型名>`：解释档原先打印**值**、原生档报「期望整数」，现在三档同句（新增 `lm_fatal_builtin_type`）。
- `不可调用：<类型名>`：解释档原 `不可调用：<值>`、原生档原「调用了一个不是函数的值」，现在三档同句。
- 解释档 `Value::Func` 词表「函数」→「闭包」，与原生档 `T_FN` 口径一致。
`selfhost/rt.c` 由 `sync_rt.py` 重新生成并一起提交，严格 gcc 口径与自举固定点都复跑过。

### 4. 设计增量（`docs/design/generics.md` §10，纯文档）

四条判定：同名普通函数与泛型原型**禁止共存**（定义层新码 `E3026`，不做调用点消歧）；实例名撞名拆 `E3027`；
类型擦除本轮不做、下一步不排期（会动 ABI 地基）；G4 分步顺序 `E3026 → E3027 → 推断二期 → spawn 泛型原型`。
**只是设计结论，本轮零代码**。

### 验收（2027-01-01 合并后实跑）

| 项目 | 结果 |
|---|---|
| `cd lumen && cargo test --offline` | **330 passed / 0 failed / 4 ignored**（基线 316/0/4；+11 `generics_infer2`、+1 `stdlib_queue`、`stdlib_stack` 追加 1、`msg_parity_s41` 等） |
| `./selfhost/bootstrap.sh` | 固定点 **C1 == C2**（C 产物 **195190 字节**，lumenc1 170784 / lumenc2 177392），21 示例黄金输出 + 框架冒烟 OK |
| `FAST=1 ./verify.sh` | **21/21**（解释档）/ **21/21**（编译档） |
| `./bench/fastcmp.sh` | **一致 56 / 跳过 7 / 问题 0** |
| `./scripts/fmt-check.sh` | **70 文件**全绿 + 4 条负向自测 |
| `./scripts/check-docs-liquid.sh` | 干净 |
| `./bench/guard.sh`（25% 容差） | 九内核全绿（fingerprint 与基线同机：Platinum 8457C / 4 核）：fib +0.9%、loop −0.1%、sieve +1.4%、arr −11.2%、float −40.8%、map −4.0%、sort +0.1%、struct −10.3%、matmul −21.0% |
| 五路对拍（README 示例 + 复核对抗探针） | 解释 / JIT / fast / legacy + `lumen check` 逐字节一致；负向形状断言错误码与文案 |

**环境留档**：本机 `lumen/target` 会出现工件「陈旧 / 复活」（`cargo build` 秒回但二进制仍是旧的，
`rm -rf target` 报 `Device or resource busy`）。本轮验收一律用独立 `CARGO_TARGET_DIR=.work/dbgtgt` 构建，
再把正确工件覆盖回 `lumen/target/debug|lumen`，早先两次「假红」由此而来。规矩已进 `dev/ORG.md` 红线。

### 遗留（下一轮入口）

- **`E3026` 落地**：同名普通函数与泛型原型共存现在是静默现状，§10.2 第一步就把判定写死了，明日首选。
- **期望类型通道二期**：只剩**赋值右侧**（`x = st_new()`）没接上；`return` 位置本轮已通。
- **环形队列 + 跨模块字段表**：`std/queue` 非环形代价已登记；跨模块 / `extern` 结构体的字段表还没进推断查表。
- **P1-D1 级小口径**：调试打印仍出实例名；`checker.rs:1518` 的 `E3005「f 不是函数」` 与本轮 S41 静态口径不统一。

---

## 实施记录（v0.24.0，Wave-21 加开轮）：官网在线跑 Lumen——解释档编成 wasm

**这一轮不走「新语言特性」线，用户提的是发布面需求**：官网（GitHub Pages）要能在浏览器里真跑 Lumen 程序，
先把编译器/解释器编成 WASM，内置几个示例。已确认「路线 A 优先、B 兜底」，A 的定义是把**解释档**（而不是 C 后端 + clang）
编到 `wasm32-unknown-unknown`，裸 C ABI 暴露 `run(source) -> {stdout, stderr, exit}`。

### 路线裁定：走 A，且不引任何 wasm 工具链依赖

剥离可行性在开工前做过 spike（`.work/w21spike`），实测三步：

1. 直接 `cargo build --lib --target wasm32-unknown-unknown` 死在 `cranelift-codegen` 的 build.rs：
   `error when identifying target: "no supported isa found for arch wasm32"`。
2. 把 `cranelift-{jit,module,codegen,frontend,native}` 五项挪进
   `[target.'cfg(not(target_arch = "wasm32"))'.dependencies]` 后，只剩 `jit` / `jit_rt` 的 11 个 `unresolved import cranelift_*`。
3. 用 `#[cfg]` 把 `pub mod jit; pub mod jit_rt;` 在 wasm 下换成 `#[path = "wasm_stub.rs"]` 桩 →
   **lib 干净编过（7.23 s）**；加 `crate-type = ["cdylib","rlib"]` 与 `web.rs` 后，链接期只剩一个未定义符号
   `rust-lld: undefined symbol: clock`（`interp.rs` 的 `extern "C" fn clock()`；`localtime_r` / `strftime` 声明在 `#[cfg(unix)]` 下，wasm 不参与）。

结论：**A 完全可行，剥离面 = 「cranelift 按 target 门控」+「jit/jit_rt 两模块桩」+「clock 桩」，语法/检查/单态化/解释器零改动**；
新增构建依赖 **0**（不引 wasm-bindgen、wasm-pack、wasm-opt、clang）。B 路线（云端 Lumen → C → clang wasm，只能跑预编译示例）
未启用，也不需要 apt 装 clang。

### 三个工作包（文件零交集）+ 一支复核

| 包 | 归属文件 | 要点 |
|---|---|---|
| P1 | `lumen/Cargo.toml`、`src/lib.rs`、新增 `src/wasm_stub.rs`、`src/web.rs`、`scripts/build-wasm.sh`、`assets/wasm/lumen-loader.js` | 构建链 + C ABI + loader；四档文案口径逐条对齐 `main.rs` 的 `run` 分支 |
| P2 | 只改 `index.html` | `#play` 试用块（示例 chip、编辑器、stdout/stderr/退出码、降级横幅、移动端堆叠、搜索收录） |
| P3 | 新增 `web/examples/*.lm`、`web/examples/expected.json`、`assets/wasm/examples.json`、`scripts/wasm-browser-check.sh` | 5 条真实示例（取自 `examples/`）+ 无头浏览器验收脚本 |

总管兼 SYS/UI 的合并态收口（这些是三个包各自看不到的接缝，全部当场修并复验）：

- **P2 猜错的 wasm 产物名**（`assets/wasm/lumen.wasm` vs 实际 `lumen-web.wasm`）→ 改 `PLAY_WASM_URL` 一处，页面才真的 fetch 到产物。
- **P3 的验收契约与 P2 的 DOM 不一致** → 页面侧补 `data-example-id`（chip）、`window.lumenWasmReady`、`window.lumenLastRun`，
  脚本侧把四个选择器对齐真实 id（`playSource` / `playRun` / `playStdout` / `playStderr`）。
- **wasm 预热**：原文只在首次点「运行」时才实例化，验收断言「进页面就绪」因此失败；改为 `initPlayground` 里后台 `playLoadClient()`，
  失败才亮降级横幅——顺带让首次点运行不用等加载。
- **P3 断言 2 的自伤**：原写法把 `print("在线试改")` 追加在 `end` 之后（顶层语句），必然编不过；改成插在最后一个 `return` 之前，才真正验证「改代码再运行」。
- **截图不含试用块**：原 `shot()` 只截当前视口（页面还在 hero），加 `scrollIntoView` 后才拿到「chip + 编辑器 + 输出区」的证据图。
- **`process` 桶（实测补的漏项）**：原实现只桩 `fs`/`net`/`gui`/`time`，实测 `sys_pid`、`sys_setenv`、`exit` 会 panic 成 `unreachable`
  （整次运行无声断开），`env`、`sys_cwd`、`sys_hostname`、`cpu_count` 静默返回空串/1。补第五桶后全部改成明确报错；`exit` 单独给
  「请改用 return 返回退出码」的提示。
- **`scripts/build-wasm.sh`**：`CARGO_TARGET_DIR` 尊重外部值（CI / 验收可指到别处）；新增 `OFFLINE=0` 供 CI 首次联网拉 crates。
- **`extern clock()` 漏桩（复核 P2-1）**：`clock()` 是 time 类原语，但只在 `wasm_stub.rs` 里给了个恒返回 0 的桩、
  未进 time 桶——`extern fn clock(): int` 的程序在浏览器里会拿到 0 而宿主是毫秒级 tick，差值计时永远为 0。
  已在 `call_extern` 入口补同一道能力桶拦截，并把 `clock` 加进 `time` 桶；`wasm-smoke.mjs` 固化这条断言。
- **`scripts/wasm-smoke.mjs`（新）**：node 直连 C ABI 的轻量闸门（示例逐字节 + 报错路径 + 三桶桩），不依赖浏览器，进 CI。
- **`scripts/fmt-check.sh` 作用域加 `web/examples/*.lm`**：示例也是手写 `.lm`，不该落在格式化闸门外。
- **CI 新增 `wasm` job**：装 `wasm32-unknown-unknown` → `OFFLINE=0 ./scripts/build-wasm.sh` → `node scripts/wasm-smoke.mjs`
  → 站点资源在位检查（`assets/wasm/*` 三件 + `index.html` 里 `id="play"` 与产物名）。

### 实测数字

- **wasm 体积**：609,619 字节（约 595 KiB）。导入表为空（`WebAssembly.Module.imports` 为空列表），不跟宿主交换任何东西。
- **浏览器内（无头 Chromium 146 + CDP，真页面 `index.html`）**：11 条断言全过——5 条示例 stdout 与 CLI 逐字节一致、exit 0；
  改代码再运行出现新句子；坏语法回 `main.lm:1:16: error[E2001]: 期望标识符，实际得到 关键字 end`、exit 1；
  wasm 资源确实被 fetch（`performance.getEntriesByType('resource')` 抓到 `lumen-web.wasm`，`transferSize=609919`/`decodedBody=609619`）；
  三张截图（桌面 1440×900 结果态、移动 390×844、报错态）存 `dev/artifacts/2027-01-01-wasm/`，
  且是对**线上真站** `https://ongikan.github.io/lumen/` 抓的（不是本地副本）。
- **宿主零回归**：`cargo test --offline` **330 passed / 0 failed / 4 ignored**；`selfhost/bootstrap.sh` C1 == C2（195,190 字节的 C，
  lumenc1 170,784 / lumenc2 177,392）；`FAST=1 ./verify.sh` 解释档 **21/21** + 编译档 **21/21**；`bench/fastcmp.sh` 一致 **56** / 跳过 **7** / 问题 **0**；
  `bench/guard.sh` 九内核全在 25% 容差内（`struct` +18.0% CV 17.07%、`arr` +13.1% CV 12.75%、`sieve` +9.5%、`float` −37.5%、`matmul` −17.5%，
  其余 ≤1%，与「本轮只动 wasm 侧门控、原生路径零改动」一致）。
- **浏览器内能力桩**：`read_file` / `time_ms` / `env` / `run` / `exec` / `sys_pid` / `sys_setenv` / `cpu_count` / `exit` / `net_connect` / `gui_open`
  逐个探针均返回 `lumen runtime error: 浏览器内不可用（桶）：…`，exit 1，无 trap；`get_args()` 返回 0 项（浏览器内确实没有命令行参数）。

### 上线后才暴露的缺陷：`import()` 的说明符规则

`PLAY_LOADER_CANDIDATES` 原来写 `["assets/wasm/lumen-loader.js", "../assets/wasm/lumen-loader.js"]`。
本机静态服务器把仓库根当站点根，`"../assets/…"` 与 `"assets/…"` 落到同一个目录，所以本地 11/11 全过、
CI 的 node 冒烟（走 `wasmBuffer`）也全过；但线上 Pages 的页面在 `/lumen/` 子路径下：
`import("assets/x")` 被浏览器当成**裸包名**直接抛 `Failed to resolve module specifier`，
`"../assets/x"` 又从 `/lumen/` 逃到站点根、404 —— 真站上 wasm 根本加载不到。
改成单一 `"./assets/wasm/lumen-loader.js"`（清单与 wasm 地址同口径）后，用
`./scripts/wasm-browser-check.sh --url https://ongikan.github.io/lumen/` 对线上真站复跑 **11/11**
（`transferSize=196402`、`decodedBody=609619`，浏览器 negotiated 压缩后实际传输约 192 KB）。
**教训：本地 server 的根路径恰好等于站点根，会掩盖子路径部署的一切相对路径问题；
验收脚本必须支持 `--url` 打线上。**

### 收尾自查补的两处（复核之后）

- **兜底示例与 `examples.json` 逐字对齐**：页面里有一份内联兜底示例，供 `examples.json` 拉取失败时用。原先那 4 条是早期手写的（`你好世界` / `递归斐波那契` / …），与线上 5 条不同——网络一抖，页面就显示「能打开、但跑出来的输出与会话里说的对不上」的假象。现改为由 `examples.json` 直接生成，并加 `scripts/check-fallback-examples.mjs`（已进 CI）逐字段比对。
- **截图脚本修正**：`shot()` 原来靠 `scrollIntoView` + `Page.captureScreenshot.clip` 定位，在无头 Chromium 下两处失真：① `html { scroll-behavior: smooth }` 让滚动只排队不生效（截到页面顶部）；② `clip` 是**文档坐标**，浏览器只画视口附近，离屏区域拍出来是纯白（截到空白图）。现改为「设视口 → `Page.reload` 让视口生效 → `scrollTo` 并回读 `scrollY` → 直接截视口」。移动端另把 `Emulation` 的 `mobile` 固定 `false`：`mobile:true` 时 Chrome 会对超宽内容做 shrink-to-fit（整页缩到约 0.46 倍），截出来像「内容只占左半屏」，那是模拟器行为，真机在 `width=device-width` 下是横向溢出可滑动。

### 已知限制（下一轮入口）

- **浏览器内文件名固定 `main.lm`**：CLI 用真实路径，这是唯一约定差异，写进 loader 契约。
- **`exit()` 无法在浏览器里终止解释器**：明确报错并提示改用 `return`；若要真支持，得给解释器加跨层「提前退出码」通道。
- **wasm 不做 `import` 展开**：示例把 `std/stack` 定义内联进单文件，绕开浏览器无文件系统。
- **loader 的 streaming 回退**：浏览器里跑过 `instantiateStreaming` → `fetch + instantiate` 回退；node 侧只用了 `wasmBuffer` 路径。
- **`wasm-opt` 未上**：595 KB 里仍带 name/producers 段；若要压缩体积得先证明可装且不给 CI 加依赖。
- **移动端页面级横向溢出**：390 视口下 `documentElement.scrollWidth` 854 是基线既有问题（其它版块长代码块），本轮未加剧，
  试用块自身 `scrollWidth` 零溢出。
