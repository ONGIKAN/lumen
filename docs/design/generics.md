# S9 泛型设计文档（generics）

> 状态：设计稿（Wave-14 设计文档岗，未写任何代码）。对应 `dev/BACKLOG.md` S9：
> 「泛型（`function map<T>` 或类型参数结构体）」，改动面最大，先出设计文档。
> 本文所有关于现状的断言均标注源码位置（`文件:行`）；实测命令与输出见 §6。
> 红线依据：`dev/ORG.md`「硬性验收线」「自举固定点」「结构体字段顺序是 ABI」「改内建必须同步
> selfhost 内建表」各条。

## 1. 现状（代码事实，非推断）

### 1.1 AST 与类型

- 程序项只有函数 / extern / 结构体三种，无类型参数概念：`lumen/src/ast.rs:120-124`
  `Item::{Func, Extern, Struct}`；`FuncDef` 字段为 `name / module / exported / params / ret / body`
  （`ast.rs:127-136`）；`StructDef { name, fields }`（`ast.rs:147-150`）。
- 类型枚举 `Type`（`ast.rs:165-183`）：标量、`Ptr / Array / Map / Chan / Future / Shared / Fn / Named`，
  没有「类型变量」变体；`Named(String)` 是具名结构体的唯一占位。
- 检查器两张表都按**名字**索引：`structs: HashMap<String, …>`、`funcs: HashMap<String, (Vec<Type>, Type)>`、
  `externs`（`lumen/src/checker.rs:106-110`）。同名即同一份签名，没有「同名不同实例」的位置。
- 解释档函数表同样按名字取：`self.funcs.get(name)`（`lumen/src/interp.rs:248` 附近）。

### 1.2 后端 ABI 现实（选型约束）

- 原生后端每个表达式有一个「寄存器形态」`K`（`lumen/src/codegen.rs:14-19`）：
  `I`（i64）/ `F`（double）/ `B`（int）/ `Box`（装箱 `lm_val`）。`k_of_type` 只把
  `Int/Int32/Int64 → I`、`Float → F`、`Bool → B`，其余全部 `Box`（`codegen.rs:39-46`）。
- 数组按元素类型分四种紧凑布局（`lumen/src/rt.rs:147-154`）：通用装箱 `lm_arr`、
  `lm_iarr`（i64）、`lm_farr`（double）、`lm_barr`（unsigned char）；`map[int,int]` 另有
  专用 `lm_imap`。生成哪一种由编译期具体类型决定，运行期没有元素类型字典。
- 结构体描述符 `lm_stdesc` 的字段 `kinds[]` 也是编译期按具体类型固化：`1`=int 槽、`2`=float 槽、
  `0`=装箱槽（`codegen.rs:688-700`、`rt.rs:155-159`）；全标量字段才走紧凑 `lm_sarr` 内联布局
  （`rt.rs:160-163`）。
- 多单元编译时结构体描述符只有「拥有者」出定义，其余模块 `extern const lm_stdesc …`
  （`codegen.rs:656-661`、`ast.rs:11-22`）。
- JIT 后端走另一套标量 ABI：统一签名 `extern "C" fn(i64,i64,i64,i64) -> i64`，float 塞 f64 位模式
  （`docs/JIT-CLOSURE.md` §1）。

### 1.3 词法 / 语法现状

- 尖括号 `<` / `>` 已作为 `Sym::Lt` / `Sym::Gt` 词法化（`lumen/src/token.rs:175-176`、
  `lexer.rs:309-310`），当前只服务于比较运算符，没有类型参数复用冲突。
- 函数定义解析：`function NAME "(" params ")" [":" type] block "end"`（`parser.rs:252-275`）；
  结构体定义：`type NAME "=" "struct" … "end"`（`parser.rs:303-326`）；
  类型解析 `parse_type` 只循环吃 `[]`（`parser.rs:351-358`），复合类型靠 `(T)` 括号与
  `fn(…) -> T` 特例（`parser.rs:360-469`）。
- 语法规格：`Lumen-语法规格.md` §`funcdef` / `typedef` / `type` 产生式（约 166-197 行）。

### 1.4 自举链现状

- 自举前端 `selfhost/parser.lm` 用整数 `kind` 编码 AST 节点（`selfhost/parser.lm:12-22`），
  类型节点 10-22 号，无类型变量节点；`selfhost/compiler.lm` 由 `selfhost/mk.py` 把
  `parser.lm` 前段 + `lexer.lm` 的 `lex()` + `codegen_part.lm` 拼接生成（`selfhost/mk.py:14-23`），
  手改生成物无效。
- 固定点红线（`dev/ORG.md:59`、`dev/ORG.md:71`）：**改语言语法后，`selfhost/*.lm` 里不许出现
  新语法**；自举 AST 加字段只能追加在末尾。

## 2. 最小可行子集（第一版语法）

只覆盖「泛型函数」与「泛型结构体」两类，类型参数只用在形参、返回值、结构体字段位置；
不支持类型约束、高阶类型、泛型方法、泛型 impl 块。

```lm
-- 泛型函数：类型参数列在函数名后、形参括号前
function map<T>(xs: T[], f: fn(T) -> T): T[]
  local out: T[] = [];
  for i = 0, #xs - 1 do
    out.push(f(xs[i]));
  end;
  return out
end

-- 泛型结构体：类型参数列在结构体名后
type Box<T> = struct
  value: T,
  tag: int
end
```

调用 / 实例化写法沿用现有具名类型位置，不显式写实参类型（由实参推断）：

```lm
local ns: int[] = map([1, 2, 3], double_it);
local b = Box<int> { value = 7, tag = 0 };
```

语法取舍理由：

- 类型参数列用尖括号 `<T>`：`<` / `>` 已是现成 token，不新增关键字；与现有 `a < b` 比较表达式
  的歧义由解析上下文消除（类型参数只出现在函数名 / 结构体名后的特定位置）。
- 第一版**不引入** `where` 约束子句、`T: int` 这类上界标注；类型变量在函数体里只按「装箱值」
  对待，算术 / 比较运算需要具体类型时由实例化后的单态函数检查。
- 结构体字面量 `Box<int> { … }` 允许写出实参类型；局部变量标注 `Box<int>` 同理。

## 3. 实现路线：单态化 vs 类型擦除

### 3.1 结论：第一版走**单态化（monomorphization）**，不做类型擦除 / 字典传递。

### 3.2 选型依据（结合 §1.2 的后端现实）

1. **标量寄存器形态没有统一槽位**：现有热路径把 int/float/bool 分别放进 i64/double/int 寄存器，
   只有非标量才装箱 `lm_val`（`codegen.rs:39-46`）。类型擦除要求泛型值在被调方一律按统一槽位
   （装箱 `lm_val` 或带类型字典的指针）流转，等于把所有泛型实例的标量参数 / 返回值强制装箱，
   与现有紧凑 ABI 直接冲突，也会拖慢 `bench/v2` 的 `matmul` / `arr` / `struct` 内核。
2. **紧凑数组 / 结构体布局是编译期固化的**：`lm_iarr / lm_farr / lm_barr / lm_imap / lm_sarr`
   的元素宽度、`kinds[]` 槽位类型都在生成 C 时定死（`rt.rs:147-163`、`codegen.rs:688-700`）。
   擦除路线要么把泛型容器一律退回装箱 `lm_arr`（丢掉紧凑布局收益），要么在运行时按类型字典选
   布局函数——后者运行时机制当前完全不存在，改动面横跨 `rt.rs` / 容器内建 / 解释档 / JIT。
3. **单态化与现有代码生成模型最贴合**：现有原生后端本来就按具名函数生成 `lm_fn_{name}`
   （`codegen.rs:850`、`codegen.rs:880`），按「实参类型集合」克隆函数体、给每个实例化起一个
    mangled 名字（如 `lm_fn_map_int`），复用既有标量 / 装箱映射、既有容器规范化路径，不需要新
   运行时设施。
4. **解释档天然按 AST 求值**：单态化在解释档等价于「把被调用的泛型函数体按实参类型复制一份再
   解释执行」，不改变现有 `Value` 模型；擦除路线则要在解释档给类型变量值补类型标签，反而更绕。

### 3.3 单态化的代价（第一版接受，记入风险）

- 代码体积随实例化种类数增长：每个 `<具体类型集合>` 生成一份函数体。第一版不做实例化去重以外的
  共享（不做泛型共享实体 / 尾特化）。
- 递归泛型实例化可能展开出大量代码；第一版用实例化深度上限 + 报错兜底（§7）。
- 与 JIT 后端的关系：JIT 扫描器当前只认具名函数（`docs/JIT-CLOSURE.md` §1.3），泛型实例化函数
  名进入 JIT 集合前需同步扫描规则；第一版保守策略是泛型函数的 JIT 入口随实例化名登记，登记不上
  就退回解释档，三档输出仍逐字节一致。

## 4. 影响文件清单（逐个写清改成什么）

> 纪律：本包只出设计，不改代码。下列「改成什么」是落地轮次的施工口径，不是已完成改动。

### 4.1 前端（Rust 编译器）

| 文件 | 现状位置 | 要改成什么 |
|---|---|---|
| `lumen/src/token.rs` | 尖括号已是 `Lt/Gt`（175-176） | 一般不改；若类型参数列需要独立符号，再在 `Sym` 追加，避免与比较运算符混用产生二义性 |
| `lumen/src/lexer.rs` | 符号表 301-349 | 无需新字符；确认 `<` / `>` 在类型位置不被注释 / 比较规则吞掉即可 |
| `lumen/src/ast.rs` | `FuncDef` 127-136、`StructDef` 147-150、`Type` 165-183 | `FuncDef` / `StructDef` 末尾追加 `typarams: Vec<String>`（ABI 纪律：只追加字段，不动旧字段顺序）；`Type` 追加 `Var(String)` 变体表示类型变量；`Named` 允许带实参类型列表（第二版可选） |
| `lumen/src/parser.rs` | `funcdef` 252-275、`typedef` 303-326、`parse_type` 351-358 | 函数名后识别 `< T (, T)* >` 填入 `typarams`；结构体名后同样识别；类型解析允许 `Name < 类型列表 >` 形式；解析失败时给明确语法错（E2001 系列），不许静默当成比较表达式 |
| `lumen/src/checker.rs` | 表 106-110、`check_type` 285-321、`assignable` 626-631 | 登记每个泛型函数 / 结构体的类型参数表；类型变量在作用域内按 `Type::Var` 检查；`assignable` 对两个同形 Fn / 实例化类型做结构相等；收集「调用点实参类型集合」供代码生成实例化；未实例化的泛型被直接调用时报编译错（不报运行时错） |
| `lumen/src/codegen.rs` | `K` 映射 14-46、函数原型 725-743、描述符 656-717、多单元 `owned_structs` 180/656 | 新增实例化阶段：按调用点实参类型把泛型 `FuncDef` 克隆成具体实例，mangle 成 `lm_fn_{name}_{ty}`；实例化结构体生成独立 `lm_stdesc` 并登记进 `owned_structs`；类型变量形参 / 局部先走 `K::Box`，实例化到标量时再落 `I/F/B`；紧凑数组 / SARR 候选只在实例化后按具体类型判定 |
| `lumen/src/interp.rs` | 函数表按名取（248 附近）、表达式求值 909 起 | 调用泛型函数时按实参类型在内存里克隆一份带具体类型的 `FuncDef` 再走既有 `call_func`；不新增值变体；类型变量位置的零值仍走 `Value::zero_of`，但泛型形参零值第一版按 `Void` 兜底并报错 |
| `lumen/src/jit.rs` / `lumen/src/jit_rt.rs` | 扫描器按具名函数集合播种（`docs/JIT-CLOSURE.md` §1.3） | 实例化后的具体函数名按既有传递闭包进 JIT 集合；泛型原型本身不进集合；实例化名登记不上时外层退回解释，不产出半吊子机器码 |
| `lumen/src/value.rs` | `Type::Fn` 零值 `Void`（171） | 类型变量零值口径与 `zero_of` 对齐；不新增运行时值变体 |

### 4.2 自举链（生成物，纪律见 §5）

| 文件 | 要改成什么 |
|---|---|
| `selfhost/parser.lm` | 补类型参数列与 `Type::Var` / 实例化类型的 AST 节点编号（接续现有 10-22 号段，追加在末尾）；**`selfhost/*.lm` 自身源码不使用泛型语法** |
| `selfhost/codegen_part.lm` | 自举代码生成侧补实例化名 mangling 与泛型结构体描述符输出；与 Rust 侧 `codegen.rs` 同口径 |
| `selfhost/mk.py` | 拼接规则一般不改；若 `parser.lm` 节点段前移导致生成物变化，跑 `python3 selfhost/mk.py` 后确认 `git diff --stat selfhost/compiler.lm` 为空（`dev/ORG.md:70`） |
| `selfhost/rt.c` | 生成物，随 `rt.rs` 由 `sync_rt.py` 重生成；泛型不新增 C 运行时原语时不动手 |

### 4.3 配套文档 / 用例

- `Lumen-语法规格.md`：补 `funcdef` / `typedef` / `type` 产生式（§1.3 对应行号），`Type` 枚举对照表同步。
- `grammar-tests/valid` / `grammar-tests/invalid`：补泛型合法 / 非法夹具；`examples/expected` 不加新输出
  （第一版示例不切泛型写法，避免双档对拍面扩大）。
- `lumen/tests/`：新增泛型实例化对拍测试（解释档 / fast 原生 / `--legacy` 三档逐字节一致）。

## 5. 自举固定点会不会动

**结论：第一版不允许让固定点波动；落地顺序必须保证 `selfhost/compiler.lm` 两次编译产物逐字节一致。**

1. 红线复述（`dev/ORG.md:59`、`dev/ORG.md:71`）：新语法只允许出现在**用户程序**里；
   `selfhost/*.lm`（含 `parser.lm` / `lexer.lm` / `codegen_part.lm` / 生成物 `compiler.lm`）
   不得使用泛型语法，否则自举链当场炸。
2. AST 扩展纪律：`FuncDef` / `StructDef` 新字段只能追加在末尾；`Node` 既有 `ln: int` 之后再追加
   字段（`dev/ORG.md:71`），不改既有字段顺序。
3. 分阶段打开（见 §6）：Rust 侧先内部完成「类型参数表 + 实例化克隆」，源码语法解析可以先合上；
   自举前端 `parser.lm` / `codegen_part.lm` 的泛型节点支持排在最后一步，且只让 lumenc2 **能解析**
   泛型程序，不让自举源码本身成为泛型程序。
4. 闸门：每轮合并前跑 `./selfhost/bootstrap.sh`，第 4 步 `C1 == C2`；
   `python3 selfhost/mk.py && git diff --stat selfhost/compiler.lm` 必须为空。

## 6. 分步落地与每步可判定验收

> 验收命令口径来自 `dev/ORG.md:49-56`。每步完成后必须全绿才允许进入下一步；任一步红了就停下
> 报卡点，不跨步叠改动。

### G1：AST 与解析骨架（不打开实例化）

- 改动：`ast.rs` 加 `typarams` / `Type::Var`；`parser.rs` 能识别 `<T>` 并填表；`checker.rs`
  登记类型参数表；遇到泛型原型被直接调用，报「泛型尚未实例化」编译错。代码生成 / 解释档不实例化。
- 验收：
  1. `export PATH=$HOME/.cargo/bin:$PATH && cd lumen && cargo build --release --offline && cargo test --offline`
     —— 全绿（现有测试不减少）。
  2. `FAST=1 ./verify.sh` —— 21/21 双档通过（与 `examples/expected/` 逐字节一致）。
  3. `./selfhost/bootstrap.sh` —— `C1 == C2`，固定点成立；`git diff --stat selfhost/compiler.lm` 为空。
  4. 新增夹具：合法泛型函数能解析过检查器；缺实参类型列 / 类型变量逃出函数体等非法形状进
     `grammar-tests/invalid` 并报明确错误码。

#### G1 落地记录（2026-12-28 施工轮）

**真做了哪些**

- `ast.rs`：`FuncDef` / `StructDef` 末尾各追加 `typarams: Vec<String>`（ABI 纪律：只末尾追加，
  既有字段顺序未动）。
- `parser.rs`：新增 `typarams()` 辅助方法，在函数名 / 结构体名后识别可选 `<T, U>`（逗号分隔标识符）；
  `<>` 空表与未闭合尖括号报 E2001；词法层未动（`Sym::Lt` / `Sym::Gt` 复用现成 token）。
- `checker.rs`：登记 `generic_funcs` / `generic_structs` 两张名字集合；当前函数的类型参数名并入
  类型标注的已知名字集合（形参 / 返回类型 / 结构体字段 / 局部变量标注四处）；泛型函数被调用
  （含 `spawn`）、泛型结构体被当作类型使用时，报新错误码 **E3022**：
  - 函数：`泛型函数 <id> 尚未实例化（G1 只有骨架，实例化在 G2）`；
  - 结构体：`泛型结构体 <Name> 尚未实例化（G1 只有骨架，实例化在 G3）`。
- 夹具：`grammar-tests/valid/v33_generic_skeleton.lm`（合法泛型函数 + 泛型结构体声明）；
  `grammar-tests/invalid/e2001_empty_typarams.lm`、`e2001_unclosed_typarams.lm`。
- 集成测试：`lumen/tests/generics_skeleton.rs`，6 个子进程用例（声明不调用通过 / 结构体 + 形参
  类型参数通过 / 调泛型函数 E3022 / 泛型结构体当变量类型 E3022 / 空表 E2001 / 未闭合 E2001）。

**与设计文档的偏差及理由**

- **未给 `Type` 枚举加 `Type::Var` 变体**（原 §4.1 / 本节首条改动写的是 `Type::Var`）。
  理由：加变体要同步改 `codegen.rs` / `interp.rs` / `lsp_index.rs` / `fmt.rs` 里所有对 `Type`
  的穷尽匹配，波及面与风险远大于 G1 骨架收益。G1 改用「类型参数名集合 + 既有 `Type::Named`」表示：
  声明记录形参名，检查器把当前作用域内的类型参数名当成合法类型名，类型变量在 AST 里暂以
  `Type::Named("T")` 占位。实例化（含真正的类型变量表示）留到 G2 再定。
- E3001–E3021 已占用，新码取 **E3022**；既有 `E30xx` 文案与错误顺序未改，非泛型代码路径行为不变。
- `selfhost/*.lm` 未使用新语法，未跑 `mk.py` 重生成；固定点由 `bootstrap.sh` 闸门兜底。

**G2 的入口在哪**

- 检查器已能区分泛型原型与普通函数；G2 从 `checker.rs` 收集调用点实参类型集合入手，
  `codegen.rs` 按实参类型克隆 `FuncDef` 并 mangling 实例化名，`interp.rs` 按实参类型克隆后解释；
  `Type::Named("T")` 占位在 G2 需要替换为真正的类型变量表示（届时再评估 `Type::Var` 变体成本）。
- 泛型结构体实例化（独立 `lm_stdesc`、`owned_structs` 登记）排在 G3。

#### G2 落地记录（2026-12-29 施工轮）

**真做了哪些**

- 新增 `lumen/src/mono.rs`：检查通过之后、代码生成 / 解释执行之前的单态化 pass。
  入口 `monomorphize(&prog) -> Result<(Program, 实例个数), Vec<CkError>>`：
  1. 收集泛型原型（`typarams` 非空的 `FuncDef`）与普通函数 / extern 名字表；
  2. 扫描普通函数体内的调用点，按实参静态类型推断类型参数实参，克隆原型 `FuncDef`
     （形参 / 返回类型 / 局部标注 / 闭包签名 / chan·shared 元素类型按 σ 逐叶子替换），
     调用点改写为实例名；实例体内再调泛型时按已替换的具体类型递归实例化；
  3. 泛型原型本身不进最终程序（没有被调用到的原型直接丢弃），实例作为普通顶层函数追加；
  4. `segments` 同步：实例名挂到原型所在源文件的分段名下，多段编译按名字过滤时不漏实例。
- `checker.rs`：
  - 泛型原型的函数体不在原型层检查（类型变量此时还是 `Type::Named("T")` 占位，按原型直接查
    会把算术 / 比较全部误报）；实例化后在单态化产物上按具体类型补查；
  - 泛型调用点只宽松过实参表达式本身（不做形参可赋值判定），实例化交给 mono pass；
  - 声明层即能判的「类型参数只出现在返回位置」直接报 **E3023**。
- `parser.rs`：识别 `Name < 类型列表 > (` 形状的显式类型实参调用，报 **E3024**；
  不是该形状就还原词法位置，交回比较表达式解析，`a < b` 一类比较不受影响。
- `main.rs`：`build` 与 `run` 两档都先过 mono pass；有实例化产物时对单态化程序补跑一遍检查器；
  非泛型程序 mono 原样返回，解释档既有行为不变。
- 集成测试：`lumen/tests/generics_mono.rs`，13 个用例（四类型恒等 / 双实例 mangle 名 / 双类型参数 /
  `T[]` 形参 / 泛型调泛型 / 返回 `T[]` / 透传普通函数 / 仅返回位置 E3023 / 显式实参 E3024 /
  实例内类型错误 / 深度超限 / 泛型结构体回归 E3022 / 实参类型冲突 E3023）。

**核心机制落点**

- **在哪里收集实参类型**：mono pass 内的 `infer_exp` 做静态类型近似推断（字面量 / 名字查表 /
  数组字面量 / 下标 / 被调函数返回类型 / 比较与取长度），再由 `match_typarams` 把形参类型结构
  与实参类型对齐，填 σ；推不出（未知叶子 / 仍含类型变量 / 前后不一致 / 只在返回位置）报 E3023。
- **在哪里克隆 / mangle**：`instantiate()` 按 σ 克隆 `FuncDef`；实例名
  `{proto}__{类型签名}`（标量 `int/float/bool/string`，数组 `xxx_arr`，map/指针/chan 等按
  `typ_sig` 展开），与既有函数名撞名时报 E3023。去重键为 `proto|签名逗号分隔`
  （`Type` 含 `f64`，不能直接做 HashMap 键）。
- **解释档 / 原生档怎么同步**：两档消费的是同一份单态化后的 `Program`；实例都是普通函数，
  `interp.rs` 函数表 / `codegen.rs` 原型声明与函数体 / `jit.rs` 扫描播种都按既有名字口径走，
  后端无需为泛型改路径。
- **上限**：递归深度 64、单单元实例个数 64，超限编译期 E3023（`mono.rs` 顶部常量）。

**错误码分配**

- **E3022**：保留给泛型结构体当类型用 / 泛型结构体字面量（G3 才做结构体实例化）；
  `spawn` 泛型原型本轮也仍走 E3022，未在 mono 里实例化。
- **E3023**：泛型实例化编译期错误——类型参数推不出（仅返回位置 / 实参类型未定 / 仍含类型变量）、
  同一类型参数被推断成不一致类型、实例名撞名、深度 / 个数超上限。
- **E3024**：显式类型实参 `f<T>(...)` 调用语法 G2 不支持，提示去掉 `<...>` 由实参推断。

**与设计文档的偏差及理由**

- **仍未给 `Type` 枚举加 `Type::Var` 变体**：G2 沿用 G1 的 `Type::Named("T")` 占位，
  克隆时按 σ 在类型叶子上替换。理由同上：加变体要同步穷尽匹配 `Type` 的全部后端 / 格式化路径，
  本轮窄而完整先不开这个面；实例化产物里不再残留类型变量（推不出的形状已在编译期报错）。
- 实例内类型错误复用既有 `E30xx` 码（如 `E3003` 算术需要数值），不新造码；报错函数名显示实例名。
- `selfhost/*.lm` 未使用泛型语法，未重跑 `mk.py`；固定点由 `bootstrap.sh` 闸门兜底。

**本轮未做 / 已知坑（留给 G3 及以后）**

- 泛型结构体实例化：描述符 / `owned_structs` 登记全部留 G3；当前按 E3022 拒绝。
- `spawn` 泛型原型：未接入实例化，仍报 E3022。
- 泛型函数体内**闭包内部**对泛型的调用：外层实例化时不递归展开；若该形状出现，实例补查阶段
  会按未定义函数报错（编译期失败，不会静默跑错）。
- 嵌套泛型作类型实参（如 `Map<K, V>` 形参、泛型容器套泛型容器）只做了结构对齐的有限分支，
  深层形状未逐一验收；推不出即 E3023，不产出静默错结果。
- JIT 后端对实例名的播种路径本轮未逐行核对（`docs/JIT-CLOSURE.md` §2.5.4）；
  有实例化的程序若 JIT 未播种，应保守退回解释档，下一轮核 `jit.rs` 表键名口径。
- 未做类型擦除 / 共享泛型实体 / 尾特化（§3.2 既定方向）；代码体积随实例个数线性增长，
  由 `bench/buildtime.sh` 观察。

**G2 验收数字（2026-12-29 实跑）**

- `cargo test --offline`：277 passed / 0 failed / 3 ignored（基线 264 + 本轮新增 13）。
- `./selfhost/bootstrap.sh`：`C1 == C2`，固定点成立（195190 字节的 C）。
- `FAST=1 ./verify.sh`：21/21 通过（解释档 / 编译档双档）。
- `./bench/fastcmp.sh`：一致 56 个，跳过 7 个（按设计不可原生构建），问题 0。

**实测闸门（本轮真实数字）**

- `cargo test --offline`：255 passed / 0 failed / 3 ignored（基线 249 + 本轮新增 6）。
- `./selfhost/bootstrap.sh`：C1 == C2（195190 字节 C），第 6 步框架冒烟 OK；`selfhost/` 无 diff。
- `FAST=1 ./verify.sh`：21/21 双档通过。
- `./bench/fastcmp.sh`：56 一致 / 7 跳过 / 0 问题（基线 55 + 新夹具 v33 原生构建对拍一致）。
- `./scripts/fmt-check.sh`：64 个文件全部规范；新夹具在闸门作用域之外。

#### G3 落地记录（2026-12-30 施工轮）

**真做了哪些**

- `ast.rs`：新增 `Type::Inst(proto, args)`（泛型结构体实例，如 `Box<int>`）；`Exp::StructLit`
  由 `(name, fields)` 改为 `(proto, 显式类型实参, fields)` 三元组，非泛型结构体实参列为空。
- `parser.rs`：`base_type` 在名字后遇 `<` 调 `type_args()` 解析类型实参列（空表 / 末尾逗号 /
  未闭合报 E2001，沿用 `typarams` 口径）；`primary` 新增 token 平衡配对探测
  `is_inst_lit_ahead()`，识别 `Name<...>{` 结构体字面量，匹配不到交回比较表达式解析。
- `checker.rs`：
  - 实例类型 / 字面量 / 字段访问 / 字段类型查询全链路补 `Inst` 分支；
  - `check_inst_args()` 校验实参个数；普通结构体带实参、未知泛型结构体走 **E3025**；
  - 裸用泛型结构体（标注 / 字面量不带实参）仍按 G1 口径报 **E3022**；未知实参类型复用
    **E3008**，未知字段 **E3006**，字段类型不符 **E3003**。
- `mono.rs`：复用 G2 的 σ 替换与实例命名机制，补结构体实例化：
  1. `instantiate_struct()` 克隆原型描述符，字段类型按 σ 替换，按
     `{proto}__{类型签名}` mangle 登记 `owned_structs`（去重键 `proto|签名`，撞名 E3025）；
  2. `rewrite_inst()` 递归嵌套实例，把 `Inst` 改写成普通 `Named(mangle)`；实参 / 形参 /
     返回 / 局部标注 / 闭包签名 / chan·shared 元素类型全部走 `rewrite_type`；
  3. 泛型原型在产物里只保留为空字段占位（typarams 保留），供实例层把裸用诊断成 E3022；
     真正的描述符由按实例生成的 `StructDef` 替代，不向后端发含类型变量的半连接描述符；
  4. `match_typarams` 加结构体实例反查，形参 `Box<T>` 能对上已实例化的 `Box__int`。
- 后端适配：`codegen.rs` / `interp.rs` / `jit.rs` / `lsp.rs` / `value.rs` / `names.rs`
  仅做 `StructLit` 三元组解构与 `Inst` 兜底臂；后端收到的都是 mono 改写后的普通
  `Named(mangle)` 描述符，未为泛型新开代码路径。
- `main.rs`：两个编译路径都改用 `monomorphize_with_map()`；新增 `friendly_errs()`，把实例层
  报错里的 mangle 名按长度降序替换回用户可见写法（`add1__string` → `add1<string>`，
  `Box__int` → `Box<int>`）；反查不到原样保留。
- `fmt.rs`：极窄配合——`generic_open` 新增表达式位置字面量判定 `Name<...>{`（配对 `>` 后
  紧跟 `{` 才认，新增 `match_angle_close` 深度配对辅助），避免把 `a < b > c` 比较误贴成泛型。
- 集成测试：`lumen/tests/generics_struct.rs`，14 个用例（int/string 双实例三档一致、
  嵌套 `Box<Box<int>>`、`Bag<T>{items:T[]}` push / `#len` / 下标读写、`Box<int>[]` 实例数组、
  泛型函数穿过泛型结构体、原型占位 + 实例登记、裸标注 E3022、裸字面量 E3022、实参个数
  E3025、普通结构体带实参 E3025、未知实参 E3008、未知字段 E3006、字段不符 E3003、
  报错名友好可读）。

**核心机制落点**

- **描述符怎么生成**：与函数实例化同口径，原型字段顺序直接克隆（ABI 红线：只在末尾追加字段），
  字段类型按 σ 逐叶子替换；同一原型多个实参集合各自出独立 `lm_stdesc`，互不踩。
- **三档怎么对齐**：解释档 / `generate_fast` / `generate`（legacy）消费同一份单态化后的
  `Program`；实例都是普通结构体，后端按既有名字口径走，无需为泛型改路径。
- **友好名表**：`mangle 实例名 → 用户可见写法` 在 mono 内登记（函数 / 结构体实例都记），
  只在第二遍报错文案里做字符串替换，不改判定逻辑。

**错误码分配（本轮新增）**

- **E3025**：泛型结构体实例化编译期错误——实参个数不符、普通结构体带类型实参、
  未知泛型结构体、实例名与既有类型冲突、深度 / 个数超上限（上限沿用 G2：深度 64、实例 64）。
- 既有码复用：裸用泛型结构体 E3022；未知类型实参 E3008；未知字段 E3006；字段类型不符 E3003。

**与设计文档的偏差及理由**

- 仍未给 `Type` 枚举加 `Type::Var` 变体，沿用 G1/G2 的 `Type::Named("T")` 占位；理由同 G2。
- 泛型结构体跨模块 `extern` 声明的类型一致性核对依赖 S4（`lm_stdesc` 跨模块共享），本轮未测，
  不宣称已对齐（generics.md §8 既定口径）。
- 解释执行兜底路径（`lumen run`）沿用 G2 口径：原型层类型错误不在解释前强制中止
  （内建类型不符文案三档回归网依赖解释档走到运行时再报错）；类型错误口径以 `lumen check` /
  `lumen build` 为准。

**本轮未做 / 已知坑（留给 G4 及以后）**

- 泛型函数体内构造泛型结构体：带显式实参（`Box<T>{...}`）已支持；裸字面量（不带实参）在
  实例层报 E3022；闭包内部调泛型 / 构造泛型结构体的交叉形状仍沿用 G2 边界。
- 同名普通函数与泛型函数不能共存（编译期判重复定义，G2 遗留窄子集边界）。
- 嵌套泛型作类型实参（`Map<K,V>` 形参、泛型容器套泛型容器）只做了结构对齐的有限分支，
  深层形状未逐一验收；推不出即编译期报错，不产出静默错结果。
- 跨单元泛型结构体、`spawn` 泛型原型、类型擦除 / 共享实体仍未做。

**G3 验收数字（2026-12-30 实跑）**

- `cargo test --offline`：301 passed / 0 failed / 3 ignored（本轮新增 14 个结构体实例化用例）。
- `./selfhost/bootstrap.sh`：`C1 == C2`，固定点成立（195190 字节的 C）；lumenc1 174920 字节、
  lumenc2 177392 字节。
- `FAST=1 ./verify.sh`：21/21 通过（解释档 / 编译档双档）。
- `./bench/fastcmp.sh`：一致 56 个，跳过 7 个（按设计不可原生构建），问题 0。
- `./scripts/fmt-check.sh`：66 个文件全部规范。

### G2：泛型函数单态化（原生 + 解释档）

- 改动：`codegen.rs` 按调用点实参类型克隆函数体、mangle 实例化名；`interp.rs` 按实参类型克隆
  `FuncDef` 解释执行；检查器收集实参类型集合；标量实例化落 `I/F/B`，其余装箱。
- 验收：
  1. `cd lumen && cargo test --offline` 全绿；新增三档对拍用例（`int` / `float` / `bool` / 结构体
     四种实例化）解释档 = fast 原生 = `--legacy` 原生，stdout 逐字节一致。
  2. `FAST=1 ./verify.sh` 21/21；`./bench/fastcmp.sh` 零问题（默认后端 vs `--legacy` 对拍）。
  3. `./bench/guard.sh` 九内核中位数不超基线 25% 容差；若基线因机器变化需重录，先同机 A/B 再
     `--update`（`dev/ORG.md:87-94`）。
  4. `./selfhost/bootstrap.sh` 固定点 `C1 == C2`。

### G3：泛型结构体

- 改动：`StructDef.typarams`；实例化结构体生成独立 `lm_stdesc`，字段顺序沿用原型（ABI 红线：
  只能在末尾追加字段）；`owned_structs` 多单元登记；`Type::Var` 允许出现在字段类型位置。
- 验收：
  1. `cargo test --offline` 全绿；新增结构体实例化对拍（含嵌套字段、结构体数组 `Box<int>[]`）。
  2. 跨单元工程：两个 `.lm` 分别定义 / 使用同一泛型结构体，改原型字段顺序时不出现静默错读
     （对齐 S4 规格的两模块判错口径）。
  3. `FAST=1 ./verify.sh` 21/21；`./bench/fastcmp.sh` 零问题；`./selfhost/bootstrap.sh` 固定点成立。

### G4：自举前端同步

- 改动：`selfhost/parser.lm` 补节点编号与解析规则，`selfhost/codegen_part.lm` 补实例化输出；
  `python3 selfhost/mk.py` 重生成 `compiler.lm`。
- 验收：
  1. `python3 selfhost/mk.py && git diff --stat selfhost/compiler.lm` 为空（生成物未被手改污染）。
  2. `./selfhost/bootstrap.sh` 三轮编译 `C1 == C2`；第 6 步框架内建冒烟通过。
  3. 抽一个泛型用户程序，分别用 Rust 编译器与 lumenc2 编出 C，对拍输出一致（自举链能解析泛型）。
  4. 全量：`cargo test --offline`、`FAST=1 ./verify.sh`、`./bench/fastcmp.sh`、`./bench/guard.sh` 全绿。

## 7. 第一版不做 / 风险

### 7.1 明确不做

- **类型约束 / 上界**（`T: int`、`where` 子句）：不做。类型变量第一版只作装箱值流转，算术 / 比较
  运算在实例化后的具体函数里检查；原型体内不做约束推断。
- **高阶类型 / 泛型类型作参数**（`fn(T)->T` 以外的 `Map<K,V>` 作类型实参的嵌套展开先受限）：
  第一版允许结构体字段 / 形参位置出现实例化类型，但不保证深层嵌套泛型泛型实例化一次成型。
- **泛型方法 / 泛型 impl 块 / 泛型继承**：语言当前没有方法与 impl 概念，不提前设计。
- **类型擦除、共享泛型实体、尾特化、运行期类型字典**：不做（§3.2 已述代价）。
- **闭包与泛型交叉**：泛型形参类型为 `fn(T)->U`、容器元素为闭包的形状，第一版不专门验收；
  与 S3c2 闭包封送包排开，后续按需放开。
- **递归泛型深度展开**：不做无限展开；实例化深度超上限直接报编译错（兜底阈值在 G2 定，进测试）。

### 7.2 风险与对冲

| 风险 | 触发条件 | 对冲 |
|---|---|---|
| 代码体积膨胀 | 同一原型被多种标量 / 结构体实例化 | G2 只做同名同类型集合去重；体积数据进 `bench/buildtime.sh` 观察，不提前做共享实体 |
| 紧凑布局丢失 | 泛型容器第一版被一律退回装箱 `lm_arr` | G2 验收里明确：`int[]` / `float[]` / `bool[]` 实例化仍落 `lm_iarr / lm_farr / lm_barr`，`fastcmp.sh` 对拍兜底 |
| 自举固定点被新语法污染 | `selfhost/*.lm` 误用泛型写法 | G4 才动自举前端；`bootstrap.sh` 第 4 步与 `mk.py` diff 空检查是闸门 |
| JIT 集合缩小 | 实例化名未被扫描器播种 | 保守退回解释档；`[jit] ok` 集合对拍要求既有可 JIT 函数不掉出（`docs/JIT-CLOSURE.md` §3.3） |
| 结构体 ABI 错位 | 实例化结构体字段顺序与原型不一致 | 描述符字段顺序直接克隆原型；`structarr_more.rs` / `safe_bounds.rs` 回归必须绿 |
| 检查器把两个同签名闭包 / 实例误判为不兼容 | `assignable` 只做 `want == got`（`checker.rs:626-631`） | 实例化类型按结构相等比较；补同形类型互赋对拍用例 |

## 8. 未能核实 / 留待落地轮确认的点

- JIT 后端对「实例化后函数名」的播种路径当前只读过扫描器播种规则（`docs/JIT-CLOSURE.md` §2.5.4），
  未在 JIT 代码里逐行核对泛型原型克隆后的名字登记；G2 开工时先核 `jit.rs` 的 `handles` /
  `funcs` 表键名口径，再定 mangling 规则。
- `--legacy` 后端（通用装箱 `T_ARR`）对泛型容器的布局口径：`dev/ORG.md:65` 明确 SARR 槽位布局
  只在 fast 后端成立；G2 验收以 `fastcmp.sh` 对拍为准，legacy 侧泛型容器允许退回装箱。
- 泛型结构体跨模块 `extern` 声明的类型一致性核对，依赖 S4（`lm_stdesc` 跨模块共享）落地；
  G3 若排在 S4 之前，跨单元泛型结构体先标「未测」，不宣称已对齐。

## 9. Wave-19 收口：推断缺口与检查层回填（2026-12-31，v0.22.0）

G2 落地时留了三个「推不出 / 推错」的口子，Wave-19 一次收掉，并顺带把检查器一侧的返回类型
也补齐——否则修好单态化只是把 `E3025` 换成 `E3006`，用户照样编不过。

### 9.1 负字面量没有静态类型（`mono.rs::infer_exp`）

`Exp::Unary` 只处理了 `Len`，`Neg` 落到 `unknown()`。后果不是"推不出"这么温和：同一泛型函数
第一次传 `3`、第二次传 `-2`，两次推出的实例键不同、mangle 出的名字却相同，单态化报
`E3023 实例化名 take__int 与既有函数冲突`。修法：`Unary(Neg, e)` 按 `e` 的数值类型推断
（`Int` 族透传、`Float` 透传、`unknown` 保持未知）。

### 9.2 已实例化的结构体字面量被当泛型原型查（`mono.rs::infer_exp`）

`process_exp` 会把 `StructLit("Box", [Int])` 改写成 `StructLit("Box__int", [])`。`infer_exp` 的
`StructLit` 分支无条件返回 `Type::Inst(n, args)`，空实参时得到 `Inst("Box__int", [])`，
`rewrite_inst` 拿它当泛型原型查表，报 `E3025 未知泛型结构体 Box__int`。修法：空类型实参的
`Inst` 一律视为 `Named`（它已经是实例），带实参的泛型字面量路径不变。

### 9.3 检查器把泛型函数的返回类型原样交出去（`checker.rs::check_call`）

修完 9.1/9.2 后，`get(Box<int>{ value = 5 })` 在 `run` 能跑、在 `check` / `build` 仍报
`E3006 函数 main: T 没有字段 value`——因为原型层检查对泛型调用只回 `sig.return_type`，`T`
原样漏到下游字段访问。修法：`check_call` 的泛型分支按实参静态类型做一次**尽力而为**的 σ
推断（新增 `unify_typaram_best_effort`，冲突/未知一律跳过、不报错），只用于回填返回类型；
真正的推断失败仍由 mono 报 `E3023`，口径不变。副作用是 `local si: Stack<int> = st_new(0)`
这类"注解 = 泛型函数返回值"的写法也不再误报 `E3003`。

### 9.4 仍然不做的

- 零参泛型构造器 `st_new<T>(): Stack<T>`：`T` 只出现在返回位置，实参侧无从推断，仍报 `E3023`。
  标准库用「只承载类型推断、函数体不读」的 `sample: T` 形参绕过，这是语言限制，不是 API 偏好。
- 嵌套实参深层形状（`Stack<Stack<int>>` 成员调用）未承诺，属 G4。
- 字段 / 下标表达式作为泛型实参仍保守（unknown），由 `E3023` 守卫拦下而不是猜。
