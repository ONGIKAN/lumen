# Lumen 语法规格（Lexical & Syntactic Specification）

> 版本 **v1.1（精简版）** · 状态：草案待评审
> 依据：DESIGN.md v1.0 + v1.0 语法规格 + 本轮精简决策
> 本文档是 Lumen 的**词法与语法唯一真源**；语义、类型细则、运行时行为仍以 DESIGN.md 为准。

---

## 0. 版本变更

### 0.1 v1.0 → v1.1 的简化

| 编号 | 变更 | 结果 |
|---|---|---|
| P-01 | 数组字面量改为 `[…]`，`{…}` 专属映射与结构体 | 字面量判定表由 5 支降到 2 支；删掉 `EmptyLit` 节点 |
| P-02 | 构造式自带类型参数：`chan[int](64)`、`shared[int](0)` | 删掉"T 由期望类型决定"的隐性规则 |
| P-03 | 删除类型别名 `type X = T` | `type` 只有 `struct` 一种形式，判定表消失 |
| P-04 | 删除 `for` / `parfor` 的 `: int` 装饰 | 少 2 个语法分支 |
| P-05 | 尾逗号统一为"所有列表都允许" | 8 条分散规则归一成 1 条 |
| P-06 | 取消多重赋值 `a, b = b, a` | 赋值语义退化为单值，代码生成无需临时变量池 |
| P-07 | 保留多重声明 `local a, b = 1, 2` | 声明期便利保留 |
| P-08 | 保留函数类型 `fn(T,…)->R` | FFI 回调能力保留 |
| — | 内联 `ptrbase` / `breakstat` / `continuestat` / `explist` | **产生式 49 → 44** |

### 0.2 v1.0 已确认的三项决策（沿袭）

| 编号 | 决策 |
|---|---|
| D-01 | `extern` 统一写作 `extern [STR] fn NAME(...)` |
| D-02 | **换行等同空白**，语句必须用 `;` 分隔（无 ASI） |
| D-03 | 交付范围：仅语法规格文档 |

---

## 1. 词法层

### 1.1 源文件

| 项 | 规定 |
|---|---|
| 后缀 / 编码 | `.lm` / UTF-8（不归一 Unicode 形态） |
| 标识符字符集 | `[A-Za-z_][A-Za-z0-9_]*`（ASCII） |
| BOM | 首字节 BOM 静默跳过 |
| 行尾 | `\n`、`\r\n`、`\r` 统一计为 `\n` |
| 非法字节 | UTF-8 解码失败 → E1005（字符串字面量内按字节保留） |

每个 token 携带 `line`、`col`（从 1 起，按字符计列）。

### 1.2 关键字（37 个）

```
local    function end      if       then     elseif   else
while    do       for      in       parfor   spawn
return   break    continue extern   type     struct   import
module   export
true     false    and      or       not
void     int      float    bool     string
map      chan     future   shared   fn
```

P1 增加 `import`（35 个），P3 增加 `module`、`export`（37 个）。

- 关键字不可作 `NAME`。
- 内建函数（`print`、`push`、`len`、`cpu_count` 等）**不是关键字**，是顶层预置符号。
- **遮蔽规则**：用户在顶层定义的函数 / `extern` 声明、局部绑定，优先于同名内建；内建只在名字没有任何用户定义时才参与解析。查找顺序（调用表达式 `f(...)`、标识符当值、checker 签名判定三处口径一致）：局部变量 / 闭包捕获 → 顶层用户函数 → `extern` 声明 → 内建。被遮蔽的原内建在本作用域内不可再通过该名字访问，语言不提供绕过遮蔽的语法。解释档与 C 后端行为一致。

### 1.3 符号 token

```
(  )  {  }  [  ]  ,  ;  :  .  ..  ->  #  ?
=  ==  !=  ~=  <  <=  >  >=  +  -  *  /  %
```

**最长匹配**，优先级：`->` → `..` → `==` `!=` `~=` `<=` `>=` → 单字符。

- `!` 或 `~` 单独出现 → E1005（取反用 `not`）。
- `?` 是错误传播后缀运算符（见 §3.4.1），不是问号表达式。
- 注释 `--`、`--[[` 在符号匹配**之前**判定。

### 1.4 数字字面量

```
INT   = "0x" HEXDIGIT+ | DIGIT+ ;
FLOAT = DIGIT+ "." DIGIT+ [ EXP ] | DIGIT+ EXP ;
EXP   = ("e" | "E") [ "+" | "-" ] DIGIT+ ;
```

1. 含 `.` 或指数 → `FLOAT`，否则 `INT`。
2. 小数点后至少 1 位：`1.` 非法（E1004）。
3. **`1..5` 的切分**：数字内遇 `.` 且后一个字符也是 `.`，数字在此终止 → `INT(1)` `..` `INT(5)`。
4. 十六进制只用于 `INT`；`0x` 后无数字 → E1004。
5. 超出 `int64` → E1004（不静默回绕）。
6. `-` 不属于字面量，`-1` 是 `unary -` 作用于 `1`。
7. `1abc` → E1004。

### 1.5 字符串字面量

```
STR = '"' { CHAR | ESCAPE } '"' | "'" { CHAR | ESCAPE } "'" ;
ESCAPE = "\\" ( "n" | "t" | "r" | "\\" | '"' | "'" | "0" ) ;
```

- 单/双引号等价，无插值。
- 仅 7 种转义；其他 → E1002。
- **不允许跨行**（裸换行 → E1001）。
- 字节存储 + 隐式 NUL；`"你好"` 的 `len` 为 6。

### 1.6 注释

| 形态 | 规则 |
|---|---|
| `-- …` | 到行尾 |
| `--[[ … ]]` | 不嵌套，可跨行，未闭合 → E1003 |

### 1.7 空白与换行

> **换行与空格、制表符完全等价，一律丢弃，不参与任何语法判定。**

后果：语句必须用 `;` 分隔；表达式/参数/元素可任意跨行；DESIGN.md §3.1 的三条"必须同行"规则**全部废止**。

### 1.8 词法错误码

| 码 | 触发 |
|---|---|
| E1001 | 字符串未终止 |
| E1002 | 非法转义 |
| E1003 | 块注释未终止 |
| E1004 | 非法数字 |
| E1005 | 非法字符 |

---

## 2. 语法总原则

> **任何并列关系都必须由显式分隔符表达，绝不依赖排版。**

| 并列对象 | 分隔 |
|---|---|
| 语句 | `;`（块尾可省 1 个） |
| 参数 / 字段 / 实参 / 数组元素 / 映射条目 / 结构体字段 | `,` |
| 块结束 | `end` |
| 分支 | `elseif` / `else` / `end` |

- **统一尾逗号规则**：上述所有 `,` 分隔的列表，**一律允许 1 个尾逗号**，无例外。
- **空语句不合法**：`;;`、块首 `;`、块中 `; ;` → E2003。

---

## 3. 完整 EBNF（46 个产生式）

记法：`=` 定义，`;` 结束，`|` 选择，`{ }` 零或多次，`[ ]` 零或一次，`" "` 终结符。

### 3.1 程序与顶层项

```ebnf
program     = { item } ;

item        = funcdef | externdef | typedef | importdef | moduledef ;

importdef   = "import" STR [ ";" ] ;

moduledef   = "module" NAME { moditem } "end" ;
moditem     = funcdef | externdef | typedef | exportdef ;
exportdef   = "export" funcdef ;

funcdef     = "function" NAME [ typarams ] "(" [ params ] ")" [ ":" type ] block "end" ;
typarams    = "<" NAME { "," NAME } ">" ;
params      = param { "," param } [ "," ] ;
param       = NAME ":" type ;

externdef   = "extern" [ STR ] "fn" NAME "(" [ params ] ")" [ ":" type ] ;

typedef     = "type" NAME [ typarams ] "=" "struct" [ field { "," field } [ "," ] ] "end" ;
field       = NAME ":" type ;
```

- 顶层项自带关键字开头，无需分隔符。
- 返回类型省略即 `void`。
- `import "路径"` 的分号可省；路径相对**发起 import 的文件**所在目录解析，不是相对 CWD。
- 同一文件只展开一次（canonicalize 去重）；环形 import 报 E2001 并打印链路。
- `module NAME ... end` 里的 `function` 默认私有，加 `export` 才对外；块内也允许 `type` 与 `extern`。
- 可见性规则：导出函数保持原名且全局唯一（同名导出报重名）；私有函数编译期改名 `{module}__{name}`，因此不同模块可以各有一个 `helper()`；`main` 永不改名；结构体不参与命名空间，仍全局唯一。
- 顶层（`module` 之外）定义的函数等价于导出，全局唯一。
- 同名遮蔽：顶层用户函数 / `extern` 与内建同名时，用户定义遮蔽内建（见 §1.2）；模块私有函数在模块作用域内遮蔽同名内建，不影响其他模块。
- `type` 只有 `struct` 一种形式（别名已删除），无 lookahead 分歧。
- `typarams`（`<T, U>`）当前为 G1 骨架：只登记类型参数名；泛型函数原型被调用、泛型结构体原型被当作类型用时报 E3022，实例化尚未打开（函数在 G2、结构体在 G3）。空表 `<>` 与未闭合尖括号报 E2001。

### 3.2 类型

```ebnf
type        = base { "[" "]" } ;

base        = "int" | "int32" | "int64" | "float" | "bool" | "string" | "void"
            | "*" ( "void" | NAME )
            | "map" "[" type "," type "]"
            | "chan" "[" type "]"
            | "future" "[" type "]"
            | "shared" "[" type "]"
            | "fn" "(" [ typelist ] ")" [ "->" type ]
            | NAME ;

typelist    = type { "," type } [ "," ] ;
```

约束（checker 执行）：

| 约束 | 规则 |
|---|---|
| 指针 | 仅 `*void` 与 `*结构体名`；无指针算术、无解引用（E3007） |
| `int32`/`int64` | 上下文类型名（不是关键字）；**只允许出现在 extern 签名里**，用于标注 C 侧整数宽度；其他位置报 E3019。语义上等同 `int`，调用处类型归一为 `int` |
| `void` 位置 | 仅作返回类型或 `*void`；不可作参数/字段/元素 |
| `fn` 类型 | 不可作 `T[]` 元素或 `map` 值类型（E3007） |
| `fn(...)->T[]` | `[]` 绑定**返回类型**，即"返回数组的函数" |
| `map` 键 | `K ∈ {int, float, bool, string}`（E3007） |

### 3.3 语句与块

```ebnf
block       = [ statlist ] ;
statlist    = stat { ";" stat } [ ";" ] ;

stat        = localstat | assignstat | callstat | ifstat | whilestat
            | fornumstat | forinstat | parforstat | returnstat
            | "break" | "continue" ;

localstat   = "local" bind { "," bind } [ "=" exp { "," exp } ] ;
bind        = NAME [ ":" type ] ;

assignstat  = lvalue "=" exp ;

callstat    = postfix "(" [ args ] ")" ;

ifstat      = "if" exp "then" block
                { "elseif" exp "then" block }
                [ "else" block ] "end" ;

whilestat   = "while" exp "do" block "end" ;

fornumstat  = "for" NAME "=" exp "," exp [ "," exp ] "do" block "end" ;
forinstat   = "for" NAME { "," NAME } "in" exp "do" block "end" ;
parforstat  = "parfor" NAME "=" exp "," exp [ "," exp ] "do" block "end" ;

returnstat  = "return" [ exp ] ;

lvalue      = NAME { "[" exp "]" | "." NAME } ;
```

要点：

- `assignstat` 只有**单目标单值**：`a = b`。交换必须写临时变量。
- `localstat` 保留多绑定：`local a, b = 1, 2`；绑定数与初值数由 checker 校验。
- `callstat = postfix "(" args ")"`：语句最后一步必须是调用，`ch.close()`、`total.fetch_add(x)` 成立，裸 `a + 1` → E2005。
- `lvalue` 只允许 `NAME` 起头、后接 `[exp]` 与 `.NAME`；不以调用或字面量结尾。
- `for` / `parfor` 的循环变量**不带类型标注**，恒为 `int`。

### 3.4 表达式

```ebnf
exp         = orexp ;

orexp       = andexp { "or" andexp } ;
andexp      = cmpexp { "and" cmpexp } ;
cmpexp      = catexp { ("==" | "!=" | "~=" | "<" | "<=" | ">" | ">=") catexp } ;
catexp      = addexp [ ".." catexp ] ;
addexp      = mulexp { ("+" | "-") mulexp } ;
mulexp      = unary { ("*" | "/" | "%") unary } ;
unary       = ("not" | "-" | "#") unary | postfix ;

postfix     = primary { "(" [ args ] ")" | "[" exp "]" | "." NAME | "?" } ;

primary     = INT | FLOAT | STR | "true" | "false"
            | NAME
            | "(" exp ")"
            | arraylit | maplit | structlit
            | spawncall
            | chanctor | sharedctor
            | closurelit ;

closurelit  = "function" "(" [ params ] ")" [ ":" type ] block "end" ;

spawncall   = "spawn" NAME "(" [ args ] ")" ;
chanctor    = "chan" "[" type "]" "(" exp ")" ;
sharedctor  = "shared" "[" type "]" "(" exp ")" ;

args        = exp { "," exp } [ "," ] ;
```

要点：

- **构造式自带类型**：`chan[int](64)`、`shared[int](0)`。因此 `local total = shared[int](0);` 无需类型注解，`T` 不再依赖期望类型。
- `spawn` 把 `NAME ( args )` 整体吃掉，之后可接后缀链：`spawn f(x).get()` = `(spawn f(x)).get()`。
- `.NAME` 是统一的"字段/方法"入口，由 checker 按接收者类型裁决。
- `[` 在 primary 位置是数组字面量，在 postfix 位置是索引，位置即区分。
- **闭包字面量**（P5）：`function (x: int): int ... end` 出现在表达式位置。语义是按值捕获——自由变量在创建这一刻快照（结构体深拷贝，数组/映射只拷句柄）；捕获后闭包内不可再写回外层。类型写作 `fn(int) -> int`，可以放变量、当参数、当返回值、进数组。
- 闭包不支持自引用递归（拿不到自己的名字）；递归请用具名函数。

### 3.4.1 错误传播运算符 `?`

表达式后缀 `?`：`local v = read_num()?;`，也可写成语句 `f()?;`。它与调用、索引、字段访问同属 postfix 后缀链，写在后缀链最后：`f()?`、`a[i]?`、`x.f?`。

**语义**：

1. 先求值内层表达式；若此时错误槽（`has_error()`）有值，立即从所在函数返回，返回值为该函数声明返回类型的自然零值：

   | 返回类型 | 零值 |
   |---|---|
   | `int` / `int32` / `int64` | `0` |
   | `float` | `0.0` |
   | `bool` | `false` |
   | `string` | `""` |
   | `T[]` | 空数组 |

   错误槽**保持原样不清空**，调用方仍可用 `last_error()` 读到。
2. 所在函数未声明返回类型（过程）时，`?` 等价于提前 `return;`；内层表达式必须是无返回值调用（E3021）。
3. 无错时，整个 `?` 表达式的值就是内层值。
4. 编译期拒绝：
   - 出现在函数体外（顶层、module 体、type 体）→ **E2008**；
   - 函数返回类型为结构体或其他无自然零值类型（`map` / `chan` / `future` / `shared` / 指针 / `fn`）→ **E3020**，不生成垃圾零值；
   - 过程函数中 `?` 作用于非 void 表达式 → **E3021**。
5. 解释档、C 编译档、JIT 三档行为逐字节一致；含 `?` 的函数不进 JIT，整只退回解释执行。

**配套原因码内建 `io_error_code()`（只读，无参）**：返回上次非致命 I/O 失败的原因码，与字符串错误槽（`has_error()` / `last_error()`）配套：

| 码 | 含义 | 对应 errno |
|---|---|---|
| `0` | 无错误 | — |
| `2` | 文件不存在 | `ENOENT` |
| `13` | 权限不足 | `EACCES` |
| `21` | 是目录，不是文件 | `EISDIR` |
| `1` | 其他 I/O 失败 | 其余 errno 归类 |

解释档、默认 C 后端（多段）、`--legacy` 三档返回同一组码；`clear_error()` 同时把原因码清零。

### 3.5 字面量

```ebnf
arraylit    = "[" [ exp { "," exp } [ "," ] ] "]" ;

maplit      = "{" [ entry { "," entry } [ "," ] ] "}" ;
entry       = NAME "=" exp | "[" exp "]" "=" exp ;

structlit   = NAME "{" [ sfield { "," sfield } [ "," ] ] "}" ;
sfield      = NAME "=" exp ;
```

| 写法 | 含义 |
|---|---|
| `[1, 2, 3]` | `int[]` |
| `[]` | 空数组，元素类型由期望类型给出 |
| `{}` | 空映射，键值类型由期望类型给出 |
| `{ a = 1 }` | `map[string, V]`，名字键 |
| `{ ["x"] = 1 }` | `map[K, V]`，任意表达式键 |
| `Point { x = 1, y = 2 }` | 结构体，缺省字段补零值 |
| `Point {}` | 空结构体字面量 |

元素/键值类型统一由**期望类型**给出；无期望类型且无法推断 → E3008。

### 3.6 产生式总览

```
program item funcdef params param externdef typedef field
type base typelist
block statlist stat localstat bind assignstat callstat
ifstat whilestat fornumstat forinstat parforstat returnstat
lvalue
exp orexp andexp cmpexp catexp addexp mulexp unary postfix primary
spawncall chanctor sharedctor args
arraylit maplit entry structlit sfield
```

共 44 个，无省略。

---

## 4. 优先级与结合性

### 4.1 表达式优先级（自低到高）

| 级 | 运算符 | 结合 | 函数 | 语义要求 |
|---|---|---|---|---|
| 1 | `or` | 左 | `parse_or` | `bool × bool → bool`，短路 |
| 2 | `and` | 左 | `parse_and` | `bool × bool → bool`，短路 |
| 3 | `==` `!=` `~=` `<` `<=` `>` `>=` | 左 | `parse_cmp` | 数值/字符串（`==` 另允许 `bool`、`*T`）→ `bool` |
| 4 | `..` | **右** | `parse_cat` | 任意原语自动转 `string` → `string` |
| 5 | `+` `-` | 左 | `parse_add` | 数值；同 `int` 则 `int`，否则 `float` |
| 6 | `*` `/` `%` | 左 | `parse_mul` | 同上；`int` 除零/模零为运行时错误 |
| 7 | `not` `-` `#` | **右** | `parse_unary` | `not: bool`；`-: 数值`；`#: string/array/map` |
| 8 | `(` `)` `[` `]` `.` | 左（后缀链） | `parse_postfix` | — |
| 9 | 原子 | — | `parse_primary` | — |

### 4.2 结合性实例

| 写法 | 解析结果 |
|---|---|
| `a .. b .. c` | `a .. (b .. c)` |
| `1 - 2 - 3` | `(1 - 2) - 3` |
| `a .. b + c` | `a .. (b + c)`（`..` 低于算术，同 Lua） |
| `-a * b` | `(-a) * b` |
| `#arr + 1` | `(#arr) + 1` |

### 4.3 类型语法

| 写法 | 解析 |
|---|---|
| `int[]` | 数组 of int |
| `map[string, int][]` | 数组 of map |
| `fn(int) -> int[]` | 返回 `int[]` 的函数 |
| `chan[int][]` | 数组 of `chan[int]` |
| `*void` | 不透明指针 |

`*` 只吃 `void`/`NAME`；`[]` 只跟在完整 `base` 后；两者不混用。

---

## 5. 消歧规则

### 5.1 语句起始

```
首 token ∈ {local, if, while, for, parfor, return, break, continue,
            extern, type, function}
    → 对应产生式
否则
    e ← parse_postfix_chain()
    若下一 token 是 "="   → assignstat（校验 e 为 lvalue）
    否则                   → callstat（要求 e 以调用收尾，否则 E2005）
```

因为多重赋值已取消，`=` 之后不会再有 `,`，判定只需 1 个 token。

### 5.2 `[` 与 `{` 的身份

| 位置 | 判定 | 结果 |
|---|---|---|
| primary 位置遇 `[` | — | `arraylit`（`[]` 即空数组） |
| postfix 位置遇 `[` | — | 索引 |
| primary 位置遇 `{`，第 2 token 是 `}` | — | 空映射 |
| primary 位置遇 `{`，第 2 token 是 `[` | — | 映射（表达式键） |
| primary 位置遇 `{`，第 2 token 是 `NAME` 且第 3 token 是 `=` | — | 映射（名字键） |
| primary 位置遇 `{`，其他 | — | **E2001**（`{` 不再承担数组） |
| `NAME` 紧跟 `{` | 2-token lookahead | `structlit` |

相比 v1.0，判定表从 5 支降到 2 支，且**不再有"由期望类型决定字面量类别"的歧义**。

### 5.3 `for` 的两种形式

`for` 后读 `NAME`，再看下一 token：

| 下一 token | 形式 |
|---|---|
| `,` 或 `in` | `forinstat` |
| `=` | `fornumstat` |

`:` 不再出现在 `for` 中（类型标注已删），因此 `for i: int = …` → E2001。

### 5.4 `spawn` 的边界

- 语法强制 `spawn NAME ( args )`：`spawn f`、`spawn obj.m(x)` → E2001。
- 优先级等同原子：`spawn f(x).get()` = `(spawn f(x)).get()`。

### 5.5 `.NAME` 的双重含义

| 接收者 | 解释 |
|---|---|
| 结构体 | 字段访问 |
| `chan[T]` | `send` / `recv` / `close` / `is_closed` / `len` |
| `future[T]` | `get` |
| `shared[T]` | `load` / `store` / `fetch_add` / `compare_exchange` |
| 其他 | E3003 |

### 5.6 数字与 `..`

见 §1.4 第 3 条：`1 .. 2` 与 `1..2` 等价，空格不影响切分。

### 5.7 一元 `-` 与 `*`

| 位置 | `-` | `*` |
|---|---|---|
| 操作数前 | 一元取负 | 非法（E2001） |
| 操作数之间 | 减法 | 乘法 |
| 类型位置 | 非法 | 指针前缀 |

---

## 6. 语法层与 checker 层的分界

**归因原则**：只看语法树能判定的归 parser；需要符号表/类型环境/控制流上下文才能判定的归 checker。

### 6.1 语法错误（E2xxx）

关键字位置、括号与 `end` 配对、缺少 `;`、空语句、`{` 用作数组、`for` 带类型标注、`type` 缺 `struct`、`extern` 缺 `fn`、`spawn` 非 `NAME(...)`、赋值目标形状非法、表达式语句非调用收尾。

### 6.2 检查器错误（E3xxx）

名字未定义/重复、类型不匹配、`break`/`continue` 位置、`parfor` 内 `break`/`return`/外部写入、`main` 签名、`extern` 类型限制、指针收敛、`[]`/`{}` 无法推断类型、`fn` 作元素类型、赋值可写性、`.NAME` 成员归属、`local` 绑定数与初值数不符；`?` 用于无自然零值的返回类型（E3020）、过程函数里 `?` 作用于非 void 表达式（E3021）。

---

## 7. AST 规格

节点均带 `pos: { line, col }`。括号表达式不建节点。

### 7.1 顶层与类型

| 节点 | 字段 |
|---|---|
| `Program` | `items` |
| `FuncDef` | `name, params, ret, body` |
| `ExternDef` | `lib: Option<String>, name, params, ret` |
| `StructDef` | `name, fields: Vec<(String, Type)>` |
| `Type` | `Int / Float / Bool / Str / Void / Ptr(Box) / Array(Box) / Map(Box, Box) / Chan(Box) / Future(Box) / Shared(Box) / Fn(Vec<Type>, Box) / Named(String)` |

（`AliasDef` 已随 P-03 删除。）

### 7.2 语句

| 节点 | 字段 |
|---|---|
| `Block` | `stats` |
| `Local` | `binds: Vec<(String, Option<Type>)>, init: Vec<Exp>` |
| `Assign` | `target: LValue, value: Exp` |
| `CallStat` | `call: Exp` |
| `If` | `arms: Vec<(Exp, Block)>, els: Option<Block>` |
| `While` | `cond, body` |
| `ForNum` | `var, lo, hi, step: Option<Exp>, body, parallel: bool` |
| `ForIn` | `vars, iter, body` |
| `Return` | `value: Option<Exp>` |
| `Break` / `Continue` | — |
| `LValue` | `base: String, path: Vec<PathSeg>`；`PathSeg = Index(Exp) \| Field(String)` |

`ForNum` 用 `parallel` 同时表示 `for` 与 `parfor`。

### 7.3 表达式

| 节点 | 字段 |
|---|---|
| `IntLit` / `FloatLit` / `StrLit` / `BoolLit` | 值 |
| `Name` | `String` |
| `Unary` | `op, operand` |
| `Binary` | `op, lhs, rhs` |
| `Call` | `callee, args` |
| `Index` | `base, index` |
| `Field` | `base, name` |
| `ArrayLit` | `elems` |
| `MapLit` | `entries: Vec<(Option<String>, Exp, Exp)>` |
| `StructLit` | `tyname, fields: Vec<(String, Exp)>` |
| `Spawn` | `func: String, args` |
| `ChanCtor` / `SharedCtor` | `ty: Type, arg: Exp` |
| `Question` | `inner: Exp, pos: Pos` |

（`EmptyLit` 已随 P-01 删除。）

---

## 8. 诊断格式

```
文件:行:列: error[Exxxx]: 消息
```

### 8.1 语法错误码（E2xxx）

| 码 | 含义 | 典型触发 |
|---|---|---|
| E2001 | 语法期望不满足 | 关键字位置错、缺 `then`/`do`、`{` 当数组用、`for` 带 `: int`、`chan(64)` 缺类型参数、`spawn` 非 `NAME(...)` |
| E2002 | 缺少 `;` | 两条语句之间没有分隔符 |
| E2003 | 空语句 | `;;`、块首 `;` |
| E2004 | 块未闭合 | 缺 `end` / `then` / `do`，直至 EOF |
| E2005 | 表达式语句非调用 | `a + 1;`、`a, b = b, a;` |
| E2006 | 非法赋值目标 | `f(x) = 1;`、`1 = x;`、`[1,2] = x;` |
| E2008 | `?` 用于函数体外 | 顶层 / module 体 / type 体里写 `f()?` |

### 8.2 示例

```
app.lm:12:14: error[E2002]: 缺少 ';'，实际得到 'local'
app.lm:7:9:  error[E2005]: 表达式语句必须是函数或方法调用
app.lm:3:1:  error[E1001]: 字符串字面量未终止
```

- v1 首错即停，不做错误恢复。
- 错误位置为 `EOF` 时，消息写作 `文件意外结束`。

---

## 9. 对 DESIGN.md 的修订清单

| # | 位置 | 现状 | 应改为 |
|---|---|---|---|
| 1 | §3 关键字表 | 缺 `map` | 补入；并补 `->` 到符号表 |
| 2 | §3.1 换行规则 | 三条"必须同行" | **整节删除**，替换为 §1.7 |
| 3 | §4 EBNF | `"extern" [STR] "function"` | `"extern" [STR] "fn"` |
| 4 | §4 `postfix` | 含 `"{" fields "}"` | 删除；结构体字面量只走 `structlit` |
| 5 | §4 `call` | `NAME "(" args ")"` | `postfix "(" args ")"` |
| 6 | §4 `typedef` | 字段无分隔符 | 字段间加 `,`（尾逗号可选） |
| 7 | §4 `aliasdef` | 有 `type X = T` | **删除**（P-03） |
| 8 | §4 `base` | `"*" type` | `"*" ("void" \| NAME)` |
| 9 | §5.1 类型表 | 含"类型别名"行 | 删除该行 |
| 10 | §7.2 字面量 | `{ "x": 1 }` 冒号写法 | 删除；数组改 `[…]` |
| 11 | §2 全部示例 | 无 `;`；数组用 `{}`；`shared(0)`；`for i: int =` | 见 §9.1 改写 |
| 12 | §10.4 / §10.5 | `shared(0)`、`chan(64)` | `shared[int](0)`、`chan[int](64)` |
| 13 | §8 语句表 | 有 `a, b = b, a` 多重赋值 | 删除（P-06） |
| 14 | §2.1 与 §11.1 | `print` 收 3 个实参，签名只收 1 个 | 二选一：`print` 改变参，或示例拆开 |

### 9.1 改写样例（§2.1 在 v1.1 规则下）

```lumen
-- Hello
local x: int = 42;
local s = "hi" .. "!";
local arr: int[] = [1, 2, 3];
local m: map[string, int] = { a = 1, b = 2 };
local a, b = 1, 2;

function add(p: int, q: int): int
  return p + q
end

function main(): int
  print(add(x, 1));
  print(#arr);
  print(m["a"]);
  print(s);
  for i = 1, #arr do
    print(arr[i])
  end
  return 0
end
```

### 9.2 并发片段在 v1.1 规则下

```lumen
function main(): int
  local total = shared[int](0);
  parfor i = 0, 999 do
    total.fetch_add(i)
  end
  print(total.load());
  return 0
end
```

---

## 10. 已定细节（复核用）

| 编号 | 议题 | 结论 |
|---|---|---|
| S-01 | 空语句 | 不合法（E2003） |
| S-02 | 尾逗号 | 所有 `,` 列表一律允许 1 个 |
| S-03 | 指针 | 仅 `*void` 与 `*结构体名` |
| S-04 | 结构体字段分隔 | 逗号 |
| S-05 | 函数类型作元素 | 禁止 |
| S-06 | 字符串跨行 | 禁止 |
| S-07 | `1.` | 非法 |
| S-08 | 数字溢出 | 报 E1004，不截断 |
| S-09 | `[]` / `{}` | 语义固定为数组 / 映射，类型由期望类型补 |
| S-10 | 括号表达式 | 不建 AST 节点 |
| S-11 | `local` 多绑定 | 保留，绑定数须与初值数相等（不符报检查器错误） |
| S-12 | `type` 顶层项 | 只有 `struct` 形式 |

---

*本规格覆盖词法与语法；类型检查细则、并发语义、运行时行为见 DESIGN.md §5–§12。*