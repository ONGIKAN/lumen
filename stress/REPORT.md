# tbox 压测报告（第 ①② 步产物）

- 时间：2026-12-09
- 工程：`stress/`（文本工具箱 tbox，21 个手写模块 + 110 个生成模块，子命令式 CLI）
- 编译器：`lumen/target/debug/lumen` v0.3.0
- 机器：4 vCPU Debian 12（噪声大，同一操作可差 30%，取中位/最小值）
- 原则：**只测量、不修复**。遇到的编译器缺陷只记录，不动 codegen。

> 修复已完成，复测数据见第七节。第二节保留的是修复前的原始采样，用于对照。

## 一、工程规模

| 项 | 值 |
|---|---|
| `.lm` 总行数 | 22528 |
| 非空非注释行 | 约 1.9 万 |
| 手写模块 | 21 个，3817 行 |
| 生成模块（`tools/gen.py`） | 110 个，18590 行（含注释与 import） |
| 编译单元 | 130 个 |
| `import` 边 | 134 条 |
| 产物 `.o` | 131 个（130 模块 + rt.o） |
| 测试数据 | `data/sales.csv` 2484 行（引号/逗号/字段内换行）、`conf.json`、`conf.toml`、`demo.ml`、`doc.md`、`card.tmpl` |

### 手写模块（17 个功能件 + 4 个基础设施）

| 模块 | 行 | 内容 |
|---|---|---|
| `json.lm` | 421 | 递归下降 JSON 解析、pretty 打印、`a.b[2].c` 路径查询；Value 是 tagged 结构体，对象用 keys/vals 平行数组 |
| `minilang.lm` | 341 | 迷你语言解释器：let/print/if-else/while、算术与比较、语法树 + 互递归求值 |
| `regex.lm` | 324 | 简化正则：`.` `[..]` `[^..]` `\d\w\s` `*+?` `^$`，编译成 token 数组 + 回溯匹配 |
| `strutil.lm` | 220 | 20 个字符串函数（trim/split/join/replace/pad/case） |
| `date.lm` | 183 | 闰年、月天数、年内序号、Sakamoto 星期、加减天数、区间天数 |
| `sort.lm` | 175 | 插入/归并/快排/堆排、二分、top-k |
| `calc.lm` | 168 | 递归下降表达式求值（含幂、括号、一元负） |
| `bits.lm` | 165 | base64、CRC32、hex（无移位运算符，全用乘除模拟） |
| `csv.lm` | 160 | 引号转义、字段内换行、对齐输出、列求和 |
| `toml.lm` | 151 | 表、键值、数组、注释，产出 json.Value 树 |
| `diff.lm` | 141 | LCS 行级 diff、unified 输出、相似度 |
| `table.lm` | 135 | 按列求宽、边框、数字右对齐 |
| `md.lm` | 131 | 标题/列表/围栏代码/粗体/行内码/HTML 转义 |
| `tmpl.lm` | 131 | `{{key}}` 与 `{{#if}}` 模板 |
| `lru.lm` | 110 | LRU（map 单态实现） |
| `lexer.lm` | 101 | 词法分析（数字/标识符/字符串/运算符/关键字） |
| `glob.lm` | 80 | 递归通配符匹配 |
| `cli.lm` `log.lm` `types.lm` `main.lm` | 80/60/14/481 | argv 解析、日志与直方图、公共类型、子命令分发 |

模块间依赖是真实的：`minilang → lexer`、`toml → json + strutil`、`main → 全部`、110 个生成模块 → `strutil`。

### 生成模块的作用与局限（不夸大）

`tools/gen.py` 用同一模板生成 110 个模块，每个 20 个函数，覆盖公共结构体的字段访问、递归、字符串处理、数组聚合，并 `import "strutil.lm"` 参与真实依赖图。它们的作用是**把编译单元数拉到 130 量级**，让"接口变更传播范围"这个指标可测；它们本身不是业务代码。手写的 3817 行才是功能主体。

### 验证

编译档 `./tbox selftest` → **22/23**；解释档 `lumen run -- selftest` → **23/23**。唯一差异项是 `sort.bsearch`，原因是被测代码正确、编译器有缺陷（见 W8），不是 tbox 的 bug。

功能抽查（编译档）：`json`/`toml`/`json-get`/`table`/`md`/`csv-sum`/`tmpl`/`date`/`re`/`re-replace`/`calc`/`diff`/`run`/`b64`/`crc32` 均输出正确，中文不乱码。

## 二、四类指标

### 1. 冷编译总时长

清空 `.lumen-build` 后全量构建，130/130 重编：

| 次 | 秒 |
|---|---|
| 1 | 79.76 |
| 2 | 80.58 |

**中位 80.2 s**。

### 2. 改叶子模块的重编数量与耗时

改最后一个生成模块（无模块依赖它）内部一个常量，改回：

| 次 | 重编 | 命中 | 秒 |
|---|---|---|---|
| 1 | 1 | 129 | 2.47 |
| 2 | 1 | 129 | 2.49 |
| 3 | 1 | 129 | 2.45 |

**重编 1 / 命中 129，中位 2.47 s**。增量单元粒度本身是对的。

### 3. 改公共类型文件的重编数量与耗时

`types.lm` 给 `Stat` 加一个 `extra: int` 字段，改回：

| 次 | 重编 | 命中 | 秒 |
|---|---|---|---|
| 1 | 130 | 0 | 80.91 |

**重编 130 / 命中 0，80.9 s —— 与冷编译无差别**。改回去再花一次 80 s。

### 4. 耗时构成

| 环节 | 秒 | 说明 |
|---|---|---|
| 单个模块 `cc -c` | 0.82 | 3145 行 C，`-O2 -march=native -ftree-vectorize` |
| 链接 131 个 `.o` | 0.39 | 一次 `cc` |
| 前端（解析 + check + 全量 codegen） | ≈1.26 | 由 2.47 − 0.82 − 0.39 反推 |
| 冷编译均值 | ≈0.61/模块 | 80.2 / 130 |

三条结论：

- 冷编译 80.2 s 里 **≈99% 是 cc 调用**（130 × 0.61 ≈ 79 s），编译器前端只占 1.26 s；
- 改一个叶子模块 2.47 s，真正省下的只有 **0.82 s**（另外 129 次 cc），剩下 1.65 s 是与改动无关的固定开销（前端 1.26 + 链接 0.39）；
- 改公共类型 80.9 s，**增量为零**。

### 5. 全量重编的根因（实测）

改 `Stat` 加字段后，`m01.c` 只变 **3 行**：

```
< static const char* lm_fld_Stat[] = { "lines","words","chars","count","total" };
< static const unsigned char lm_knd_Stat[] = { 1,1,1,1,1 };
< static const lm_stdesc lm_desc_Stat = { "Stat", 5, 1, lm_fld_Stat, lm_knd_Stat };
---
> static const char* lm_fld_Stat[] = { "lines","words","chars","count","total","extra" };
> static const unsigned char lm_knd_Stat[] = { 1,1,1,1,1,1 };
> static const lm_stdesc lm_desc_Stat = { "Stat", 6, 1, lm_fld_Stat, lm_knd_Stat };
```

字段访问走 `lm_st_get(v,"extra")` 按名字查，**其他模块不需要这份定义**，只需 `extern`。每个模块各带一份全量描述符，才是"改一处布局 → 130 份 C 全变 → 130 次 cc"的唯一原因。

### 6. 两档运行对比

| 档 | 命令 | 秒 |
|---|---|---|
| 解释 | `lumen run -- selftest`（130 文件全解析） | 4.1 |
| 编译 | `./tbox selftest` | 0.03 |

## 三、撞墙点清单

按严重度排，全部有可复现证据（`stress/probe/` 下两个最小复现脚本）。

### W8｜编译档：`[...]` 数组字面量的元素全错（正确性，最高）

```lumen
local a = [7, 8];
print(a[0]);           -- 期望 7
```

| 字面量 | 编译档读出 | 解释档读出 |
|---|---|---|
| `[7, 8]` | `[1, 7]` | `[7, 8]` |
| `[1, 2, 3]` | `[1, 1, 1]` | `[1, 2, 3]` |
| `[0, 1, 2, 3]` | `[1, 0, 1, 1]` | `[0, 1, 2, 3]` |
| `[12, 11, 10]` | `[1, 12, 1]` | `[12, 11, 10]` |
| `[4]` | `[1]` | `[4]` |
| `[0, 3, 2, 5]` | `[1, 0, 1, 3]` | `[0, 3, 2, 5]` |

**长度对（`#a` 正确），元素值错，首元素恒为 1。** 用 `push` 逐个构造的数组完全正确：

```lumen
local u: int[] = [];
push(u, 7); push(u, 8);
print(u[0]);           -- 两档都是 7
```

解释档 `23/23`、编译档 `22/23` 的差异项就是它。影响面：任何用数组字面量的 Lumen 程序，编译后都可能算错；`[0,3,2,5]` 这类查找表全废。这是**主发布路径（编译档）上的静默错误数据**，排第一。

### W1｜解释档：按字节重建字符串会被替换成 U+FFFD（正确性）

```lumen
local u = "";
for i = 0, #s - 1 do u = u .. chr(char_at(s, i)); end;   -- s = "压力测试"，12 字节
```

- 编译档：`#u = 12`，内容正确
- 解释档：`#u = 36`，每个非 ASCII 字节变成 U+FFFD（3 字节），打印全是乱码
- 但 `substr("压力测试", 0, 3) == "压"` 两档都为 true，`#chr(230)` 两档都为 1

即单个字节没问题，**字符串拼接时被强制 UTF-8 lossy 校验**。任何"按字节切分再拼回"的文本处理（trim/join/替换/Markdown 渲染）遇中文，解释档必错。此前"两档输出一致"的验收之所以没抓到，是因为测试语料几乎全是 ASCII。

### W2｜接口变更传播粒度为 0（性能）

改一个结构体字段 = 80.9 s 全量重编，收益 0（见指标 3、5）。

### W3｜"增量"只省 cc，不省前端

改叶子模块仍是 2.47 s，其中 1.26 s 是解析 + check + 全量 codegen。缓存判定方式是"先生成 C 文本 → 逐字节比对"，为了知道有没有变，必须把每个模块的 C 都生成一遍。

### W4｜`module` 里不能 `export type`

`export type Foo = struct ... end` 报 `E2001：export 之后只支持 function`。结构体只能裸写 `type`，靠"结构体不参与命名空间"隐式全局可见。类型因此没有所属模块，也就没有归属者可以"独占"描述符——与 W2 同源。

### W5｜导出名不自动加前缀，必须手写全局唯一

`export function match` 在 `module glob` 里保持原名。压测中真实撞上：私有函数改名后，`glob_match_any` 里漏改的一处调用没被解释档发现（死代码未执行），编译档 check 才报 `E3002: 未定义的函数 match`。**解释档不检查未执行路径**，CI 必须走编译档。

### W6｜结构体字段名与关键字重名时报错位置在字面量处

`struct lo: int, end: int end` → 报错落在 `Span { ..., end = 10 }` 处（`E2001：期望标识符`），不在 type 定义处。同类还踩到 `local end = n - 1` 这种局部变量名。

### W7｜`touch` 文件不触发重编

`touch src/md.lm` 仍是"重编 0，命中缓存 9/129"。设计上正确（内容比对），但与 make 直觉相反。

### 附｜语言事实核对：`break` / `continue` 是存在的

我最初凭印象绕开 `break`，写出"用负数标记跳出循环"的绕路代码；查 `src/token.rs` 后确认 `break`、`continue`、`parfor`、`spawn`、`extern` 都在关键字表里（37 个）。绕路代码已全部改回 `break`。说明手册里关键字清单的**可检索性**不够。

## 四、tbox 自身在压测中修掉的 bug

1. LRU 取值顺序：`touch()` 会整体后移，先挪再读会拿到邻居的值 → 命中返回错值。改为先取值再挪。
2. Markdown 行内渲染：普通字符分支没走 HTML 转义 → `<script>` 原样输出。补 `esc_byte()`。
3. `glob_match_any` 内部调用未随函数改名更新 → 编译档 `E3002`。
4. 表格边框多打一个 `-`（`for k = 0, w[c] + 2` 应为 `+ 1`）。
5. minilang 的 `parse_block` 只在 `end` 处 break，漏了 `else` → 所有 if-else 解析失败。改成 `end` 或 `else` 都停。
6. regex 字符类 token 只写了区间起点、终点写成 0 → `[0-9]+` 永远匹配 0 处。
7. `sort.lm` 用 `end` 当变量名，与关键字冲突。
8. minilang 里 `local els = node1(8)` 被赋成 `P` 类型，checker 报 `E3003/E3006`。

## 五、按数据排的修复优先级

| 序 | 项 | 现状 | 预期 | 依据 |
|---|---|---|---|---|
| 1 | W8 数组字面量元素错（编译档） | 任何 `[..]` 字面量都可能读出错误数据 | 与解释档一致 | 主路径静默错数据，比性能问题严重 |
| 2 | W1 解释档字符串 lossy | 中文文本按字节重建必坏 | 两档一致 | 解释档正确性 |
| 3 | W2 接口传播粒度（+ W4） | 80.9 s | ≈2.5 s（130 次 cc → 1 次） | 32× 收益，根因已定位到 3 行描述符 |
| 4 | W3 前端全量 codegen | 2.47 s 里 1.26 s | ≈1.2 s | 需改成"先算内容指纹再决定是否生成 C" |
| 5 | 链接全量 | 0.39 s | — | 收益太小，不动 |
| 6 | 闭包进 JIT / `?` 短路 / `lmtypes.h` | 未测 | — | 本轮压测未覆盖，缺数据 |

第 3 项的具体做法（前一轮已定方向，本轮数据确认可行）：把 `lm_desc_*` 的**定义**收敛到"定义该类型的模块"，其他模块只出 `extern`；配套给 `Segment` 加 `structs` 字段、`codegen::generate_fast_module` 增 `owned_structs` 参数。字段访问按名字查，跨模块语义安全。

第 1 项需要先看 `codegen.rs` 里数组字面量的生成路径（`Exp::ArrayLit` 之类），确认首元素恒为 1 的来源——大概率是把"元素个数"或某个常量槽位写进了第 0 个位置。

## 六、复现

```bash
cd stress
export PATH="$HOME/.cargo/bin:$PATH"

python3 tools/gen.py --mods 110        # 生成 110 个模块（约 1.86 万行）
../lumen/target/debug/lumen build      # 冷编译 ~85 s
./tbox selftest                        # 23/23
../lumen/target/debug/lumen run -- selftest   # 23/23

python3 tools/measure.py cold  --reps 2
python3 tools/measure.py leaf  --reps 3
python3 tools/measure.py types --reps 1
```

最小复现：`probe/array_literal_bug.lm`（W8）、`probe/string_byte_bug.lm`（W1），两档对照运行即可。

原始数据在 `bench.json`。

## 七、修复与复测（W8 / W1 / W2 已修）

### 7.1 W8：数组字面量元素错

根因不是字面量生成写错，而是 **`int[]` 有两种物理表示**：

| 表示 | 元素大小 | 谁生成 |
|---|---|---|
| `T_IARR` | 8 字节 `i64` | 有类型标注的路径（`local u: int[] = []`） |
| `T_ARR` | 16 字节 `lm_val` | 推断不出元素类型的字面量（`local a = [7,8]`） |

两者在 union 里共用内存、`len` 布局相同，所以长度读出来是对的；但 `d` 的步长不同。形参按 `i64*` 直读 `T_ARR`，读到的就是 `[tag0, payload0, tag1, payload1, …]` = `[1,0,1,1]`。

三处改动：

1. `codegen::infer_lit_kind` —— 期望类型缺失且元素全是整数字面量时，直接生成 `T_IARR`；
2. `codegen::gen_call` —— 把形参的静态类型传给实参生成，`f([7,8])` 不再退化成装箱数组；
3. `rt::lm_iarr_from_val` / `lm_farr_from_val` / `lm_barr_from_val` —— 形参入口与 `local` 初始化处做一次表示归一化，兜住返回装箱数组的函数等剩余入口。

### 7.2 W1：解释档字符串 lossy

`BinOp::Cat` 走 `prim_to_string` → `format!` → `String::from_utf8_lossy`，单个非 ASCII 字节被替换成 3 字节 `U+FFFD`。改为按原始字节拼接（`val_bytes`），与 C 后端的 `memcpy` 语义对齐。`chr` / `substr` 本来就是字节正确的，未改。

### 7.3 W2：描述符收敛

`ast::Segment` 加 `structs: Vec<String>`；`Program::merge` 按文件收集结构体名（只有类型没有函数的文件也单独成段）；`codegen::generate_fast_module` 增 `owned_structs` 参数；`run()` 里拥有者生成 `const lm_stdesc` 定义，其余模块只出一行 `extern`。定义去掉 `static`，否则跨模块链接不到。

### 7.4 复测数据

| 指标 | 修复前 | 修复后 | 变化 |
|---|---|---|---|
| 冷编译（131 单元） | 80.2 s | **84.7 s** | 噪声内（+5%，机器波动可达 30%） |
| 改叶子模块 | 1 重编 / 2.47 s | **1 重编 / 2.81 s** | 基本持平 |
| 改 `types.lm` 加字段 | 130 重编 / 80.9 s | **2 重编 / 3.53 s** | **23×** |
| `./tbox selftest`（编译档） | 22/23 | **23/23** | 差项 `sort.bsearch` 由 W8 引起，已解决 |
| 解释档 `selftest` | 23/23 | 23/23 | 保持 |

`types` 仍重编 2 个而不是 1 个，两个都查清了：

- `m00.c`（`types.lm` 自己）——描述符定义变了，必然重编；
- `m130.c`（`main.lm` 入口）——它在代码里写了两处 `Stat { ... }` 字面量，新增字段要补零，生成里多一条 `lm_st_seti(t26, 5, Vint(0))`。

**字段插在开头会把代价打回去**。同一个字段，如果插到 `Stat` 的最前面，实测重编 **112 个 / 72.3 s** —— 因为 110 个生成模块的 `stat_avg`/`stat_span` 都拿 `Stat` 当形参或构造它，而字段访问在紧凑结构体里是**按下标**编的，顺序一变所有偏移全变。这是新暴露的一条撞墙点（记为 W9）：**结构体字段顺序是 ABI，加字段只能追加在末尾**。

### 7.5 验证清单（全部通过）

| 项 | 结果 |
|---|---|
| `probe/array_literal_bug.lm` 两档对照 | 6 组全部正确、两档逐字节一致 |
| `probe/string_byte_bug.lm` 两档对照 | `rebuild#` 由 36 恢复为 12，两档一致 |
| `cd lumen && cargo test` | 9 套件全 ok（含 grammar 28/25） |
| `./selfhost/bootstrap.sh` | 固定点成立 |
| `./bench/fastcmp.sh` | 一致 54 个；问题无 |
| `FAST=1 ./verify.sh` | 21/21 + 21/21 |
| `./tbox selftest` | 编译档 23/23，解释档 23/23 |

### 7.6 还剩什么

- **W3**：增量仍不省前端，改叶子 2.81 s 里约 1.26 s 是解析 + 全量 codegen。要改成"先算内容指纹再决定是否生成"，收益约 1.5 s/次。
- **W4**：`module` 内仍不能 `export type`。
- **W9（新）**：结构体字段顺序是 ABI，加字段只能追加在末尾。想支持任意位置插字段，得把访问从"按下标"改成"按字段名查"（慢）或引入字段编号表（要改 ABI）。当前先当成语言约束写进规格。
- 表示不一致的两个来源已被归一化挡住，但**根子上仍是两种表示并存**。彻底做法是让 checker 的推断结果一路传到 codegen（原方案 C），或 `int[]` 只保留一种表示。这一项不影响正确性，属技术债。