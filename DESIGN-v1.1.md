# Lumen 语言详细设计方案

> 版本 v1.1（语法精简版） · 状态：实现中 · 本文档为语言的权威设计说明
> v1.1 变更：数组字面量改用 `[…]`、构造式自带类型参数、删除类型别名、删除多重赋值、`for` 去掉类型标注、语句以 `;` 分隔。语法细节见《Lumen 语法规格 v1.1》。
> 语法速查另见 `docs/SPEC.md`；实现进度见文末路线图。

---

## 0. 摘要

**Lumen** 是一门：

- **语法类似 Lua**（`local` / `function…end` / `if…then…end` / `for…do…end`，`--` 注释，`..` 连接字符串）；
- **静态类型**的**编译型**语言（编译为 C，再经系统 C 编译器产出原生可执行文件，高性能）；
- **天生支持多线程并行计算**（`spawn` / `future` / `chan` / `shared` / `parfor`，默认无数据竞争）；
- **可调用外部库**（`extern fn`，C ABI 直连）；
- **可自举**（编译器先用 Rust 实现，再用 Lumen 自身重写，后者能编译自身）；
- 并内置**即时解释器**（`lumen run` 秒级启动，用于快速试验；`lumen build` 出高性能原生程序）。

文件扩展名 `.lm`，编译器命令 `lumen`。

---

## 1. 设计目标与非目标

### 1.1 目标

| # | 目标 | 手段 |
|---|---|---|
| G1 | Lua 一样的轻盈语法 | 保留 Lua 的块结构语句、`local`、`and/or/not`、`..`、`#` |
| G2 | 编译型 + 静态类型 | 全量类型检查 → C 代码 → 原生机器码 |
| G3 | 高性能并行 | 一等公民的线程原语 + `parfor` 数据并行 + 原子单元 |
| G4 | 默认无数据竞争 | 线程间**默认隔离**（参数深拷贝），共享必须经 `chan`/`future`/`shared` 显式表达 |
| G5 | 直接调用 C 生态 | `extern fn ["dll"]` + 自动链接 |
| G6 | 自举 | Rust 引导编译器 → Lumen 编译器（lumen1）→ lumen1 编译自身（lumen2） |
| G7 | 快速试验 | 内置树遍历解释器，`lumen run` 无需 C 工具链、毫秒级启动 |
| G8 | 可移植 | 后端为 C11；Windows（MSVC）优先，兼容 gcc/clang |

### 1.2 非目标（v1 明确不做）

- **GC / RAII 析构**：进程退出统一回收；适合工具型、短生命周期程序。
- **闭包 / 匿名函数 / 嵌套函数**：函数仅限顶层（`spawn`、`parfor` 因此可静态提取）。
- **泛型函数 / 模板**：仅内置的 `T[]`、`map[K,V]`、`chan[T]`、`future[T]`、`shared[T]` 这类**具体化类型**。
- **多返回值**：`return` 只返回 0 或 1 个值；需要多结果请用结构体。
- **类 / 继承 / 方法表**：用结构体 + 顶层函数代替。
- **`nil` 与可空类型**：变量总是有值（零值初始化）。
- **异常机制**：错误 = 打印诊断 + 非零退出（`error()`、运行时检查）。
- **类型别名**：v1.1 起删除，`type` 只用于定义结构体。

---

## 2. 语言一览（示例）

> v1.1 起：语句以 `;` 分隔（块尾可省），数组写作 `[…]`，`chan`/`shared` 构造自带类型参数，`for` 不带类型标注。

### 2.1 Hello 与类型

```lumen
-- comment
local x: int = 42;
local s = "hi" .. "!";          -- 推断 string
local arr: int[] = [1, 2, 3];
local m: map[string, int] = { a = 1, b = 2 };

function add(a: int, b: int): int
  return a + b
end

function main(): int
  print(add(x, 1));             -- 43
  print(#arr, m["a"], s);       -- 3  1  hi!
  for i = 0, #arr - 1 do        -- 数组 0 基：上界是 #arr - 1
    print(arr[i])
  end
  return 0
end
```

### 2.2 调用外部库（FFI）

```lumen
extern fn puts(s: string): int
extern "user32.dll" fn MessageBoxA(hwnd: *void, text: string, caption: string, flags: int): int

function main(): int
  puts("hello from libc");
  local hwnd: *void;            -- 零值 = NULL
  MessageBoxA(hwnd, "你好", "Lumen", 0);
  return 0
end
```

```powershell
lumen build app.lm -o app.exe --link user32.lib   # dll 声明会自动加链接
lumen run app.lm                                  # 解释模式同样可跑（extern 走动态加载）
```

### 2.3 天生并行：并行求和

```lumen
function sum_chunk(data: int[], lo: int, hi: int): int
  local acc: int = 0;
  for i = lo, hi do
    acc = acc + data[i]
  end
  return acc
end

function main(): int
  local n: int = 1000000;
  local data: int[] = [];
  for i = 0, n - 1 do
    push(data, i)
  end

  -- 方式一：parfor + 原子单元（循环体只读外部变量）
  local total = shared[int](0);
  parfor i = 0, n - 1 do
    total.fetch_add(data[i])
  end
  print(total.load());

  -- 方式二：future 分块归约
  local chunk: int = n / 4;
  local f0: future[int] = spawn sum_chunk(data, 0, chunk - 1);
  local f1: future[int] = spawn sum_chunk(data, chunk, 2 * chunk - 1);
  local f2: future[int] = spawn sum_chunk(data, 2 * chunk, 3 * chunk - 1);
  local f3: future[int] = spawn sum_chunk(data, 3 * chunk, n - 1);
  local r: int = f0.get() + f1.get() + f2.get() + f3.get();
  print(r);
  return 0
end
```

### 2.4 生产者 / 消费者（channel）

```lumen
function producer(ch: chan[int], n: int)
  for i = 1, n do
    ch.send(i * i)
  end
  ch.close()
end

function main(): int
  local ch = chan[int](64);              -- 有界；chan[int](0) 无界
  local f: future[void] = spawn producer(ch, 100);
  local sum: int = 0;
  while not ch.is_closed() or ch.len() > 0 do
    local v: int = ch.recv();
    if ch.is_closed() and ch.len() == 0 then
      break
    end;
    sum = sum + v
  end
  f.get();
  print(sum);
  return 0
end
```

---

## 3. 词法结构

- **编码**：UTF-8 源文件；标识符为 `[A-Za-z_][A-Za-z0-9_]*`（ASCII）。
- **注释**：行注释 `-- …` 至行尾；块注释 `--[[ … ]]`（不嵌套）。
- **整数字面量**：`123`、`0x1A`（类型 `int`，64 位）。
- **浮点字面量**：`1.5`、`1e10`、`2.5e-3`（类型 `float`，64 位）；小数点后必须有数字，`1.` 非法。
- **字符串字面量**：`"…"` 或 `'…'`；转义 `\n \t \r \\ \" \' \0`；按字节存储，内容即 UTF-8 文本；不允许跨行。
- **关键字**（保留）：

  `local function end if then elseif else while do for in parfor spawn
   return break continue extern type struct true false and or not
   void int float bool string map chan future shared fn`

  （`map` / `chan` / `future` / `shared` 为类型名；`chan` / `shared` 另兼构造表达式前缀；`fn` 出现在 `extern … fn` 声明头与类型位置 `fn(...)->…`。）
- **符号**：`( ) { } [ ] , ; : . .. -> # = == != ~= < <= > >= + - * / %`，最长匹配（`->` 先于 `..`，`..` 先于 `.`）。

### 3.1 换行与语句终止（v1.1 重写）

> **换行符与空格等价，一律作为空白丢弃，不参与任何语法判定。**

因此：

1. **语句之间必须用 `;` 分隔**；块的最后一条语句可省略 `;`。语言**不做**自动分号插入。
2. 表达式、参数表、字段表、数组元素可任意跨行。
3. 语句总原则：所有并列关系都由显式分隔符表达——语句用 `;`，列表用 `,`，块用 `end` 收尾。
4. 空语句不合法：`;;`、块首 `;`、块中 `; ;` 均报错。

---

## 4. 语法（核心文法，EBNF）

```ebnf
program     = { item } ;
item        = funcdef | externdef | typedef ;

funcdef     = "function" NAME "(" [ params ] ")" [ ":" type ] block "end" ;
params      = param { "," param } [ "," ] ;
param       = NAME ":" type ;
externdef   = "extern" [ STR ] "fn" NAME "(" [ params ] ")" [ ":" type ] ;
typedef     = "type" NAME "=" "struct" [ field { "," field } [ "," ] ] "end" ;
field       = NAME ":" type ;

block       = [ statlist ] ;
statlist    = stat { ";" stat } [ ";" ] ;
stat        = "local" bind { "," bind } [ "=" exp { "," exp } ]
            | lvalue "=" exp                            (* 单一目标，v1.1 取消多重赋值 *)
            | "if" exp "then" block { "elseif" exp "then" block } [ "else" block ] "end"
            | "while" exp "do" block "end"
            | "for" NAME "=" exp "," exp [ "," exp ] "do" block "end"
            | "for" NAME { "," NAME } "in" exp "do" block "end"
            | "parfor" NAME "=" exp "," exp [ "," exp ] "do" block "end"
            | "return" [ exp ] | "break" | "continue"
            | callstat ;                                (* 表达式语句仅允许调用 *)

bind        = NAME [ ":" type ] ;
lvalue      = NAME { "[" exp "]" | "." NAME } ;
callstat    = postfix "(" [ args ] ")" ;

type        = base { "[" "]" } ;                        (* 后缀数组 *)
base        = "int" | "float" | "bool" | "string" | "void"
            | "*" ( "void" | NAME )                     (* 不透明指针（前缀） *)
            | "map" "[" type "," type "]"
            | "chan" "[" type "]" | "future" "[" type "]" | "shared" "[" type "]"
            | "fn" "(" [ typelist ] ")" [ "->" type ]
            | NAME ;                                    (* 结构体名 *)
typelist    = type { "," type } [ "," ] ;

exp         = orexp ;
orexp       = andexp { "or" andexp } ;
andexp      = cmpexp { "and" cmpexp } ;
cmpexp      = catexp { ("=="|"!="|"~="|"<"|"<="|">"|">=") catexp } ;
catexp      = addexp [ ".." catexp ] ;                  (* 右结合 *)
addexp      = mulexp { ("+"|"-") mulexp } ;
mulexp      = unary { ("*"|"/"|"%") unary } ;
unary       = ("not"|"-"|"#") unary | postfix ;
postfix     = primary { "(" [ args ] ")" | "[" exp "]" | "." NAME } ;
primary     = INT | FLOAT | STR | "true" | "false" | NAME | "(" exp ")"
            | arraylit | maplit | structlit
            | "spawn" NAME "(" [ args ] ")"
            | "chan" "[" type "]" "(" exp ")"
            | "shared" "[" type "]" "(" exp ")" ;

arraylit    = "[" [ exp { "," exp } [ "," ] ] "]" ;
maplit      = "{" [ entry { "," entry } [ "," ] ] "}" ;
entry       = NAME "=" exp | "[" exp "]" "=" exp ;
structlit   = NAME "{" [ NAME "=" exp { "," NAME "=" exp } [ "," ] ] "}" ;
args        = exp { "," exp } [ "," ] ;
```

---

## 5. 类型系统

### 5.1 类型一览

| 类别 | 类型 | 说明 |
|---|---|---|
| 原语 | `int` | 64 位有符号整数 |
| | `float` | IEEE-754 双精度 |
| | `bool` | `true` / `false` |
| | `string` | 不可变字节串，NUL 结尾，共享存储 |
| | `void` | 仅作返回类型 |
| 复合 | `T[]` | 动态数组，**引用类型** |
| | `map[K,V]` | 哈希表，`K ∈ {int,float,bool,string}`，**引用类型** |
| | 结构体名 | `type P = struct … end`，**值类型**（赋值深拷贝字段） |
| | `fn(T1,…)->R` | 函数指针（仅顶层函数可取值），无闭包；不可作数组元素或映射值 |
| 并发 | `chan[T]` | 多生产者多消费者通道，**共享句柄** |
| | `future[T]` | 一次性结果槽，**共享句柄** |
| | `shared[T]` | 原子共享单元，`T ∈ {int, bool}`，**共享句柄** |
| FFI | `*T` | 不透明指针，仅 `*void` 与 `*结构体名`，无解引用、无运算 |

### 5.2 类型规则

- **隐式转换仅一条**：`int → float`（赋值、实参、算术混合、按期望类型提升字面量）。其余一律精确匹配。
- **字面量类型**：无小数点/指数 → `int`；否则 `float`。期望类型为 `float` 时整数字面量直接按 `float` 解释。
- **类型推断**：局部变量可从初始化表达式推断；无初始化则必须写注解；空 `[]` / `{}` 的元素类型必须由注解或期望类型决定。
- **期望类型传播**（双向检查）：注解、赋值目标、实参、`return`、数组/映射字面量元素，均作为期望类型向下传播。（`chan`/`shared` 构造式自带类型参数，不再依赖期望类型。）
- **函数类型**：`fn(int, bool) -> string`；参数必须写类型；返回类型缺省为 `void`。
- **main 签名**：`main()`、`main(): int/void`、`main(args: string[]): int/void` 三者之一。

### 5.3 值语义 vs 引用语义（关键设计）

| 操作 | 语义 |
|---|---|
| `int/float/bool` 赋值 | 拷贝 |
| `string` 赋值 | 共享不可变存储（观察上等价于拷贝） |
| **结构体**赋值、传参、返回 | **按字段深拷贝**（其中数组/映射字段拷贝的是**指针**，缓冲区共享） |
| **数组 / 映射**赋值、传参、返回 | **引用（共享同一缓冲）** —— 同 Lua table |
| `chan/future/shared` | 共享句柄；跨线程传递即共享 |

> 该表同时适用于**线程边界**（见 §10）与**普通求值**，是全语言一致的内存模型基础。

---

## 6. 程序结构与作用域

- 顶层仅三类项：`function`、`extern`、`type … struct`；**没有全局变量**（线程共享面被结构性消除）。
- **多文件**：`lumen build a.lm b.lm -o out.exe` —— 各文件独立解析，全局命名空间合并，无 `import`。
- **作用域**：词法块作用域，允许内层**遮蔽**外层同名变量。
- **入口**：`main` 至多一个；`build` 强制存在，`check`/解释器不强制。
- 实现注记：检查器把每个绑定重命名为 `name#slot`（函数内槽位号），解释器按槽位分配栈帧，后端据此生成唯一 C 标识符 `_name_slot`。

---

## 7. 表达式

### 7.1 运算符优先级（自低到高）

| 级 | 运算符 | 结合性 | 类型要求 |
|---|---|---|---|
| 1 | `or` | 左 | `bool × bool → bool`（短路） |
| 2 | `and` | 左 | `bool × bool → bool`（短路） |
| 3 | `== != ~= < <= > >=` | 左 | 数值/字符串（`==` 另允许 bool/ptr）→ `bool` |
| 4 | `..` | **右** | 任意原语自动转字符串 → `string` |
| 5 | `+ -` | 左 | 数值；同为 `int` → `int`，否则 `float` |
| 6 | `* / %` | 左 | 同上；`int` 的 `/` `%` 为截断除/余（零除运行时错误） |
| 7 | `unary not - #` | 右 | `not: bool`；`-: 数值`；`#: string/array/map → int` |

`~=` 与 `!=` 等价。字符串比较按字节字典序（`strcmp`）。

### 7.2 字面量构造

```lumen
[1, 2, 3]                    -- int[]（元素可统一提升为 float）
[]                           -- 空数组：元素类型由期望类型决定
{ a = 1 }                    -- map[string, V]：名字键简写
{ ["x"] = 1 }                -- map[K,V]：任意表达式键
{}                           -- 空映射：键值类型由期望类型决定
Point { x = 1, y = 2 }       -- 结构体（缺省字段自动补零值）
Point {}                     -- 空结构体字面量
```

### 7.3 索引与字段

- `arr[i]`：**0 基**下标，`i: int`，越界**运行时错误**；可读可写。遍历请写 `for i = 0, #arr - 1`（v1.1 修正：原文 §2.1 示例误用了 Lua 的 1 基惯例）。
- `m[k]`：键类型须匹配 `K`；读缺失键返回 `V` 的**零值**；可读可写。
- `s[i]`：返回第 `i` 字节码值 `int`（越界错误）；**字符串不可写**。
- `p.f`：结构体字段读写；字段在 C 后端映射为 `f_<name>`。

---

## 8. 语句

| 语句 | 说明 |
|---|---|
| `local a: T = e` / `local a = e` / `local a: T` | 声明；无初始化用**零值**（`0 / 0.0 / false / "" / 空数组 / 空映射 / NULL`） |
| `local a, b = 1, 2` | 多声明（全部 RHS 先求值）；绑定数须与初值数相等 |
| `a = e` / `arr[i] = e` / `p.f = e` | 单目标赋值（v1.1 取消多重赋值；交换变量需临时变量） |
| `if / elseif / else / end` | 条件必须 `bool`（无真值转换） |
| `while … do … end` | 条件必须 `bool` |
| `for i = a, b [, step] do` | **闭区间** `[a,b]`（Lua 语义），`step` 缺省 1，step=0 运行时错误；`continue` 正确跳到步进 |
| `for v in arr do` / `for k, v in m do` | 遍历（数组按快照长度；映射按槽位） |
| `parfor i = a, b [, step] do` | **并行循环**，见 §10.4 |
| `return [e]` | 0 或 1 个值；缺省返回路径由后端补零值 |
| `break` / `continue` | 仅循环内；`parfor` 内允许 `continue`、禁止 `break` |
| `f(args)` / `x.m(args)` | 表达式语句：仅允许调用（结果可丢弃） |

> 语句之间以 `;` 分隔，块尾可省（§3.1）。

---

## 9. 内存模型

- **无 GC、无析构**：`malloc` 分配，进程退出统一回收；字符串与数组按需扩容。
- **零值初始化**：任何未显式初始化的绑定都有确定零值（结构体的数组字段零值 = 空数组堆对象，不会出现悬空 `NULL` 数组）。
- **字符串不可变**：`..`、`substr` 等均产生新串；可安全跨线程共享。
- **数组/映射为引用类型**：`local b = a;` 后 `push(b, x)` 对 `a` 可见（与 Lua table 一致）。
- **结构体为值类型**：`local q = p;` 后 `q.x = 1` 不影响 `p`；但 `p.arr` 与 `q.arr` 指向同一缓冲（见 §5.3）。
- **边界与错误**：数组读写、`char_at` 越界，整数除/模零除，`ord("")` 等 → 打印 `lumen runtime error: …` 到 stderr 并 `exit(1)`。

---

## 10. 并发与并行（原生多线程）

### 10.1 设计原则

1. **默认隔离（isolation by default）**：`spawn` 的实参、`chan.send` 的值在跨线程时**深拷贝**（`string` 因不可变而共享；`chan/future/shared` 句柄本身共享）。由此：**不加同步原语就不会出现数据竞争**。
2. **共享必须显式**：唯一的跨线程共享对象是 `chan[T]`、`future[T]`、`shared[T]`；三者内部自带同步。
3. **没有全局变量**：语言没有可变全局状态，消除了最大的竞争面。
4. **数据并行一等公民**：`parfor` + `shared`/`future` 覆盖常见并行计算模式。
5. **实现于两个后端语义一致**：C 后端用 OS 线程；解释器用宿主线程（Rust `std::thread`），同步原语一一对应。

### 10.2 `spawn` 与 `future[T]`

```lumen
local f: future[int] = spawn worker(data, 42);   -- 立即返回句柄
local r: int = f.get();                          -- 阻塞取结果；可多次 get（幂等）
```

- 语法：`spawn` 后**必须是顶层函数的直接调用** `NAME(args)`（无闭包，故可静态提取；检查器强制）。
- 求值：在**当前线程**求值实参 → 对实参按 §5.3 规则**深拷贝** → 新建 OS 线程执行函数。
- 返回：`future[T]`。函数返回值**移动**进入 future（线程已结束，无需拷贝）；`void` 函数得到 `future[void]`。
- `f.get()`：阻塞至完成并返回 `T`；重复调用返回同一结果。
- 线程创建失败等系统错误 → 运行时错误退出。
- 类型 `future[T]` 是不透明内建类型，仅支持 `.get()`。

### 10.3 `chan[T]` 通道

```lumen
local ch = chan[int](64);    -- 有界容量 64；chan[int](0) = 无界
-- 元素类型由构造式自带，不再依赖期望类型
```

| 成员 | 语义 |
|---|---|
| `ch.send(v)` | 入队（`v` 按 §5.3 深拷贝）。有界且满 → **阻塞** |
| `ch.recv()` | 出队并**移动**给接收方；空且未关闭 → **阻塞**；空且已关闭 → 返回 `T` 零值 |
| `ch.close()` | 关闭（幂等）。之后 `send` → 运行时错误 |
| `ch.is_closed(): bool` | 是否已关闭 |
| `ch.len(): int` | 当前排队数（近似值，仅用于调度判断） |

- 实现：MPMC，互斥量 + 两个条件变量（空/满）+ 环形缓冲；容量 0 为无界（动态扩容）。
- **关闭协议**（推荐模式，见 §2.4）：生产者发完后 `close()`；消费者以 `is_closed()` + `len()` 组合判断终止，避免"关后 recv 拿到零值"的歧义。
- 传递规则：`send` 深拷贝入队；`recv` 直接移交队列内对象（不再拷贝）。

### 10.4 `shared[T]` 原子单元

```lumen
local acc = shared[int](0);            -- 类型随构造式给出
acc.load(): T                          -- 读
acc.store(v): void                     -- 写
acc.fetch_add(d: int): int             -- 仅 shared[int]；返回旧值
acc.compare_exchange(old, new): bool   -- CAS；成功返回 true
```

- `T ∈ {int, bool}`（v1）。全部操作为 **seq_cst** 内存序（正确性优先，后续可加宽松变体）。
- C 后端：C11 `<stdatomic.h>`；解释器：`Arc<AtomicI64/AtomicBool>`。
- 典型用途：`parfor` 累加、计数器、无锁标志。

### 10.5 `parfor` 并行循环

```lumen
parfor i = 0, n - 1 do
  …                                 -- 在 worker 线程池上分块执行
end
```

**语义**

1. 运行时将迭代空间按 `cpu_count()` 分块（可配置 `LUMEN_THREADS` 环境变量覆盖），每块一个任务投入**工作线程池**，全部完成后 `parfor` 返回。
2. 循环变量 `i` 为每迭代私有；`continue` 合法（跳过本迭代），**`break` 非法**（检查器报错），`return` 非法。
3. **快照规则**：进入 `parfor` 时对外部变量求值一次；循环体对捕获变量**只读**。
4. **静态限制（检查器强制）**，违者编译错误：
   - 循环体内**禁止对任何外部变量赋值**（含 `arr[i] = …`、`p.f = …` 等一切以捕获变量为根的写）；
   - 禁止对外部数组/映射调用 `push` 等变更函数；
   - 禁止在体内 `spawn` 之外再依赖被写的外部状态（同上两条覆盖）。
5. **读共享安全**：循环体可读取外部数组/映射/结构体（大数组免拷贝）；**在 `parfor` 执行期间从其它线程修改这些数据属未定义行为**（文档约定，实现不检测）。
6. 累加结果的合法途径：`shared[T]` 原子操作，或 §2.3 的 future 分块归约。

**实现**：后端为每个 `parfor` 点合成一个静态 worker 函数与上下文结构体（按值捕获外部标量），按块调用；解释器用线程池 + 每块闭包等价物（槽位数组快照）。

### 10.6 同步与 happens-before

以下操作建立跨线程的 happens-before（从而保证可见性）：

| 操作 | 建立顺序的方式 |
|---|---|
| `f.get()` 返回 | 线程结束 → 结果发布 → `get` 读取 |
| `ch.send` ↔ `ch.recv` | 通道内部互斥量/条件变量 |
| `ch.close` ↔ 之后的 `recv/is_closed` | 同上 |
| `shared.*` 各操作 | seq_cst 原子操作 |
| `parfor` 结束 | 任务完成栅栏：之后读取 `shared`/外部状态可见 |

除此之外的跨线程访问（例如两线程直接写同一数组而不用上述原语）= **数据竞争 → 未定义行为**。v1 不做检测，靠 §10.1 的默认隔离 + §10.5 的静态限制把常见错误挡在编译期。

### 10.7 线程 API 总表

| 分类 | 名称 |
|---|---|
| 关键字 | `spawn` `parfor` |
| 类型 | `chan[T]` `future[T]` `shared[T]` |
| 构造 | `chan[T](cap)` `shared[T](init)`（类型随构造式给出）；`future` 仅来自 `spawn` |
| 成员方法 | `future.get`；`chan.send/recv/close/is_closed/len`；`shared.load/store/fetch_add/compare_exchange` |
| 内建函数 | `cpu_count(): int`（硬件并发度） |
| 环境变量 | `LUMEN_THREADS`：`parfor` 线程数覆盖 |

**方法调用语法说明**：`x.m(args)` 中若 `x` 的类型是 `future/chan/shared` 且 `m` 是上表成员，检查器将其解释为内建方法（语言本身仍无用户自定义方法）。

### 10.8 并发示例：并行矩阵行和

```lumen
function row_sum(m: float[], cols: int, r: int): float
  local s: float = 0.0;
  for c = 0, cols - 1 do
    s = s + m[r * cols + c]
  end
  return s
end

function main(): int
  local rows: int = 1000;
  local cols: int = 1000;
  local m: float[] = [];
  for i = 0, rows * cols - 1 do
    push(m, 1.0)
  end
  -- out 是外部数组：parfor 内禁止写 out[r]！改用 future 收集：
  local futures: future[float][] = [];
  for r = 0, rows - 1 do
    push(futures, spawn row_sum(m, cols, r))
  end
  local total: float = 0.0;
  for r = 0, rows - 1 do
    total = total + futures[r].get()
  end
  print(total);
  return 0
end
```

> 注意：上例展示了一个真实约束——`parfor` 体内不能写外部 `out`，因此用 `future[]` 收集；这也说明 v1 有意引导"消息/原子"式并行风格。`future[]` 数组本身是引用类型，`push` 发生在主线程，安全。

---

## 11. 标准内建函数总表

### 11.1 基础

| 函数 | 签名 | 说明 |
|---|---|---|
| `print` | `(原语, …) -> void` | 变参，逐个打印后换行，刷新 stdout |
| `to_string` | `(原语) -> string` | `float` 用 `%.14g` |
| `parse_int` / `parse_float` | `(string) -> int/float` | 整串严格解析，失败返回 0 |
| `len` / `#` | `(string/array/map) -> int` | |
| `push` | `(T[], T) -> void` | 数组追加 |
| `substr` | `(string, int, int) -> string` | `[i,j)` 字节，越界自动钳制 |
| `find` | `(string, string) -> int` | 首现下标，无则 -1 |
| `char_at` | `(string, int) -> int` | 单字节码值（越界错误） |
| `ord` / `chr` | `(string)->int` / `(int)->string` | |
| `error` | `(string) -> void` | stderr 打印并 `exit(1)` |

### 11.2 进程与文件

| 函数 | 签名 | 说明 |
|---|---|---|
| `read_file` / `write_file` | `(string[, string]) -> string/void` | 整文件读写，失败退出 |
| `run` | `(string) -> int` | 经系统 shell 执行，返回退出码 |
| `exec` | `(string) -> string` | 执行并捕获 stdout |
| `get_args` | `() -> string[]` | 命令行参数（不含程序名） |
| `env` | `(string) -> string` | 环境变量，无则 `""` |
| `exit` | `(int) -> void` | 立即退出 |

### 11.3 并发（见 §10.7）

`cpu_count`、`chan`、`shared` 及三类成员方法。

---

## 12. 外部库调用（FFI）

```lumen
extern fn puts(s: string): int                  -- 默认（进程/C 运行时符号）
extern "math.dll" fn myfunc(x: int): int        -- 指定动态库
extern fn qsort(base: *void, n: int, sz: int, cmp: fn(*void, *void) -> int): void
```

**规则（v1 已实现的语义）**

1. 所有 `extern fn` 采用 **C ABI**；参数/返回类型只允许 `int` / `int32` / `int64` / `float` /
   `bool` / `string` / `void`，其余类型（指针、结构体、数组、映射、函数类型）由检查器以 **E3018**
   拒绝——v1 不做布局约定，宁可拒绝也不猜。
   - `int` 在边界上是 64 位（`long long`）；C 原型为 32 位 `int` 时必须写 `int32`，否则负返回值
     会被按 64 位读成大正数。
   - `int32` / `int64` 是**上下文类型名**（不是关键字），**只能出现在 extern 签名里**，用于标注
     C 侧整数宽度；出现在变量声明、结构体字段、普通函数签名等位置一律 **E3019**。调用处的类型
     归一为 `int`，因此不影响任何现有类型规则。
2. **不做编译期链接**：每个 extern 在生成的 C 里有一个 `lm_ext_<name>` 包装函数，内部用声明里的
   签名构造函数指针，运行期 `dlsym` 取地址（按 `声明库名` → `lib<name>.so` → `lib<name>.so.6`
   → `<name>.so` 顺序尝试 `dlopen`；无库名则 `dlopen(NULL)` 查当前进程，覆盖 libc/libm）。
   符号地址按 `(lib, name)` 缓存，循环内不重复解析。
3. **不出现 `void*` 强转调用**：ABI 类型只有 `i64`（int）、`double`（float）、`int`（bool）、
   `const char*`（string），函数指针类型与实参转换都由声明推出，避免签名不匹配的未定义行为。
4. **解释模式**：内置表模拟常用数学函数与 `strlen`/`strdup`；表外的 extern 报错
   `解释器不支持 extern 函数 X`，提示改用 `build`——不编造结果，免得双模式悄悄分叉。
5. `string` 以 NUL 结尾的 `char*` 传入；`strlen("a\0b")` 这类含 NUL 的字符串到 C 侧会被截断。

**已知限制**

| 项 | 现状 |
| --- | --- |
| `*void` / 指针透传 | 未实现（E3018 拒绝） |
| `fn(...)` 作回调传给 C | 未实现（E3018 拒绝） |
| 结构体/数组按值或按指针跨边界 | 未实现 |
| `int` 宽度 | 边界上默认 64 位；32 位原型用 `int32` 标注（已实现），未标注则负返回值会被读成大正数 |
| `bool` | 边界上是 C 的 `int`（0/1），不是 `_Bool` |
| Windows | `dlopen` 系列为 POSIX，Windows 下调用即报错 |
| `--link` 参数、独立 `*_ffi.c` 单元、MSVC `#pragma comment(lib)` | 原设计保留，v1 未实现 |

---

## 13. 编译器架构

```mermaid
flowchart TB
    subgraph 前端（Rust 引导 / Lumen 自举 共用）
        A[".lm 源文件"] --> B[Lexer 词法]
        B --> C[Parser 递归下降 → AST]
        C --> D[Checker 类型检查<br/>作用域重命名 name#slot<br/>填充 Expr.ty]
    end
    D --> E{模式}
    E -->|lumen run 快速试验| F[树遍历解释器<br/>含 extern 动态加载<br/>线程: std::thread]
    E -->|lumen build 高性能| G[C 代码生成器<br/>单文件 main.c + 可选 ffi.c]
    G --> H[C 驱动<br/>MSVC cl / gcc / clang<br/>自动探测 vcvars]
    H --> I[原生可执行文件<br/>链接外部库]
    F --> J[进程内直接执行]
```

### 13.1 前端

- **Lexer**：手写状态机；记录行列号；处理块注释与转义；换行与空格一律作空白跳过。
- **Parser**：递归下降，运算符优先级表驱动（§7.1）；语句以 `;` 分隔。
- **Checker**（单遍，边检查边注解）：
  1. 收集全局名（重复定义、与内建同名均报错）；
  2. 解析签名与结构体字段；
  3. **extern 签名合法性**（§12.1）与 **main 签名**校验；
  4. 逐函数体检查：期望类型传播、`int→float` 兼容、lvalue/控制流/`break` 上下文、`parfor` 只读限制、`spawn` 形式限制；
  5. 每个绑定改写为 `name#slot`，记录帧槽数 `nslots`。

### 13.2 解释器（快速试验）

- 树遍历求值**已检查 AST**；调用栈帧 = `Vec<Value>`（按槽位），控制流用 `Flow::{Normal,Break,Continue,Return}`。
- `Value`：`Int/Float/Bool/Str(Rc)/Arr(Rc<RefCell>)/Map/Struct(值拷贝)/Ptr/Fn/Chan/Future/Shared/Void`，与 §5.3 语义严格一致。
- 内建直接调用 Rust 实现（文件、shell、线程）；`extern` 走 §12.4 动态加载。
- 启动成本：仅词法+语法+检查，**毫秒级**；无 C 工具链依赖 → 试验首选。

### 13.3 C 后端（高性能）

- **产物**：`main.c`（内嵌运行时前奏 + 类型/辅助函数 + 全部函数）与可选 `*_ffi.c`；交给系统 C 编译器 `-O2` 链接。
- **类型映射**：`int→int64_t`、`float→double`、`bool→bool`、`string→char*`、数组/映射→**指针**到生成的结构体（`lm_arr_i*` / `lm_map_s_i*`，符合引用语义）、结构体→按值 `struct lm_st_P`、`chan/future/shared`→运行时对象指针、`fn`→函数指针 typedef。
- **代码生成要点**：
  - 数组/映射字面量用**语句提升**（hoisting）：先建临时对象再逐元素 `push/set`，保证求值顺序；
  - 多声明 RHS 先入临时变量；
  - `for` 用 C `for` 三段式（`continue` 落在步进上）；`int` 除/模经 `lm_idiv/lm_imod` 检零；
  - 结构体字段前缀 `f_`，局部变量 `_name_slot`，函数 `lm_fn_*`，extern 包装 `lm_ext_*`；
  - 零值对数组/映射生成 `*_new()`（不产生悬空空指针）；结构体字面量显式列出全部字段。
- **运行时前奏**（`lm_runtime.c.inc`，两后端语义对齐）：字符串/打印/解析/文件/shell/参数/哈希/越界与除零错误；**并发部分**：线程创建（Win32 `CreateThread` / pthread）、互斥量+条件变量、MPMC 环形通道、future 槽、C11 原子 `shared`、`parfor` 线程池与任务栅栏、按类型的**深拷贝函数**（`lm_arr_i_clone` 等，由代码生成器按用到的类型即时生成）。
- **C 驱动**：`LUMEN_CC` 环境变量 → PATH 中 `gcc`/`clang` → `vswhere` 定位 MSVC（经 `vcvars64.bat` 包装调用 `cl`）；`/std:c11 /O2 /utf-8` 或 `-std=c11 -O2`。

### 13.4 双模式一致性

同一前端、同一语义规范；解释器与 C 后端共享本文档为唯一真源，测试套件对两种模式跑同一批用例（含并发用例）确保行为一致。

---

## 14. 自举（self-hosting）

```mermaid
flowchart LR
    R["Rust 引导编译器<br/>bootstrap/"] -->|"编译 selfhost/*.lm"| L1["lumen1<br/>(Lumen 写的编译器)"]
    L1 -->|"编译同一份 selfhost/*.lm"| L2["lumen2"]
    L1 -.行为等价验证.-> L2
    L2 -.-> L3["lumen3 … 固定点"]
```

- **M1**：Rust 引导编译器完整实现 §13。
- **M2**：用 Lumen 重写编译器（`selfhost/`，分 `lexer.lm / parser.lm / checker.lm / codegen.lm / interp.lm? / main.lm` 多文件合并编译）。自举源码**只使用 Lumen 自身已实现的子集**，且**不使用 `extern`**——文件与子进程全部经内建 `read_file / write_file / run / exec`。
- **M3 验证**：`bootstrap → lumen1 → lumen2`；用 lumen1 与 lumen2 分别编译测试集，产物行为一致；再用 lumen2 编译自身得 lumen3，diff lumen2/lumen3 输出（固定点）。
- 自举编译器的 CLI 与引导版一致（见 §15）；其 `run` 在 v1 采用"编译到临时目录再执行"（自举版不再内嵌解释器，见路线图 M4）。

---

## 15. CLI 设计

```
lumen run   <files…> [-- args…]          # 解释执行（默认，快速试验）
lumen run   --native <files…> [-- args…] # 临时编译为原生程序再执行
lumen build <files…> -o <exe>            # 编译为原生可执行文件（高性能）
              [--link <lib>]…            # 附加链接项（可重复）
              [--emit-c <dir>]           # 保留生成的 C 源
              [-O0|-O1|-O2]              # 优化级别（默认 O2）
              [--cc <cmd>]               # 指定 C 编译器
lumen check <files…>                     # 仅类型检查（不强制 main）
lumen version | help
```

- 环境变量：`LUMEN_CC`（C 编译器）、`LUMEN_THREADS`（`parfor` 并行度）。
- `run` 与 `build` 对并发程序同样有效：解释模式毫秒级试跑小并行任务；`--native`/`build` 获得完整多核性能。

---

## 16. 诊断与错误处理

- **编译期**：`文件:行: 列: error[Exxxx]: 消息`（词法/语法/类型三阶段，首错即停 v1）。
- **运行期**：`lumen runtime error: …` → stderr + `exit(1)`；覆盖越界、零除、文件失败、通道误用、`error()` 显式失败。
- **并发错误**：关闭后 `send`、非 `parfor` 合法性（`break`/外部写）均为**编译期**错误；数据竞争本身不检测（§10.6）。
- **退出码**：成功 0；编译错误 1；运行错误 1；`main` 返回值即进程退出码（截为 8 位）。
- **位置信息**：词法/语法错误带 token 位置；类型错误带**语句级**行列（AST 里 `Block` 用平行数组
  记录每条语句的起始位置，表达式本身不携带位置）。

**错误码总表**

| 码 | 含义 | 码 | 含义 |
| --- | --- | --- | --- |
| E1001 | 字符串未终止 | E2001 | 语法期望不满足 |
| E1002 | 非法转义 | E2002 | 缺少 `;` |
| E1003 | 块注释未终止 | E2003 | 空语句 `;;` |
| E1004 | 非法数字 | E2004 | 块未闭合 |
| E1005 | 非法字符 | E2005 | 表达式语句不是调用 |
| E3001 | 顶层重名 | E2006 | 非法赋值目标 |
| E3002 | 未定义的名字 | E3009 | 条件必须是 bool |
| E3003 | 类型不匹配 | E3010 | 循环外 break/continue |
| E3004 | 实参个数不对 | E3011 | return 与返回类型不符 |
| E3005 | 调用非函数 | E3012 | 变量无标注也无初值 |
| E3006 | 未知字段 | E3013 | spawn 目标不是顶层函数 |
| E3007 | 下标类型不对 | E3014 | 类型没有该方法 |
| E3008 | 未知类型名 | E3015 | 空字面量缺少上下文 |
| E3016 | 同作用域重复声明 | E3017 | parfor 体内改外层变量 |
| E3018 | extern 签名含 FFI 不支持的类型 | | |
| E3019 | int32/int64 出现在 extern 签名之外 | | |

---

## 17. 与 Lua 的差异对照

| 主题 | Lua | Lumen |
|---|---|---|
| 类型 | 动态 | **静态**（编译期检查） |
| 执行 | 解释/JIT | **编译为原生** + 可选解释器 |
| table | 数组+哈希一体 | **`T[]` 与 `map[K,V]` 分离**（字面量分别是 `[…]` 与 `{…}`） |
| nil | 有 | **无**（零值） |
| 函数 | 闭包、多返回值 | 顶层函数、**单返回**、无闭包 |
| 语句分隔 | 换行 | **`;`**（换行不参与语法） |
| 数值循环 | `for i=1,10` 含端点 | 相同（含端点），但不带类型标注 |
| 字符串连接 | `..` | `..`（并自动转数值/布尔） |
| 并行 | 无（coroutine 单线程） | **spawn/future/chan/shared/parfor 原生多线程** |
| FFI | cffi（运行时） | **编译期 extern 直连** |

---

## 18. 实现路线图

| 里程碑 | 内容 | 状态 |
|---|---|---|
| **M0** 设计 | 本方案 + SPEC | ✅ 完成 |
| **M0.5** 语法精简 | v1.1 语法规格 + 用例集 | ✅ 完成 |
| **M1** Rust 引导前端 | Lexer / Parser ✅、Checker ⏳ | 🔄 进行中 |
| **M2** 双模式执行 | 解释器 ✅（单线程全语义 + 20 个内建）、C 后端 + 运行时 + FFI ⏳ | 🔄 进行中 |
| **M3** 示例与测试 | 示例集、双模式一致性测试 | ⏳ |
| **M4** 自举 | `selfhost/` 用 Lumen 重写编译器；lumen1/lumen2 固定点验证 | ⏳ |
| **M5** 并发落地 | 运行时线程原语、`spawn/chan/shared/future`、`parfor`（两后端）+ 并发测试 | ⏳ |
| **M6** 文档收尾 | README、语言教程、本文档定稿 | ⏳ |

> 实现顺序说明：M1–M4 先打通"编译型 + 自举"主线；M5 按本方案 §10 增量接入（前端关键字/类型在 M1 已预留 `chan/future/shared/parfor/spawn`）。若你希望**并发优先**，可将 M5 提到 M3 之前——设计不受影响。

---

## 19. 关键取舍与风险

| 决策 | 理由 | 代价/风险 |
|---|---|---|
| 编译到 C 而非 LLVM | 零重依赖、FFI 天然、自举友好、MSVC/gcc 双支持 | 峰值性能依赖 C 编译器；调试定位隔一层 |
| 默认隔离 + 显式共享 | 无竞争是常态，符合"天生并行"且不需借用检查器 | 跨线程传大数组有深拷贝成本（文档明示；后续可加 move 语义优化） |
| `parfor` 只读捕获 | 静态可查、无需复杂效应系统 | 累加须 `shared` 或 future 归约，写法略繁 |
| 无闭包 | 大幅简化检查器/代码生成/`spawn` 提取 | 高阶风格受限；`fn` 函数指针仍可用于回调 |
| 无 GC | 实现简单、可预测、C 后端直接映射 | 长命程序会积累垃圾（v1 定位为工具/计算型） |
| 深拷贝跨线程 | 语义简单、绝无隐性竞争 | 大数据需改用"主线程持有 + 只读 parfor"或分块发送 |
| **换行不参与语法（强制 `;`）** | 解析器无歧义、无 ASI 边界情况 | 手写代码略啰嗦；所有示例须带 `;` |
| **数组 `[…]`、映射 `{…}`** | 字面量语义唯一，无需按上下文猜类别 | 与 Lua/JSON 习惯有差异 |
| **删除类型别名** | 少一套展开与环检测 | 长类型名需重复写 |
| **取消多重赋值** | 赋值语义退化为单值，代码生成无需临时变量池 | 交换变量要写临时变量 |
| 解释器与编译器共享前端 | 双模式行为一致、自举只写一份逻辑 | 自举版 v1 的 `run` 退化为"编译后执行" |

---

*本文档随实现同步演进；行为以本文档 + 测试用例为准。*