# Lumen 使用手册

面向"想上手写程序"的人。语法参考《Lumen-语法规格.md》，设计取舍见 `docs/DESIGN-v1.1.md`；本手册只讲怎么用。

- 版本：Lumen 0.2.0
- 目标平台：Linux / macOS（Windows 的 FFI 未实现，跨线程部分可用）
- 全部示例都在 `examples/` 下有对应文件，`examples/expected/` 里是它们的期望输出

---

## 1. 快速开始

### 1.1 需要什么

| 依赖 | 说明 |
|---|---|
| Rust ≥ 1.70 | 编译编译器本体 |
| C 编译器（`cc`） | **必需**。`lumen build` 把程序编译成 C 再交给系统 `cc` |
| POSIX 系统 | `dlopen` / `pthread` |

本项目**不依赖第三方 Rust crate**（除 Cranelift 用于 JIT），`cargo build` 可离线完成（首次需要拉取 Cranelift 0.115）。

### 1.2 编译

```bash
cd lumen
cargo build            # 调试版：target/debug/lumen
cargo build --release  # 发布版：target/release/lumen（推荐，JIT 与打包都快很多）
cargo test             # 跑全部测试（语法用例、示例黄金输出、双模式对拍、健壮性）
```

### 1.3 第一个程序

新建 `hello.lm`：

```lumen
function main(): int
  print("你好，Lumen");
  return 0
end
```

三种跑法：

```bash
lumen run   hello.lm          # 解释执行（热函数自动 JIT）
lumen build hello.lm -o hello # 编译成原生可执行文件
./hello
lumen check hello.lm          # 只做类型检查，打印 ok
```

`lumen build` 会先跑一遍类型检查，然后生成 C 源码、调 `cc`、链接成单个可执行文件。中间产物默认删掉，加 `--emit-c` 可以保留：

```bash
lumen build hello.lm -o hello --emit-c   # 留下 hello.c
```

### 1.4 两种执行方式的区别

| | `lumen run`（解释 + JIT） | `lumen build`（编译到 C） |
|---|---|---|
| 启动 | 立刻，几十毫秒 | 需要 `cc`，几秒 |
| 速度 | 慢 3–10 倍 | 接近 C |
| 并发 | **单线程模拟**：`spawn` 立即跑完、`chan` 当无界队列 | 真线程 |
| `extern` | 只支持内置表里的一些数学函数 | 完整 `dlopen`/`dlsym` |
| 用途 | 快速试写、脚本、CI 里的语义对拍 | 真正要跑的程序 |

一个程序如果在两种模式下输出不一致，那是 bug——`cargo test` 里的 `native.rs` 就是干这个的。

---

## 2. 程序结构

源文件后缀 `.lm`，UTF-8。顶层**只允许三种东西**：

```lumen
type Point = struct x: int, y: int end        -- ① 结构体定义

extern "m" fn sqrt(x: float): float           -- ② 外部函数声明

function add(a: int, b: int): int             -- ③ 函数定义
  return a + b
end
```

顶层不允许写 `local`、不允许写普通语句。程序入口是 `main`：

- 写 `function main(): int`，返回的整数就是进程退出码（截 8 位）；
- 也可以写 `function main(): void`，退出码为 0；
- 没有 `main` 的程序编译得过，但运行时会报找不到入口。

顶层项之间**不需要分隔符**（各自带关键字），但 `end` 之后如果紧跟语句，那块内部要按语句规则处理。

### 2.1 拆文件与 import

顶层现在有第四种东西：`import`。

```lumen
import "lib/mathx.lm";
import "../shared/util.lm"
```

规则：

- 路径相对**发起 import 的文件所在目录**解析，不是相对当前工作目录；
- 分号可省，跟其他顶层项一样；
- 同一个文件被多条路径指到（菱形依赖）只展开一次，不会重复定义；
- 环形 import 直接报错，并打印完整链路：

```
y.lm:1:1: error[E2001]: 循环 import：x.lm → y.lm → x.lm
```

还能从命令行直接给多个文件，效果等同把它们拼成一个单元（`import` 与多文件可以混用）：

```bash
lumen build main.lm extra.lm -o app
lumen run   main.lm extra.lm -- arg1
```

**注意**：顶层函数名和类型名仍然必须全局唯一，撞了会在加载期报错并指出两个文件：

```
lib.lm: 重复定义函数 `twice`（已在 main.lm 定义）
```

要多个文件各写一个 `helper()`，用下面 2.2 的模块。

### 2.2 模块与命名空间

```lumen
module mathx
  function helper(x: int): int
    return x + 1
  end

  export function twice(x: int): int
    return helper(x) * 2
  end
end
```

- `module NAME ... end` 里可以放 `function`、`export function`、`type`、`extern`；
- 没加 `export` 的函数是**私有**的，编译期会被改名为 `mathx__helper`，所以不同模块可以各有一个 `helper()`；
- 加了 `export` 的保持原名，**全局唯一**——两个模块导出同名函数会在加载期报重名；
- `main` 永不改名，也永远只有一个；
- 结构体不参与命名空间，`type P` 仍然全局唯一；
- `export` 后面跟的不是 `function` 报 `E2001`；模块缺 `end` 报 `E2004`。

一句话记住边界：**命名空间只解决"不同模块的私有实现重名"，不解决"两个模块都想提供同名公开 API"。** 后者目前得自己起不同的导出名。

---

## 3. 词法基础

### 3.1 注释

```lumen
-- 单行注释，到行尾
--[[ 块注释
     可以跨行，不嵌套 ]]
```

### 3.2 语句必须用分号分隔

**换行等于空格**，没有任何"换行即语句结束"的规则。所以：

```lumen
local a = 1;
local b = 2;
print(a + b);
```

漏掉分号会得到 `error[E2002]: 缺少 ';'`。

一个例外：块的最后一个语句可以省掉分号（`end` 前面那个）。

```lumen
if a > 0 then
  print("正数")      -- 这里可以省略分号
end
```

### 3.3 数字

```lumen
local a = 42;         -- int
local b = 0xff;       -- 十六进制，仍是 int
local c = 3.14;       -- float
local d = 1e-3;       -- float，科学计数
local e = -7;         -- 注意：这是 unary minus 作用于 7
```

- `1.` 非法（小数点后必须有数字），写 `1.0`；
- 不允许千分位；整数超出 int64 报错，不静默回绕。

### 3.4 字符串

单双引号等价，**不支持插值**：

```lumen
local s1 = "hello";
local s2 = 'hello';   -- 同上
local s3 = "第一行\n第二行";   -- \n \t \r \\ \" \' \0 七种转义
```

- 字符串**不能跨行**（裸换行报错）；
- 按字节存储，`#s` 是字节数：`#("你好") == 6`；
- 拼接用 `..`，不能用 `+`。

---

## 4. 值、类型与变量

### 4.1 五个基本类型

| 类型 | 字面量 | 说明 |
|---|---|---|
| `int` | `42`、`0xff` | 64 位有符号 |
| `float` | `3.14`、`1e-3` | 双精度 |
| `bool` | `true`、`false` | |
| `string` | `"hi"` | 不可变 |
| `void` | — | 只能作返回类型 |

容器类型：`T[]`（数组）、`map[K, V]`（映射）、`chan[T]`、`future[T]`、`shared[T]`，以及 `*void` / `*结构体名` 指针（只用于 FFI，无指针算术、无解引用）。

### 4.2 声明变量

```lumen
local a = 42;              -- 推断为 int
local b: float = 2;        -- 有标注，2 自动拓宽成 2.0
local c, d = 1, 2;         -- 多绑定，个数必须对上
local e: int[] = [];       -- 空数组靠标注定元素类型
local m: map[string, int] = {};
```

规则：

- **必须给初值**，没标注又没初值报 `E3012`；
- 类型来源两种：显式标注，或从初值形态推断（`local s = 0` → `int`，`local t = 0.0` → `float`）；
- 推不出来就报错（典型：`local x = [];` → `E3015`）。

### 4.3 作用域与赋值

```lumen
local x = 1;
x = x + 1;         -- 单目标单值，没有 += / ++
```

- **没有复合赋值**，`x += 1` 是语法错误；
- **没有多重赋值**，`a, b = b, a` 报 `E2005`，交换要写临时变量；
- 作用域是词法块：`if` / `while` / `for` 体内 `local` 出去的变量外面看不到。

### 4.4 int 与 float

- `int` 与 `float` 混合运算，结果是 `float`；
- `int / int` 是**截断除法**（向零取整）：`7 / 2 == 3`，`-7 / 2 == -3`；
- `%` 只对 `int` 有定义，`7.0 % 2.0` 报 `E3003`；
- 整数除零、模零是运行时错误；
- 想得到浮点结果，至少一边写成浮点：`7 / 2.0 == 3.5`。

### 4.5 打印格式

`print` 可以接任意多个参数，之间用 **Tab** 分隔，行尾换行：

```lumen
print("a", 1, 2.5, true);   -- a	1	2.5	true
```

- `float` 用 `%.14g` 输出：`print(1.0 / 3.0)` → `0.33333333333333`；`print(2.0)` → `2`
- `bool` 打印 `true` / `false`
- 数组按 `[1, 2, 3]` 打印，映射按 `{k: v}`、结构体按 `Point { x = 1 }` 打印（调试方便）
- `void` 打印成空串

---

## 5. 运算符

从低到高：

| 级 | 运算符 | 结合 | 说明 |
|---|---|---|---|
| 1 | `or` | 左 | 布尔，短路 |
| 2 | `and` | 左 | 布尔，短路 |
| 3 | `==` `!=` `~=` `<` `<=` `>` `>=` | 左 | `~=` 与 `!=` 同义；`==` 支持数值/字符串/布尔 |
| 4 | `..` | **右** | 拼接，任意值自动转字符串 |
| 5 | `+` `-` | 左 | |
| 6 | `*` `/` `%` | 左 | |
| 7 | `not` `-` `#` | **右** | `#` 取长度 |
| 8 | 后缀 `()` `[]` `.` | 左 | 调用 / 下标 / 字段 |

几个容易踩的：

```lumen
print(1 .. 2 .. 3);     -- 123（.. 右结合，先 2..3 再 1.."23"）
print("n=" .. 1 + 2);   -- n=3（.. 比 + 低）
print(not true);        -- false
```

**没有**：`++` `--`（`--` 是注释）、`+=`、`?:`、移位 `<<` `>>`、位运算。需要算出 `2 * i` 就写乘法。

---

## 6. 控制流

### 6.1 if

```lumen
if x > 0 then
  print("正")
elseif x < 0 then
  print("负")
else
  print("零")
end
```

条件必须是 `bool`，`if 1 then` 报 `E3009`。

### 6.2 while

```lumen
local i = 0;
while i < 10 do
  i = i + 1
end
```

`break` / `continue` 只在循环内合法（`E3010`）。

### 6.3 for（数字区间）

```lumen
for i = 0, 9 do        -- 0..9，上界包含
  print(i)
end

for i = 10, 0, -1 do   -- 第三个数是步长
  print(i)
end
```

**上界是包含的**：`for i = 0, #a - 1` 才是遍历整个数组的正确写法。这是和 C 家族最大的差异，写错会越界。

循环变量不带类型标注（恒为 `int`），写 `for i: int = ...` 报 `E2001`。

### 6.4 for … in（容器遍历）

```lumen
-- 数组：单变量拿元素
for v in arr do
  print(v)
end

-- 映射：两个变量拿键和值（顺序不保证）
for k, v in m do
  print(k, v)
end
```

映射遍历顺序**不保证**与插入顺序一致，不要依赖它。

### 6.5 并行 for

见第 10 章。

---

## 7. 数组

```lumen
local a: int[] = [1, 2, 3];
print(#a);          -- 3
print(a[0]);        -- 1，0 基
a[1] = 20;
push(a, 4);         -- 追加，长度变 4
print(a[3]);
```

要点：

- **0 基**，下标类型必须是 `int`；
- `#a` 取长度，`len(a)` 等价；
- `push(a, v)` 追加，返回 `void`；
- **越界**：默认编译档不检查（为性能），`lumen build --safe` 或解释执行时才报错。所以 `for i = 0, #a - 1` 要写对。
  不检查不等于"只是读到垃圾值"——2026-12-23 实测：`local a = [1,2,3]; print(a[5]);` 默认档读出的确实是垃圾值，
  但结构体数组的**借用读**（`local p = ps[i]`）在空表上会**段错误**（`sa->data` 为 `NULL`，退出码 139）。
  想稳就开 `--safe`，别拿"最多读到垃圾"去评估风险；
- **引用语义**：`local b = a;` 之后 `b` 与 `a` 是同一个缓冲，`push(b, x)` 会改变 `a` 的长度；
- 元素类型可以是容器：`int[][]`、`map[string, int][]`；
- 空数组 `[]` 必须靠上下文定类型。

反转一个数组（就地）：

```lumen
function reverse(a: int[]): void
  local i = 0;
  local j = #a - 1;
  while i < j do
    local t = a[i];
    a[i] = a[j];
    a[j] = t;
    i = i + 1;
    j = j - 1
  end
end
```

---

## 8. 映射

```lumen
local m: map[string, int] = {};
m["x"] = 1;
m["y"] = 2;
print(#m);          -- 2
print(m["x"]);      -- 1
print(m["nope"]);   -- 0，缺失键返回零值，不报错
```

- 键类型只能是 `int` / `float` / `bool` / `string`；
- **读缺失键返回该值类型的零值**（`int`→0、`float`→0、`bool`→false、`string`→""），所以不能用 `m[k] == 0` 判断"键不存在"；
- 有字面量写法：

```lumen
local score: map[string, int] = { alice = 90, bob = 85 };   -- 名字键
local idx: map[int, string] = { [1] = "one", [2] = "two" }; -- 表达式键
```

- 引用语义，与数组相同；
- 遍历用 `for k, v in m`。

词频统计：

```lumen
function count(text: string): map[string, int]
  local m: map[string, int] = {};
  local i = 0;
  local n = #text;
  while i < n do
    local j = i;
    while j < n and char_at(text, j) != 32 do
      j = j + 1
    end;
    if j > i then
      local w = substr(text, i, j);
      m[w] = m[w] + 1
    end;
    i = j + 1
  end;
  return m
end
```

（`char_at` 返回字节值，空格是 32。）

---

## 9. 结构体

```lumen
type Point = struct x: int, y: int end

function main(): int
  local p = Point { x = 1, y = 2 };
  print(p.x);
  p.x = 10;
  local q = p;          -- 值语义：深拷贝
  q.x = 99;
  print(p.x);           -- 仍是 10
  return 0
end
```

要点：

- 定义写法固定：`type 名字 = struct 字段: 类型, ... end`，**没有类型别名**；
- 字面量 `Point { x = 1, y = 2 }`，缺的字段补零值，`Point {}` 合法；
- **值语义**：赋值、传参、返回都拷贝字段。但字段若是数组/映射，拷贝的是引用（共享缓冲）；
- 字段访问 `p.x`，可写；
- 结构体不能比较相等（`==` 不支持），要比较就逐字段比。

---

## 10. 函数

```lumen
function add(a: int, b: int): int
  return a + b
end

function greet(name: string): void
  print("hi " .. name)
end
```

- **每个参数都要写类型**，返回类型可省（省了就是 `void`）；
- 参数按值传递；数组和映射是引用（改了会影响调用方）；
- 支持递归，无尾调用优化；
- 没有默认参数、没有可变参数、没有闭包、没有函数作值的用法（`fn(...)->T` 类型只为 FFI 保留）；
- 内建函数名（`print`、`len`、`push` 等）不能重定义（`E3002`）。

`void` 函数里 `return 0` 报 `E3011`；非 `void` 函数漏 `return` 时行为未定义（检查器目前不强制每条路径返回）。

### 10.1 闭包

`function (参数): 返回类型 ... end` 出现在表达式位置就是闭包：

```lumen
function main(): int
  local base = 100;
  local add = function (x: int): int
    return x + base;
  end;
  print(add(7));          // 107
  return 0
end
```

规则（都是实测行为，不是设想）：

- **按值捕获**：自由变量在闭包创建那一刻快照。之后改 `base` 不影响已建好的闭包，闭包里改也改不回去（相当于拷贝了一份）；
- 捕获的是结构体时深拷贝，数组/映射只拷句柄（和普通赋值一致）；
- 类型写作 `fn(int) -> int`，可以当参数、当返回值、放进数组：

```lumen
function apply(f: fn(int) -> int, v: int): int
  return f(v);
end

function make_adder(n: int): fn(int) -> int
  return function (x: int): int
    return x + n;
  end;
end
```

- 数组存闭包要标注元素类型，空数组推不出来：`local fs: (fn() -> int)[] = [];`
- 调用数组元素里的闭包直接写 `fs[0](1)`；
- **不支持自引用递归**（闭包体里拿不到自己的名字），要递归就用具名函数；
- JIT 不编译含闭包的函数，这类函数自动退回解释执行——`run` 与 `build` 的结果仍然一致，只是 `run` 下会慢一些。

---

## 11. 字符串与内建函数

### 11.1 字符串操作

```lumen
local s = "hello world";
print(#s);                     -- 11（字节数）
print(substr(s, 0, 5));        -- hello
print(substr(s, 6, 11));       -- world
print(find(s, "wor"));         -- 6（找不到返回 -1）
print(char_at(s, 0));          -- 104（返回字节值，不是字符）
print(ord("A"));               -- 65
print(chr(66));                -- B
print("x=" .. 1);              -- x=1
```

`substr(s, i, j)` 是**左闭右开**，下标越界会被裁到合法范围，不报错。

### 11.2 全部内建函数（24 个）

| 函数 | 签名 | 说明 |
|---|---|---|
| `print` | `(...) -> void` | 任意参数，Tab 分隔，行尾换行 |
| `to_string` | `(any) -> string` | |
| `len` | `(string\|T[]\|map[K,V]\|chan[T]) -> int` | 与 `#` 等价 |
| `push` | `(T[], T) -> void` | 追加 |
| `substr` | `(string, int, int) -> string` | 左闭右开 |
| `find` | `(string, string) -> int` | 子串位置，无则 -1 |
| `char_at` | `(string, int) -> int` | 字节值 |
| `ord` | `(string) -> int` | 首字节 |
| `chr` | `(int) -> string` | 单字节 |
| `parse_int` | `(string) -> int` | 失败返回 0 |
| `parse_float` | `(string) -> float` | 失败返回 0 |
| `error` | `(string) -> void` | 打印到 stderr 并退出，码 1 |
| `read_file` | `(string) -> string` | 读不到返回空串 |
| `write_file` | `(string, string) -> void` | 覆盖写 |
| `run` | `(string) -> int` | `sh -c`，返回退出码（**见下方注意**） |
| `exec` | `(string) -> string` | `sh -c`，返回 stdout |
| `get_args` | `() -> string[]` | 命令行参数（不含程序名） |
| `env` | `(string) -> string` | 环境变量，未设置返回空串 |
| `exit` | `(int) -> void` | 立即退出 |
| `cpu_count` | `() -> int` | 逻辑核数 |
| `set_error` | `(string) -> void` | 写入"可恢复错误"槽 |
| `last_error` | `() -> string` | 读槽内容，未设置返回空串 |
| `clear_error` | `() -> void` | 清空槽 |
| `has_error` | `() -> int` | 槽非空返回 1 |

> **已知缺陷**：类型检查器把 `run` 的返回类型标成了 `string`，而解释器与编译档实际都返回 `int`。所以 `local r: int = run("...")` 会被 `E3003` 拒绝。绕过办法：不写标注，或直接在表达式里用（`print(run("true"))` 正常）。这个不一致会在下个版本修掉。

### 11.2.1 可恢复错误：set_error / last_error

`error(msg)` 是"立刻死"。想让调用方自己决定怎么处理，用这一组：

```lumen
function div(a: int, b: int): int
  if b == 0 then
    set_error("除数为零");
    return 0;
  end;
  return a / b;
end

function main(): int
  local y = div(1, 0);
  if has_error() == 1 then
    print("出错: " .. last_error());
  end;
  clear_error();
  return 0
end
```

- 只有一个字符串槽（256 字节），`set_error` 覆盖旧内容，`clear_error` 清空；
- 槽是**全局唯一**的：跨模块（多个 `.o`）也读得到同一个值——它不放在各模块自己的静态区里；
- 不参与控制流：`set_error` 之后函数照常往下走，要不要 `return` 是你的事。这就是"廉价版"的全部含义——**没有 `?`，没有 `Result`，也没有异常**。

### 11.3 取整与数学

语言本身**没有** `floor` / `round` 内建。需要取整时：

- 整数除法天然截断，能用就行；
- 需要 floor/ceil 请走 FFI：

```lumen
extern "m" fn floor(x: float): float
extern "m" fn sqrt(x: float): float
```

（`lumen run` 下内置了 `sqrt/sin/cos/tan/exp/log/floor/ceil/round/pow/...` 等常见函数；写成 `extern` 后在两种模式下都能用。）

---

## 12. 并发

只有 `lumen build` 出来的程序是真并发；`lumen run` 是单线程模拟（结果一致，但没有加速）。

### 12.1 spawn / future

```lumen
function work(n: int): int
  local s = 0;
  for i = 1, n do
    s = s + i
  end;
  return s
end

function main(): int
  local f = spawn work(1000);   -- 立刻在另一个线程开始跑
  print("先干点别的");
  print(f.get());               -- 阻塞等结果，只能取一次
  return 0
end
```

`spawn` 只能作用于**顶层函数**（`E3013`），语法是 `spawn name(args)`。`spawn obj.m(x)` 不合法。

### 12.2 chan

```lumen
local ch = chan[int](0);    -- 0 = 无界；正数是缓冲区容量

ch.send(1);
ch.close();
print(ch.is_closed());      -- true
print(ch.len());            -- 队列中剩余个数
local v = ch.recv();        -- 取出；已关闭且空时返回零值
```

发送到已关闭的通道是运行时错误。

### 12.3 shared

```lumen
local total = shared[int](0);
total.store(10);
print(total.load());
total.fetch_add(5);              -- 原子加，返回旧值
total.compare_exchange(15, 0);   -- 相等则换，返回是否成功
```

`shared[int]` 支持 `load` / `store` / `fetch_add`；`compare_exchange` 支持 `int` 与 `bool`。

### 12.4 parfor

```lumen
local acc = shared[int](0);
parfor i = 0, 999 do
  acc.fetch_add(i * i)
end;
print(acc.load());
```

- 区间会自动切成 `cpu_count()` 份，每份一个线程；
- **循环体看不到外层可写变量**：按值拷贝进上下文，写不进去（检查器报 `E3017`）。跨线程累加必须走 `shared` 或 `chan`；
- 体内不能用 `break` / `continue` / `return`；
- 线程数可用环境变量 `LUMEN_THREADS` 覆盖。

### 12.5 一个完整的并行归约

```lumen
function main(): int
  local n = 1000000;
  local data: int[] = [];
  for i = 0, n - 1 do
    push(data, i % 1000)
  end;

  local acc = shared[int](0);
  parfor i = 0, n - 1 do
    acc.fetch_add(data[i])
  end;
  print(acc.load());
  return 0
end
```

注意 `data` 在 `parfor` 里只是**读**，这是允许的（读共享、写隔离）。

---

## 13. 调用 C 库（FFI）

```lumen
extern "m" fn sqrt(x: float): float       -- 指定库：会依次试 libm.so / libm.so.6
extern fn strlen(s: string): int          -- 不写库名：在当前进程里找（libc 已在表内）

function main(): int
  print(sqrt(2.0));       -- 1.4142135623731
  print(strlen("abcd"));  -- 4
  return 0
end
```

规则：

- 只支持 `int` / `int32` / `int64` / `float` / `bool` / `string` / `void`，其它类型（结构体、数组、指针参数）由检查器用 `E3018` 拒绝；
- **`int` 在边界上是 64 位**。C 原型是 32 位 `int` 的（`strcmp`、`abs`、`toupper` 之类）必须写成 `int32`，否则返回值按 64 位读，负数会变成大正数（`-1` → `4294967295`）；
- `int32` / `int64` 只是**边界宽度标注**，只能出现在 `extern` 签名里，别处用报 `E3019`；
- `bool` 在边界上是 C 的 `int`（0/1）；
- 解释器只模拟了常见数学函数与 `strlen`/`strdup`，表外的 `extern` 在 `lumen run` 下明确报错——用 `lumen build`。

---

## 14. 命令行参考

```
lumen build [<file.lm>…] -o <exe> [--emit-c] [--safe] [--legacy] [--verbose] [--force]
lumen run   [<file.lm>…] [-- args...]
lumen check <file.lm>
lumen parse <file.lm>
lumen fmt   [<file.lm>…] [--check]
lumen lsp
lumen version
```

| 选项 | 作用 |
|---|---|
| `--emit-c` | 保留生成的 C 源码（`<exe>.c`），必须写在 `-o` 之前 |
| `--safe` | 编译时生成下标检查（默认关闭）。开着更安全，但 `sort` 这类程序会慢约 11% |
| `--legacy` | 退回旧的 boxed 后端，仅用于对拍排查（慢很多） |
| `--verbose` | 打印每条 `cc` 命令，以及"模块 N 个：重编 a，命中缓存 b" |
| `--force` | 忽略缓存，全部重编 |
| `--` | 之后的参数传给程序的 `get_args()` |

### 14.1 多文件与增量编译

`build` 可以一次给多个 `.lm`（等价于把它们拼成一个单元，`import` 也能混用）。每个文件编译成一个 C 文件再 `cc -c` 成 `.o`，最后统一链接：

```
.lumen-build/<产物名>/
├── lm_rt.h      # 运行时头（全部 static inline，每个模块各复制一份）
├── rt.c / rt.o  # 只装全局变量的瘦实现
├── m00.c/.o     # 入口文件（带 C 的 main）
└── m01.c/.o     # 其余模块
```

- 只有入口模块生成 C 的 `main`；其余模块只导出 `lm_fn_*`；
- 缓存判定：先比内容（写入前 `write_if_changed`），再比时间戳——**内容没变就不重编**，改一个模块只重编它和链接；
- 不加 `--verbose` 时是静默的；想知道到底重编了几个模块就加 `--verbose`。

### 14.2 lumen.toml

在当前目录放一个 `lumen.toml`，`build` / `run` / `fmt` 就可以不带文件名：

```toml
[package]
name = "demo"
version = "0.1.0"

[build]
entry = "src/main.lm"
out = "demo"
sources = []
safe = false

[deps]
std = "../std"
```

| 键 | 作用 |
|---|---|
| `package.name` | 缺省产物名 |
| `build.entry` | 入口文件（带 `main`） |
| `build.sources` | 额外源文件（等价于命令行再给几个文件名） |
| `build.out` | 产物路径；命令行 `-o` 优先 |
| `build.safe` | 等价于 `--safe` |
| `deps.<名字>` | 本地路径依赖目录；`import "x.lm"` 在当前文件同目录找不到时，按声明顺序在这些根目录下查找 |

`[deps]` 里每个键值对是 `名字 = "目录路径"`，目录里可以直接放 `.lm` 源码，也可以再有自己的 `lumen.toml`，其 `[deps]` 会被**传递性展开**。相对路径按 **lumen.toml 所在目录**解析，不按执行命令时的 cwd；依赖目录不存在或不是目录时，构建报错并指明是哪个依赖。

传递性展开的固定规则：

- **顺序**：先收本工程的直接依赖（按声明顺序），再按层序（BFS）逐层展开间接依赖；
- **去重键**：以规范化（绝对路径）后的目录为准，先到先得；不同工程可以用同一个依赖名，名字不参与去重；
- **成环**：依赖图不允许成环，检测到环时构建报错（exit 1），错误信息给出完整环路径，形如 `依赖成环：/工程A → /工程B → /工程A（依赖图不允许成环）`；判断走显式队列 + 链路上溯，不靠递归栈，不会栈溢出；
- **叶子**：依赖目录里没有 `lumen.toml` 不算错误，直接当叶子处理；设环境变量 `LUMEN_DEBUG=1` 时，stderr 会留一条 `[deps] <目录> 无 lumen.toml，按叶子依赖处理` 的痕迹可查。

注意：显式在命令行给了 `.lm` 文件名时，不读 `lumen.toml`，也不挂任何依赖根目录——这套传递性解析只在省略文件名、从 `lumen.toml` 取入口时生效。

解析器只认 `[section]` + `key = "字符串" / 数组 / true|false`，其余写法忽略不报错。

**增量缓存**：分单元编译时，构建目录 `.lumen-build/<产物名>/manifest.json` 记录每个模块的源码内容哈希（FNV-1a 64，稳定、不含时间戳或随机数）、目标 `.o` 与 cc 参数。下次构建哈希命中且 `.o` 存在就跳过该模块的 cc 编译；manifest 损坏、版本不符或被删除时全量重建。`--force` 忽略缓存全量重编；`--verbose` 打印「重编 N，命中缓存 M」。

### 14.3 lumen fmt

```bash
lumen fmt              # 当前目录的 .lm 全部格式化（就地写回）
lumen fmt --check      # 只检查，需要改动就返回 1
lumen fmt src/main.lm  # 指定文件
```

它做的都是不改变语义的事：按块深度重排缩进（2 空格）、删行尾空白、连续空行压成 1 行，以及在词法 token 位置之上做**行内空格规范化**（保守集合）：

- 二元 / 赋值运算符两侧各一个空格：`+ - * / % == != < <= > >= .. =`，以及 `and` / `or`；
- 泛型声明 / 类型实参的 `<…>` 紧贴名字、内侧不留空格：`id<T, U>`、`Box<int>`；表达式位置的比较运算符 `<` `>` 仍按上一条两侧各一个空格；
- 逗号后一个空格、逗号前无空格；分号后同行另一条语句时一个空格，行尾无空格；
- 函数调用 `f(` 之间不留空格；`if` / `while` / `for` / `parfor` 后一个空格；
- `[` `]` 内侧不留空格（数组字面量与下标）；成员访问 `.` 两侧不留空格；类型标注 `:` 前无空格、后一个空格；函数类型 `fn(...) -> T` 的 `->` 两侧各一个空格；
- 前缀一元 `-`、`#`、`not` 后不留多余空格（`not` 后保留一个空格，避免贴成标识符）；
- 行尾注释 `--` 前至少两个空格，注释内容原样保留。

**安全策略**：行内改写基于 lexer 给出的 token 行 / 列位置还原每个 token 的原始文本区间，不做字符串替换。任何一行只要无法确认能安全改写——词法或语法解析失败、行位于块注释 `--[[ ... ]]` 内部或本行含块注释、字符串未闭合、存在 token 区间覆盖不到的字符、位置 / 文本对不上——就整行原样跳过，`--check` 也不计为差异。词法或语法过不了的文件整体原样返回，错误交给 `check`。不确定的行宁可不改，不会改错。

### 14.4 lumen lsp

```bash
lumen lsp          # stdio + JSON-RPC 2.0
```

支持 `initialize`、`textDocument/didOpen|didChange|didSave|didClose`，每次变更后把语法/类型诊断 `publishDiagnostics` 推回去，诊断内容与 `lumen check` 完全同源。**增量同步**（`textDocumentSync: 2`）：`didChange` 既接受无 `range` 的全量替换，也接受带 `range` 的增量编辑；位置按 LSP 规范以 UTF-16 码元换算（中文 1 码元、emoji 代理对 2 码元，CRLF 换行也正确处理），越界 range 会被截断或忽略而不会让服务退出。增量编辑后的语义与「一次性全量替换同一最终文本」逐字节一致；编辑器仍会整文档重解析，暂无增量 AST。

已支持的语言能力：

- **补全**（`textDocument/completion`）：候选按类分组，重名只保留先出现的一类——
  - 关键字（名单来自 `Kw` 枚举，不在 LSP 侧手抄第二份）；
  - checker 内建函数（`print` / `len` / `set_error` / `last_error` / `has_error` / `clear_error` 等，名单以 checker 的内建表为准）；
  - 当前文档与 `import` 进来的模块里定义的函数名、结构体（`type`）名；
  - 当前光标所在函数的形参与 `local` 绑定。
  - 拿不到作用域时不给局部候选，返回空数组 `[]` 也不报错。
- **跳转定义**（`textDocument/definition`）：光标落在标识符上时返回定义处 `Location`（uri + range）——
  - 先查当前函数作用域内的形参 / `local`，再查当前文档的函数 / 类型，最后查 `import` 进来的模块；
  - 跨文件（import 进来的 `.lm`）能找到就给目标文件的 uri；找不到返回 `null`，不会瞎指位置。
- **重命名**（`textDocument/rename`）：光标落在标识符上时返回 `WorkspaceEdit`（`changes`：按 uri 分组的 `TextEdit` 数组）——
  - 覆盖：当前文档内的函数名、类型（struct）名、局部变量（含形参）；
  - 跨文件：仅当符号是 `import` 进来模块里的导出函数 / 类型（词法层识别 `export function`）；编辑同时包含当前文档引用与模块定义两处 uri；模块内私有函数不做跨文件改名；
  - 拒绝并返回 JSON-RPC error（code `-32602`，不给空 edits）：关键字、checker 内建函数名、入口 `main`、非法标识符（`newName` 不是合法标识符）、光标不在标识符上；
  - 冲突检测：改完与同作用域已有名字撞名时返回 error（`newName 已存在`）；顶层冲突按同文档已有函数 / 类型判定；
  - 作用域与遮蔽按词法层函数体配对收集，闭包嵌套、块级遮蔽的精确关系不做分析。
- **悬浮**（`textDocument/hover`）：光标落在标识符上时返回 `{ contents: { kind: "markdown", value }, range }`——
  - 局部变量 / 形参：有显式注解按注解展示类型；只有初始化表达式时保守推断（整数 / 浮点 / 字符串 / 布尔 / 结构体字面量 / 数组字面量首元素 / 映射字面量首值 / 用户函数调用返回类型 / 下标容器元素类型），推不出来写「未知类型」，不臆测；
  - 作用域按函数形参层、块层、if/while/for 体层、闭包体及其形参层层叠收集；光标落在哪层取最内层绑定，同名遮蔽命中内层，出块后回退外层；
  - 用户函数：展示签名（参数名 + 类型，`-> 返回类型`）；
  - 内建名：展示 `builtins.rs` 登记的签名与 doc 一句话说明；
  - `struct` 类型名：展示类型名与字段摘要（字段名 + 类型）；
  - 成员访问链（`p.x`、`f().x`、`arr[i].x`、`map[k].x`、`arr[i].x.y` 多段）：从基点逐段求类型——函数调用取被调用户函数声明返回类型（内建 / 未知调用不猜）、下标取 `T[]` 元素 / `map[K,V]` 的 V / `string` 的 int、字段取 `struct` 定义字段类型；任一段拿不到类型或字段不存在，写「未知类型」，不凭空造字段；
  - 光标不在可识别符号上返回 `null`，不是错误、不 panic、不退出；位置换算走 UTF-16 码元口径，中文 / emoji 行不错位。
- **范围格式化**（`textDocument/rangeFormatting`）：只格式化请求 range 覆盖的整行——
  - 做法：对整文件跑 `fmt::format_src`，再把 range 内的行换成新结果；range 外字节与原文逐字节一致；
  - 起止行列落在行中间时按"包含该行的整行"处理，响应 `TextEdit` 范围从首行行首到末行下一行行首；
  - 词法 / 语法过不了的文件返回 `null`，不 panic；未打开文档返回 `null`；
  - 未提供全文档格式化（不带 range 的 format），capabilities 只声明 `documentRangeFormattingProvider`。

位置换算：LSP 坐标是 0-based 行 + 0-based UTF-16 码元列，编译器内部是 1-based 行列、列按 UTF-8 字节计；两套坐标在 LSP 模块内集中往返，含中文 / emoji 的行已做过换算验证。

**明确没做**：签名帮助、代码操作、全文档格式化；hover 的类型解析只在词法 + 索引层做，不跑 checker 的统一推导——跨文件（`import` 进来的模块）结构体字段不展开、类型别名不展开、泛型 / 通道 / future / shared 等复合类型的内部成员不往下钻；作用域遮蔽按块级粒度判定，同一语句内的先声明后使用次序不做精确分析；`import` 路径按当前文件所在目录解析，只认 `file://` URI，未做 URL 百分号解码。

Neovim 里的最小配置：

```lua
vim.lsp.start({ name = "lumen", cmd = { "lumen", "lsp" }, root_dir = vim.fn.getcwd() })
```

环境变量：

| 变量 | 作用 |
|---|---|
| `LUMEN_NO_JIT=1` | `run` 模式关掉 JIT，纯解释执行 |
| `LUMEN_NO_CHECK=1` | 跳过类型检查（调试编译器时用） |
| `LUMEN_THREADS=N` | 覆盖 `parfor` 的线程数 |

默认编译参数是 `-std=c11 -O2 -march=native -ftree-vectorize -pthread`，并且**默认不生成下标检查**。想要可移植的产物（在没有 AVX-512 的机器上跑），换机器编译或改用 `-o` 之前手动改 `src/main.rs` 里的参数。

退出码：`0` 成功、`1` 语法/运行错误、`2` 用法或读文件失败、`70` 编译器内部 panic；程序自己的退出码由 `main` 的返回值或 `exit(n)` 决定。

---

## 15. 错误码

### 词法 / 语法

| 码 | 含义 |
|---|---|
| E1001 | 字符串未终止 |
| E1002 | 非法转义 |
| E1003 | 块注释未终止 |
| E1004 | 非法数字 |
| E1005 | 非法字符（如单独出现的 `!`、`~`） |
| E2001 | 语法期望不满足（缺 `then`/`do`、`for` 带类型、`spawn` 非 `NAME(...)`、用 `{` 当数组） |
| E2002 | 缺少 `;` |
| E2003 | 空语句（`;;`、块首 `;`） |
| E2004 | 块未闭合 |
| E2005 | 表达式语句必须以调用收尾（`a + 1;`、`a, b = b, a`） |
| E2006 | 非法赋值目标（`f(x) = 1`） |

### 类型检查

| 码 | 含义 |
|---|---|
| E3001 | 顶层重名 |
| E3002 | 未定义的名字 |
| E3003 | 类型不匹配 |
| E3004 | 实参个数不对 |
| E3005 | 调用非函数 |
| E3006 | 未知字段 |
| E3007 | 下标类型不对 / 不可变类型被改 |
| E3008 | 未知类型名 |
| E3009 | 条件必须是 bool |
| E3010 | 循环外 break/continue |
| E3011 | return 与返回类型不符 |
| E3012 | 变量既无标注也无初值 |
| E3013 | spawn 目标不是顶层函数 |
| E3014 | 类型没有该方法 |
| E3015 | 空字面量 `[]` / `{}` 缺少上下文类型 |
| E3016 | 同作用域重复声明 |
| E3017 | parfor 体内改外层变量 |
| E3018 | extern 签名含 FFI 不支持的类型 |
| E3019 | int32/int64 出现在 extern 签名之外 |

错误格式：`文件:行:列: error[Exxxx]: 消息`，首错即停。

---

## 16. 常见坑（都是真实报错）

**1. 少了分号**

```
app.lm:3:3: error[E2002]: 缺少 `;`，实际得到 关键字 `local`
```

**2. 想用 `+` 拼字符串**

```
app.lm:2:3: error[E3003]: 函数 main: 算术运算需要数值，实际 string 与 string
```

改 `..`。

**3. 想交换两个变量**

```
app.lm:4:4: error[E2005]: 表达式语句必须是函数或方法调用
```

写临时变量。

**4. for 上界当成排除**

`for i = 0, 5` 跑 6 次（0..5）。遍历数组写 `for i = 0, #a - 1`。

**5. 空字面量没类型**

```
error[E3015]: 空映射 {} 需要期望类型才能确定类型
```

写 `local m: map[string, int] = {};`。

**6. 以为 `local b = a` 是拷贝**

数组和映射是引用，改 `b` 就是改 `a`。要拷贝就手动建新容器逐元素 push。

**7. 用移位**

`1 >> 2` 报 `E2001: 此处期望表达式`——语言没有移位运算符，写 `1 / 2` 或乘法。

**8. 用 `!` 取反**

`!x` 报 `E1005`，取反写 `not x`。

**9. 结构体比较**

`p == q` 不支持，逐字段比。

---

## 17. 完整的例子：一个词频 Top-N

```lumen
type Entry = struct word: string, n: int end

function bump(m: map[string, int], w: string): void
  m[w] = m[w] + 1
end

function topn(m: map[string, int], k: int): Entry[]
  local out: Entry[] = [];
  for w, c in m do
    if #out < k then
      push(out, Entry { word = w, n = c })
    else
      -- 找当前最小的，若比它大就替换
      local mi = 0;
      for i = 1, #out - 1 do
        if out[i].n < out[mi].n then
          mi = i
        end
      end;
      if c > out[mi].n then
        out[mi] = Entry { word = w, n = c }
      end
    end
  end;
  return out
end

function main(): int
  local text = "the quick brown fox jumps over the lazy dog the fox";
  local m: map[string, int] = {};
  local i = 0;
  local n = #text;
  while i < n do
    local j = i;
    while j < n and char_at(text, j) != 32 do
      j = j + 1
    end;
    if j > i then
      bump(m, substr(text, i, j))
    end;
    i = j + 1
  end;

  local top = topn(m, 3);
  for e in top do
    print(e.word, e.n)
  end;
  return 0
end
```

跑：

```bash
lumen build words.lm -o words && ./words
lumen run words.lm
```

两种模式输出一致（这正是 `tests/native.rs` 检查的东西）。

---

## 18. 还没做的事

| 项 | 现状 |
|---|---|
| 闭包 / 函数作值 | 支持（按值捕获；JIT 不编译含闭包的函数） |
| 泛型 | 不支持 |
| 异常 / try-catch | 只有 `error()` 直接终止，加一组 `set_error`/`last_error` 的廉价错误槽；没有 `?` |
| 模块 / import | `import` + `module`/`export` 都有；导出名仍全局唯一 |
| 字符串插值、正则 | 没有，用 `find` / `substr` 手搓 |
| `for in` 遍历字符串 | 不支持，用 `char_at` 按下标走 |
| Windows FFI | 未实现 |
| 结构体相等比较 | 不支持 |
| 调试器 | 没有（有 `lumen lsp` 提供编辑器实时诊断，但无断点/单步） |

性能方面，当前九项基准相对 C 的几何平均是 **0.91×**（详见 `bench/BENCH.md`），单文件编译、无外部依赖，适合写工具类程序；不适合的场景是长驻服务（无 GC、无异步 IO）和需要大量字符串处理的程序（字符串按字节复制，没有 rope）。