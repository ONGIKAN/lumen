# Lumen v0.24.0

[![License: MITNC-1.0](https://img.shields.io/badge/license-MITNC--1.0-b31b0f)](LICENSE)
[![Version](https://img.shields.io/badge/version-v0.24.0-17120f)](https://github.com/ONGIKAN/lumen/releases)
[![CI](https://github.com/ONGIKAN/lumen/actions/workflows/ci.yml/badge.svg)](https://github.com/ONGIKAN/lumen/actions/workflows/ci.yml)
[![Website](https://img.shields.io/badge/website-ongikan.github.io%2Flumen-b31b0f)](https://ongikan.github.io/lumen/)

**官网：<https://ongikan.github.io/lumen/>**（性能互动图表、逐内核对照表、源码地图都在里面）

自举的小语言编译器：Rust 写的编译器 + 用 Lumen 自己写的编译器（`selfhost/`），C 后端生成原生可执行文件。

这个版本把解释器搬进了浏览器：解释档整条管线编成 `wasm32-unknown-unknown`，官网首页就能改代码、点运行、看到 stdout / 错误与退出码，跑的和命令行是同一份解释器源码。上一轮把泛型实参推断补到二期，并让「检查」与「编译」不再各说一套：字段访问、结构体字段里的数组下标可以直接当泛型实参传出去，零参泛型构造器在有标注的地方能定出类型参数，`lumen check` 与 `run` / `build` 对同一段代码口径一致；标准库收下第二个泛型容器 `std/queue`；`fetch_add` 类型不符、把非闭包值当闭包调用、闭包类型名三处运行时文案在解释档与两个原生档统一成逐字节相同；设计文档同时把下一轮口径锁死（同名普通函数与泛型原型不许共存，定义层报新码 `E3026`）。

## v0.24.0 新增了什么

**官网能在线跑 Lumen：解释档编成 wasm，浏览器里改代码就能执行。**

- **wasm 运行时（裸 C ABI，零新增构建依赖）**：解释档整条管线——词法、语法、`spawn` 窄检查、单态化、实例化后类型检查、树遍历解释——编成 `wasm32-unknown-unknown`，导出 `lumen_alloc` / `lumen_dealloc` / `lumen_run` / `lumen_result_ptr` / `lumen_version_{ptr,len}`，结果 JSON 固定 `{"stdout","stderr","exit"}`。**不引 wasm-bindgen、不引 wasm-pack、不需要 `wasm-opt` 或 `clang`**。
- **剥离面只有 JIT**：`cranelift` 五个 crate 按 `cfg(not(target_arch = "wasm32"))` 门控，`lib.rs` 在 wasm 下把 `jit` / `jit_rt` 换成桩（`Jit::get()` 恒 `None`、`build()` 恒 `None`），链接期补一个 `clock()` 空实现。**解释器语义一行没改**。
- **宿主能力明确失败，不静默**：`fs` / `net` / `gui` / `time` / `process` 五类原语在浏览器里报 `浏览器内不可用（<桶>）：<原语> 只能在本机 lumen run 下使用`。`process` 桶是实测补的：`sys_pid` / `sys_setenv` / `exit` 在 wasm 上原本会 panic 成 `unreachable`，`env` / `sys_cwd` / `sys_hostname` 原本静默返回空串。
- **官网「在线试用」块**：5 个内置示例一键切换、可改代码再运行，输出区显示 stdout、stderr（红底）与退出码徽章；wasm 进页面即预热；loader / wasm / 清单任一失败走降级横幅，编辑器仍可读可改、不白屏；移动端上下堆叠、按钮全宽；导航加「试用」锚点，站内搜索自动收录。
- **两条 wasm 闸门**：`scripts/wasm-smoke.mjs`（node 直连 C ABI，示例 stdout 与 `web/examples/expected.json` 逐字节比对 + 报错路径 + 三桶桩，进 CI）与 `scripts/wasm-browser-check.sh`（无头 Chromium + CDP，11 条断言 + 三张截图，本机跑）。
- **体积**：`assets/wasm/lumen-web.wasm` **609,619 字节**（约 595 KiB），导入表为空。

本机实跑（无头 Chromium 抓的真输出，示例「入门速览」）：

```
$ 点「入门速览」示例 → 运行
hello, lumen
43
3
1
hi!
1
2
3
exit 0

$ 把源码改成 function main( end 再运行
main.lm:1:16: error[E2001]: 期望标识符，实际得到 关键字 `end`
exit 1
```

## v0.23.0 新增了什么

**泛型实参推断二期：字段和下标能当实参，零参构造器看标注，check 不再和 build 打架。**

- **字段 / 下标表达式可以当泛型实参（G2-infer-2）**：以前 `get(b.value)`、`id(bag.items[1])`、`Box<Box<int>>` 取内层字段这类形状，单态化把表达式推断成 unknown、报 `E3023 类型参数 T 的实参类型无法确定`，而 `lumen check` 同时说 ok（check 绿 / build 红的裂缝）。现在单态化阶段按结构体字段表取回静态类型（泛型实例 `Box<int>` 与**普通结构体** `type Outer = struct inner: int end` 两条路都查得到），穿过「字段 → 字段」「字段 → 数组下标」混合形状照样填得出类型实参，四档输出一致。
- **零参泛型构造器按标注回填**：`function st_new<T>(): Stack<T>` 这种「类型参数只出现在返回位置」的构造器，`local s: Stack<int> = st_new()` 现在能定出 `T = int`（期望类型通道贯通 `process_block → process_stat → process_exp → instantiate`）；`return` 位置同样带期望类型，`function f(): Stack<int> return st_new() end` 也能定出实例；而删掉标注写成 `local s = st_new()` 仍然**必须**报 `E3023`——不猜、不默认成 `int`。
- **check 与 build 不再分裂（三情形口径）**：① 原型从未被调用 → 声明层 `E3023`；② 被调用且有期望类型 → 放行；③ 被调用但没有期望类型、实参也推不出 → `check` / `run` / `build` 同句 `E3023`，不再出现一个绿一个红。回归用例断言错误码与文案片段，不只看非零退出。
- **`std/queue`：标准库第二个泛型容器（新）**：`type Queue<T> = struct items: T[], head: int, tail: int end`，导出 `qn_new` / `qn_push` / `qn_pop` / `qn_peek` / `qn_len` / `qn_empty`。`int` 与 `string` 两个实例同程序共存；写操作返回值语义要接回（`q = qn_push(q, v)`）；空队列上 `qn_pop` / `qn_peek` 先写全局错误槽再按契约返回。**如实登记：非环形实现**——弹出只把槽位写零值、不回收，缓冲长度等于生命周期内累计压入数。示例 `std/examples/queue_demo.lm` 三档输出与 `std/examples/expected/queue_demo.out` 逐字节一致；`Stack<Stack<int>>` 也这一轮补进回归（`stdlib_stack.rs`）。文档见 `docs/std.md` §2.15。
- **运行时文案跨档统一（S41 三处）**：`shared[int]` 上的 `fetch_add("x")` 由「打印值」改成打印类型名——解释档 / fast / legacy 三档都是 `fetch_add 需要 int，实际 string`；把非闭包值当函数调用统一为 `不可调用：<类型名>`（原来是解释档 `不可调用：1`、原生档 `调用了一个不是函数的值`）；解释档 `Value::Func` 的类型名词表「函数」统一为「闭包」，与原生档 `T_FN` 口径一致，`[文件:行]` 定位保留。
- **设计增量（`docs/design/generics.md` §10）**：四条判定收口——① 同名普通函数与泛型原型**禁止共存**，定义层报新码 `E3026`（不做调用点消歧）；② 实例名撞名拆出 `E3027`（`E3023` / `E3025` 只留推断失败与上限）；③ 类型擦除本轮**不做、下一步不排期**（会动 ABI 地基，收益未实测成瓶颈）；④ 给出 G4 分步顺序（`E3026` → `E3027` → 推断二期 → `spawn` 泛型原型）。**注意：`E3026` / `E3027` 只是设计结论，代码尚未实现，仍是下一轮的头号积压项。**

下面是本机实跑（`README` 示例，四档逐字节一致：字段实参 5、嵌套字段 9、零参构造器 0）：

```lm
type Box<T> = struct value: T end
type Stack<T> = struct items: T[], top: int end

function st_new<T>(): Stack<T>
  local items: T[] = [];
  return Stack<T>{items = items, top = 0}
end

function get<T>(x: T): T
  return x
end

function main(): int
  local b = Box<int>{ value = 5 };
  print(to_string(get(b.value)));

  local bag = Box<Box<int>>{ value = Box<int>{ value = 9 } };
  print(to_string(get(bag.value.value)));

  local s: Stack<int> = st_new();
  print(to_string(s.top));
  return 0
end
```

```bash
$ lumen check r23.lm && lumen run r23.lm
r23.lm: ok（类型检查通过）
5
9
0
$ lumen build r23.lm -o r1 && ./r1        # 默认原生后端
5
9
0
$ lumen build --legacy r23.lm -o r2 && ./r2
5
9
0
```

`std/queue` 的用法（摘自上例同仓的 `std/examples/queue_demo.lm`，导入路径相对源文件）：

```lm
import "../queue.lm"

local qi = qn_new(0);        -- 与 std/stack 同构：sample 只承载类型推断，函数体不读
qi = qn_push(qi, 10);        -- 写操作返回新队列，必须接回
qi = qn_push(qi, 20);
print(to_string(qn_peek(qi)), to_string(qn_len(qi)));   -- 10	2
```

S41 那三处文案现在三档同一句（原生档需 `LUMEN_NO_CHECK=1` 才走到运行时分支）：

```bash
$ lumen run f1.lm        # local acc = shared[int] (0);  acc.fetch_add("x");
lumen runtime error: fetch_add 需要 int，实际 string  [f1.lm:3]
$ lumen run f2.lm        # local a = [1];  a[0]();
lumen runtime error: 不可调用：int  [f2.lm:3]
```

> 已知限制（本轮如实登记）：① 期望类型通道覆盖**标注局部**（`local s: Stack<int> = …`）与**`return` 位置**，赋值右侧（`x = st_new()` 这类）还没贯通到单态化；② 跨模块 / `extern` 结构体字段表暂不参与字段推断（同模块的普通与泛型结构体都已覆盖）；③ `std/queue` 非环形，长时间持续 push / pop 时缓冲只增不减；④ 同名普通函数与泛型原型共存的现状未改（`E3026` 是设计结论，代码待下一轮）。四项都记在 `dev/BACKLOG.md`。

## v0.22.0 新增了什么（历史）

**推断不再闹脾气，标准库有了第一个泛型容器。**

- **`std/stack`：标准库第一个泛型容器（新）**：`type Stack<T> = struct items: T[], top: int end`，导出 `st_new` / `st_push` / `st_pop` / `st_peek` / `st_len` / `st_empty`。同一程序里 `Stack<int>` 与 `Stack<string>` 各一份、互不踩；写操作返回更新后的栈（值语义，必须 `s = st_push(s, v)` 接回）。示例 `std/examples/stack_demo.lm` 三档输出与 `std/examples/expected/stack_demo.out` 逐字节一致。
- **负字面量有静态类型了**：`-2` 以前推断不出来，导致同一泛型函数先传 `3`、再传 `-2` 会推出两个实例键、mangle 出同一个名字，报 `E3023 实例化名 take__int 与既有函数冲突`。现在 `Unary(Neg)` 按内层数值类型推断，两次调用共用同一实例。
- **泛型结构体字面量可以直传泛型函数**：`get(Box<int>{ value = 5 })` 以前报 `E3025 未知泛型结构体 Box__int`（已实例化的字面量被当泛型原型查表）；修好之后检查器还会把泛型函数的返回类型按实参回填（`Stack<T>` → `Stack<int>`），所以 `local x = get(Box<int>{…}); x.value` 和 `local si: Stack<int> = st_new(0)` 都不再误报 `E3006` / `E3003`。
- **闭包跨边界两处原生档硬伤（矩阵 S3/S5/S7/S9）**：闭包 env 槽名以前直接用捕获变量原名，撞上 helper 的固定形参 `a` 就 C 编译失败（`'a' redeclared as different kind of symbol`）；现在统一 `cap_<原名>` 前缀。函数返回的结构体落到未标注局部后，字段闭包调用以前落到 `lm_fatal("codegen: 无法识别的成员调用 f")`；现在按被调函数返回类型登记局部类型。矩阵 14 个形状**全部四档一致**。
- **`spawn` 拒绝口径四档统一**：`spawn` 目标是局部闭包而不是顶层函数时，以前 `run` / `jit` 走到运行时才报 `spawn 的目标函数 f 不存在`，`build` 却在编译期报 `E3013`。现在四档都是同一条编译期 `E3013`，stderr 逐字节一致。

下面是本机实跑（`README` 示例，四档逐字节一致）：

```lm
type Box<T> = struct value: T end

function get<T>(b: T): T
  return b
end

function take<T>(xs: T[], n: int): T[]
  local k = n;
  if k < 0 then
    k = 0
  end;
  local out: T[] = [];
  local i = 0;
  while i < k do
    if i < #xs then
      push(out, xs[i])
    end;
    i = i + 1
  end;
  return out
end

function main(): int
  local xs: int[] = [5, 3, 9];
  print(to_string(#take(xs, 3)), to_string(#take(xs, -2)));

  local b = get(Box<int> { value = 7 });
  print(to_string(b.value));
  return 0
end
```

```bash
$ lumen check r.lm && lumen run r.lm
r.lm: ok（类型检查通过）
3	0
7
$ lumen build r.lm -o r1 && ./r1        # 默认原生后端
3	0
7
$ lumen build --legacy r.lm -o r2 && ./r2
3	0
7
```

`std/stack` 的用法（摘自上例同仓的 `std/examples/stack_demo.lm`，导入路径相对源文件）：

```lm
local s = st_new(0);       -- sample 只用来把 T 传给单态化，不会被读取
s = st_push(s, 10);        -- 写操作返回新栈，必须接回
s = st_push(s, 20);
print(to_string(st_peek(s)), to_string(st_len(s)));   -- 20	2
```

> 已知限制（v0.22.0 当时如实登记，现状态见上面的 v0.23.0 段）：① 零参泛型构造器 `st_new<T>(): Stack<T>` 的 `T` 只出现在返回位置、实参侧无从推断，仍报 `E3023`——标准库用「只承载类型推断、函数体不读」的 `sample: T` 形参绕过（**v0.23.0 已补标注回填**，形参保留）；② 字段 / 下标表达式直接当泛型实参（`get(b.value)`）仍报 `E3023`（**v0.23.0 已修**）；③ 嵌套容器 `Stack<Stack<int>>` 三档实测可用，但还没进回归用例（**v0.23.0 已补进 `stdlib_stack.rs`**）。

## v0.21.0 新增了什么（历史）

**泛型从「能算」到「能装东西」：泛型结构体可用，报错不再吐内部名，标准库第一次真的用上泛型。**

- **泛型结构体实例化（G3）**：`type Box<T> = struct value: T end` 现在能构造、能标注、能读写字段。同一程序里 `Box<int>` 与 `Box<string>` 各有一份独立描述符，互不踩踏；支持嵌套实例 `Box<Box<int>>`、带 `T[]` 字段的 `Bag<T>`、实例数组 `Box<int>[]`，泛型函数也能穿过泛型结构体。下面是本机实跑，三档逐字节一致：

```lm
type Box<T> = struct
  value: T,
  tag: int
end

function wrap<T>(v: T): Box<T>
  return Box<T>{ value = v, tag = 0 }
end

function get<T>(b: Box<T>): T
  return b.value
end

function main(): int
  local a: Box<int> = Box<int>{ value = 7, tag = 1 };
  local s: Box<string> = Box<string>{ value = "hi", tag = 2 };
  print(a.value);
  print(s.value);
  print(get(a));
  print(get(s));
  print(get(wrap(9)));
  return 0
end
```

```bash
$ lumen run box.lm
7
hi
7
hi
9
$ lumen build box.lm -o b1 && ./b1        # 默认原生后端
7
hi
7
hi
9
$ lumen build box.lm -o b2 --legacy && ./b2
7
hi
7
hi
9
```

`std/stack` 的用法（摘自上例同仓的 `std/examples/stack_demo.lm`，导入路径相对源文件）：

```lm
local s = st_new(0);       -- sample 只用来把 T 传给单态化，不会被读取
s = st_push(s, 10);        -- 写操作返回新栈，必须接回
s = st_push(s, 20);
print(to_string(st_peek(s)), to_string(st_len(s)));   -- 20	2
```

> 已知限制（本轮如实登记）：把泛型结构体字面量**直接**当实参传给泛型函数（`get(Box<int>{ value = 5 })`）目前推不出类型实参、报 `E3023`；先绑到带标注的局部变量（如上例）即可。这类缺口记在 `dev/BACKLOG.md`。

- **报错说人话**：`function add1<T>(x: T): T return x + 1 end` 加 `add1("s")` 以前报 `函数 add1__string: 算术运算需要数值`，`add1__string` 是编译器内部实例名；现在回显 `add1<string>`（结构体同理 `Box<int>`）。
- **`std/seq`（8 个导出）**：`sq_sum` / `sq_contains` / `sq_index_of` / `sq_reverse` / `sq_take` / `sq_skip` / `sq_min` / `sq_max`——一份泛型代码同时服务 `int[]` 与 `string[]`（`sq_sum` 另支持 `float[]`）。这就是对 `docs/std.md` 里「无泛型，数组工具只能按类型分函数写」那句的正面回答：旧 API 原样保留，泛型版新增。
- **闭包封送形状矩阵**：新增 14 个形状的四档实测矩阵（`lumen/tests/closure_shapes_matrix.rs`）：9 条全档一致并固化为回归用例，5 条缺陷形状登记根因与下一轮修复切法（`docs/design/closure-marshalling.md` §9），本轮 0 条静默错误。
- **新错误码 `E3025`**：泛型结构体类型实参个数不符 / 普通结构体带实参 / 未知泛型结构体 / 实例名冲突 / 实例化超限（64）。裸用泛型结构体仍 `E3022`。
- **工程**：护栏基线因宿主机再次换型（AMD EPYC 9Y24 → Intel 6986P-C）先做同机交替 A/B（wall-clock 最大 +2.6%，CPU 时间最大 ±4.7%）证明零回归后重录。

## v0.20.0 新增了什么

**泛型函数真的能用了；`fmt` 不再把泛型声明打碎；标准库补上日历。**

- **泛型函数单态化（G2）**：`function id<T>(x: T): T` 不再报 `E3022`。编译器按调用点实参类型推断类型实参、克隆函数体、mangle 出实例名（`id__int` / `id__string`），解释档与两个原生后端吃同一份单态化后的程序。同一程序里同一泛型用不同类型调用会各得一个实例；支持多类型参数、`T[]` 形参、泛型调泛型、闭包内调泛型。下面是本机实跑，三档输出逐字节一致：

```lm
function id<T>(x: T): T
  return x
end

function pick<T, U>(a: T, b: U): T
  return a
end

function head<T>(xs: T[]): T
  return xs[0]
end

function main(): int
  print(id(7));
  print(id("hello"));
  print(pick(2.5, "ignored"));
  print(head([10, 20, 30]));
  print(head(["a", "b"]));
  return 0
end
```

```bash
$ lumen run gen.lm
7
hello
2.5
10
a
$ lumen build gen.lm -o g1 && ./g1        # 默认原生后端
7
hello
2.5
10
a
$ lumen build gen.lm -o g2 --legacy && ./g2
7
hello
2.5
10
a
```

  推不出类型实参的形状在**编译期**就拒绝，不产出半吊子代码：

```bash
$ lumen build make_return_only.lm
make_return_only.lm: error[E3023]: 函数 make: 泛型函数 make 的类型参数 T 只出现在返回位置（或未确定的类型上），无法从实参推断

$ lumen build explicit.lm
explicit.lm:6:16: error[E3024]: 显式类型实参 `f<T>(...)` 暂不支持（G2 由实参类型推断实例化，去掉 `<...>`）

$ lumen build add1_bad.lm                 # add1<T>(x) 体内 x + 1，传 string 实例化后检查
add1_bad.lm: 2:3: error[E3003]: 函数 add1__string: 算术运算需要数值，实际 string 与 int
```

  泛型**结构体**仍是 `E3022`（G3 才做）；同名普通函数与泛型函数暂不支持共存（编译期报重复定义，不静默误绑）。

- **`lumen fmt` 不再打碎泛型声明**：G1 之后 `function id<T>(x: T): T` 会被格式化成 `function id < T > (x: T): T`——`fmt` 是验收链里的硬闸门，闸门把合法源码改坏等于让人手工救文件。现在类型位置的 `<>` 紧贴名字、内侧不留空格，比较运算符仍两侧各一空格；`scripts/fmt-check.sh` 加了第 4 条负向自测：泛型样本格式化后必须仍能 `lumen build` 通过。

- **`std/date`（16 个导出）**：`std/time` 只有 CPU 时钟与墙钟毫秒，"日期 / 星期 / 格式化"一直是文档里明写的空白。现在补上 UTC 口径、纯整数运算的一套：

```lm
import "std/date.lm"

function main(): int
  local ms = 1798524000000;          -- 2026-12-29 06:00:00 UTC
  print(dt_format_iso(ms));
  print(dt_weekday_name_cn(ms));
  print(dt_format(ms, "YYYY/MM/DD hh:mm:ss.SSS"));
  print(dt_format_iso(-1));          -- 1970 前也要对
  return 0
end
```

```bash
$ lumen run date_demo.lm
2026-12-29 06:00:00
周二
2026/12/29 06:00:00.000
1969-12-31 23:59:59
```

  API：`dt_is_leap` / `dt_days_in_month` / `dt_days_from_civil` / `dt_year_of` 等 7 个取值 /
  `dt_weekday`（0=周日）/ `dt_weekday_name_cn|en` / `dt_format_iso` / `dt_format`（`YYYY MM DD hh mm ss SSS`）/
  `dt_parse_iso`（失败返回 -1 并写错误槽）。

- **工程**：`.notdef` 形态断言改成相对口径（方框宽高比 + 填充率 + 与同轮真字宽的比例），换机器不再假红；护栏基线因宿主机换型（Intel 6986P-C → AMD EPYC 9Y24）先做同机交替 A/B 证明九内核零回归（±3% 内）后重录。

## v0.19.0 新增了什么

**闭包就叫闭包；后备字体家族可单独配；泛型声明 G1 骨架。**

- **原生档不再把闭包报成「函数」**：`lm_typename()` 的 `T_FN` 原来一律报「函数」，解释档却报「闭包」。这个说法建立在错误前提上——本语言没有函数值（`local g = inc` 报 `E3005`），`T_FN` 只由闭包字面量产生。现在四档（`run` / `build` / `--legacy` / `--interpret`）同一句、逐字节一致。下面是本机实跑：

```lm
function take(f: fn(int) -> int): int
  return ord(f)
end

function main(): int
  local g = function (x: int): int
    return x + 1;
  end;
  print(take(g));
  return 0
end
```

```bash
$ lumen run closure_name.lm
lumen runtime error: ord 需要 string，实际 闭包  [closure_name.lm:2]
$ LUMEN_NO_CHECK=1 lumen build closure_name.lm -o c && ./c
lumen runtime error: ord 需要 string，实际 闭包  [closure_name.lm:2]
$ LUMEN_NO_CHECK=1 lumen build closure_name.lm -o c2 --legacy && ./c2
lumen runtime error: ord 需要 string，实际 闭包  [closure_name.lm:2]
$ lumen run --interpret closure_name.lm
lumen runtime error: ord 需要 string，实际 闭包  [closure_name.lm:2]
```

  内建参数文案的间距口径也统一了：期望类型以 ASCII 开头时空一格（`ord 需要 string`），以中文开头时不空格（`push 需要数组`）；静态 `E3003` 与运行时是同一句：

```bash
$ lumen build push_bad.lm
push_bad.lm: 2:3: error[E3003]: 函数 main: push 需要数组，实际 int
```

- **后备字体家族可配 `LUMEN_GUI_FALLBACK`**：缺字回退原来写死 `sans-serif:lang=zh-cn`、不吃任何配置；现在后备家族单独一个变量，不设即保持原 CJK 匹配链。**没有**把后备绑到 `LUMEN_GUI_FONT`——主字体常常是不含中文的拉丁字体，一绑中文就整片变 `.notdef` 豆腐块（本机 19px 实测：真字包围盒宽 206px，豆腐块 126px）。

```bash
LUMEN_GUI_FONT="DejaVu Sans"                                 # 中文仍出真字，包围盒宽 206px
LUMEN_GUI_FONT="DejaVu Sans" LUMEN_GUI_FALLBACK="DejaVu Sans" # 后备被接管，中文退化为 .notdef，宽 126px
```

- **泛型声明 G1 骨架**：`function id<T>(x: T): T`、`type Pair<T> = struct a: T, b: T end` 能解析、类型参数能登记；本轮不打开实例化，调用泛型函数或把泛型结构体当类型用一律报 `E3022`。已有代码的检查结果与文案一个字节没变。

```bash
$ lumen build generic.lm
generic.lm: 6:3: error[E3022]: 函数 main: 泛型函数 id 尚未实例化（G1 只有骨架，实例化在 G2）
```

- **工程**：GUI 截图测试的竞态修掉了——显示号按进程分配、Xvfb 等 socket、`import` 带硬超时。此前两路 `cargo test` 并行时会撞号并把 `import` 挂死 12 分钟；实测现在单跑 6/6、两路并发各 6/6。

## v0.18.0 新增了什么

**结构体字段里的闭包可直接调用；新增 `std/cli` 命令行参数解析。**

- **结构体字段里的闭包可调用**：v0.18.0 起，结构体字段类型为闭包（`fn(..) -> ..`）时，该字段可被直接调用，参数与返回类型按闭包调用的既有规则检查；原有方法调用（chan / future / shared）行为不变。下面是本机实跑，四档（`run` / `build` / `--legacy` / `--interpret`）输出逐字节一致。

```lm
type Box = struct f: fn(int) -> int end
function main(): int
  local b = Box { f = function (x: int): int
    return x + 1;
  end };
  print(b.f(41));
  return 0
end
```

```bash
$ lumen run closure_field.lm
42
$ lumen build closure_field.lm -o closure_field && ./closure_field
closure_field.lm: ok → closure_field
42
$ lumen build closure_field.lm -o closure_field_legacy --legacy && ./closure_field_legacy
closure_field.lm: ok → closure_field_legacy
42
$ lumen run --interpret closure_field.lm
42
```

- **新增 `std/cli`**：命令行参数解析（`--key=value` / `--key value` / `-abc` / `--` 终止），旗标与位置参数分别归类。API：

```lm
type Cli = struct positionals: string[], flags: map[string, string] end
export function parse(args: string[]): Cli
export function has_flag(c: Cli, name: string): bool
export function flag_value(c: Cli, name: string): string
export function positionals(c: Cli): string[]
```

## v0.17.0 新增了什么

**`lumen fmt` 对坏文件报错；内建参数文案三档同一句话并带实际类型；LSP 补上大纲与折叠。**

- **`lumen fmt` 对坏文件报错**：此前语法 / 词法坏掉的文件会被 `lumen fmt`（含 `--check`）说成「已是规范格式」并退出码 0，格式化闸门对坏文件失明；现在直接报与 `build` / `run` 同一套的错误，退出码 1，且不写回坏文件。多文件时坏文件逐个报错，好文件仍照常格式化，最终退出码 1。

```bash
$ lumen fmt oops.lm
oops.lm:2:9: error[E1001]: 字符串字面量不能跨行   # exit 1，坏文件不写回
```

- **内建参数错误三档同一句话**：类型不符统一为 `<内建> 需要 <期望类型>，实际 <实际类型名>`，取值非法统一为 `<内建>(<实参>) 非法：<原因>`；fast / `--legacy` / 解释档三档逐字节相同，类型名走一张共享词表。例：`ord 需要 string，实际 int`、`ord("") 非法：空字符串`。
- **LSP 大纲与折叠**：新增 `textDocument/documentSymbol`（函数、结构体，字段作为结构体的子节点）与 `textDocument/foldingRange`（函数体、分支、循环、块注释、连续 import 段）；`initialize` 的 capabilities 相应广告 `documentSymbolProvider` / `foldingRangeProvider`。

## v0.16.0 新增了什么

**`std/json` 补上解析侧；`lumen fmt` 修好分支缩进；字符串越界文案三档对齐。**

- **`std/json` 解析侧**：新增 `json_valid` / `json_error` / `json_type` / `json_get_raw` / `json_get_string` / `json_get_int` / `json_get_float` / `json_get_bool` / `json_len` / `json_keys`，路径语法 `a.b[2].c`（根用 `""` 或 `"$"`）。合法串 `json_valid` 为真，`json_error` 返回 `""`；不合法返回「字节偏移 + 原因」一句话。取值按类型解码，路径不存在或类型不符写错误槽并返回承诺零值（string `""`、int `0`、float `0.0`、bool `false`、`string[]` 空表）。既有序列化函数一行未改。
- **解析边界（不夸大）**：解析侧只做合法性校验与路径取值，不构造通用对象模型、不做美化输出；键名步骤按原始字节比对，不支持含 `.` `[` `]` 的键名；嵌套上限 200 层；重复键取最后一次出现，`json_keys` 按首次出现顺序返回去重后的键。

```lm
import "../json.lm"

function main(): int
  local doc = "{\"name\":\"车队\",\"score\":95,\"ok\":true}";
  if json_valid(doc) then
    print(json_get_string(doc, "name"));  -- 车队
    print(json_get_int(doc, "score"));    -- 95
  end;
  return 0
end
```

- **`lumen fmt` 修好 `elseif` / `else` 缩进**：此前格式化后 `elseif` 比 `if` 深一级、分支体反倒与 `elseif` 同层；现在 `elseif` / `else` 与 `if` 同层，分支体相对它们再深一级。缩进口径修好后，格式化工具可以把自家标准库格式化干净。
- **字符串越界文案三档统一**：native 与解释档此前各说一句话；本轮统一为 `字符串越界：下标 N，长度 M`，`char_at` 为 `char_at 越界：下标 N，长度 M`。fast / `--legacy` / 解释档三档逐字节相同，位置带 `[文件:行]`。

## v0.15.0 新增了什么

**GUI 文本字号按真实像素给出，字体家族可换、缺字回退；`std/string` 补上按 UTF-8 码点的 API。**

- **GUI 文本真像素字号**：`gui_text` 的 size 参数现在是真实像素字号（有效 8..96，越界夹紧，`<=0` 取 14）。实测 14 / 19 / 28 三档行高 19 / 26 / 38 px，文本宽度 161 / 219 / 328 px；此前只有小 14 / 大 19 两档。GUI 文本能力走 C 后端界面。
- **字体家族可换**：新增环境变量 `LUMEN_GUI_FONT`（例 `LUMEN_GUI_FONT="DejaVu Sans"`）；不给则走 fontconfig 的 `sans-serif` 匹配链；填一个不存在的家族名不会崩，中文照常出字。输入会剔除 `:` `,` `=` 三个字符。
- **缺字自动回退**：主字体没有的字（如 U+20BB7、U+9F98 这类）自动用 CJK 后备字体画出，不再落成方框 / 空白；字体按字号缓存 8 档，关窗全部释放。
- **`std/string` 按码点 API**：新增 `utf8_len` / `utf8_valid` / `char_substr` / `truncate_chars` / `split_lines` / `replace_all`；此前 `substr` 按字节切，中文串一刀可能切出半个字符，新接口按码点切，不会切碎。既有按字节的函数一个没改，两套并存。

```lm
print(utf8_len("中文"))             # 2（码点数，不是字节数）
print(char_substr("中文abc", 0, 2)) # "中文"
```

- **报错行号三档一致**：`local p = ps[i]` 这类"借用读"的越界，此前 fast 档报使用行、legacy / 解释档报绑定点；现在三档都报绑定点，同一程序三档 `[文件:行]` 逐字节相同。
- **工程健康护栏**：`dev/verify-all.sh` 逐步计时并落 `dev/artifacts/<日期>/timings.json`；新增 `bench/buildtime.sh` 构建耗时护栏（全量 / 增量基线对照，容差 50%）。本机空载基线：全量 release 构建 11.868 s、增量构建 2.543 s（4 核、网络盘；机器指纹不一致会告警）。本轮只加护栏，不构成性能优化承诺。
- **官网无障碍**：页面装饰图标补 `aria-hidden`；终端示例的 Tab 补全 `role=tab` / `aria-controls` / `role=tabpanel` 接线。

## v0.14.0 新增了什么

**运行时与编译档报错补齐行号，边界检查与数组形状锁进回归网。**

- **JIT 出口报错带定位**：`lumen run` 里被 JIT 接手的热函数，整数除零 / 取模零出口在文案后追加 `[文件:行]`，措辞统一为 `整数除以零` / `整数取模零`（此前是 `除法的除数为 0` 且无位置）。数组越界在编译两档与解释档本就带位置，本轮把 JIT 侧的旧文案一并改成 `数组越界：下标 N，长度 M`，不留第二套说法；内存不足仍按分配点报，部分路径（缓冲区扩容、JIT 侧）不带位置。
- **自举编译器报错带行号**：`lumenc` 的「未定义的函数或内建」「未知方法」报错在文件名后补上 `（文件:行）`；行号以源码实际位置为准。
- **回归网收口**：`--safe` 模式下的数组下标边界检查、结构体数组形状一致性纳入回归测试，防止后续改动悄悄放宽或让报错位置退回去。

## v0.13.0 新增了什么

**运行时错误带定位，基准数字按空载复跑修正。**

- **运行时错误定位**：编译档与解释档的运行时失败统一在原文案后追加 `[文件:行]`，例如 `lumen runtime error: 数组越界：下标 5，长度 3  [main.lm:12]`；原文案一字未改，只补位置信息。
- **LSP 传递依赖与引用查找**：`[deps]` 传递依赖根接到 LSP 解析，补全与跳转定义按层序展开间接依赖；新增 `textDocument/references`，跨 import 文件返回引用位置。
- **标准库排序与测试**：`std/sort.lm` 提供 `sort_int` / `sort_float` / `sort_str` / `bsearch_int`；`std/test.lm` 提供 `assert_true` / `assert_eq_int` / `assert_eq_str` / `test_summary` / `test_exit`。
- **护栏口径修复**：v0.12.0 收工时护栏报 `arr` 慢 299%、`struct` 慢 409%；同会话交替 A/B（v0.6.0 vs v0.12.0 编译器，同一份内核源码，各 5 次取中位数）证明九内核零回归，`arr` 快 10%、`struct` 快 30%。根因是基线记在了 7 个 agent 同时编译的负载档（`arr` / `struct` 为访存带宽敏感内核）。修法不是重录了事：`bench/guard.sh` 现在每次运行都跑一个固定的内存带宽探针，把 `probe_ms` / `cpu_model` / `nproc` / `loadavg` 记进 `baseline.json`；读数与基线机器状态不一致时直接告警「本次读数不可比」，`--strict-state` 更进一步直接 `exit 2`。仓库里这份基线是在合并完成后、机器空载时重录的（带指纹）。

## v0.12.0 新增了什么

**把上一版当场可见的窟窿补上，让人能真的用中文写界面。**

- **编译正确性**：跨模块 `local r: Res;` 这类未初始化结构体局部变量，之前卡在 C 侧符号缺失（`lm_fld_Res` 未声明）+ 参数不匹配（`lm_st_new` 旧三参化石调用对不上现签名），三档都过不了；现在解释 / JIT / C 原生三档全部编得过、跑出零值。
- **构建缓存口径统一**：`--legacy` / `--emit-c` 单 TU 构建不再只按 mtime 判新旧，接入与多段路径同口径的 manifest 缓存（源码哈希 + 运行时哈希），修掉「改了运行时、单 TU 不重编」；manifest 损坏或版本不符一律全量重建。
- **工具链对齐**：LSP 的 import 解析接上 `[deps]` 依赖根，与 `loader::load_with_deps` 同口径，编辑器里跨工程能跳转定义、补全。
- **GUI 中文文本（Xft，可选，缺失回退）**：GUI 文本走 Xft（libXft + freetype + fontconfig）可选后端，中文与任意 UTF-8 文本都能渲染成抗锯齿字形；Xft / fontconfig 缺失时自动回退到原 X11 核心字体路径，不崩、不报错退出。上一版核心字体路径「只支持 ASCII」的限制随之取消。

## 上一版内置框架（GUI / 网络 / 系统）

- **编译内置原语 36 条**：GUI 13 条（`gui_open/fill/stroke/line/circle/text/present/poll/size/should_close/…`，X11 在首次开窗时 `dlopen`，没装 X11 的机器照样编译）、网络 8 条（`net_listen/accept/connect/send/recv/close/timeout/peer`）、系统 14 条（`sys_mkdir/list/size/mtime_ms/cwd/sleep_ms/mono_ms/pid/hostname/setenv/timefmt/…`）、`append_file_ok`。三档（解释 / JIT / C 原生）同表同语义：失败写错误槽、不 fatal。
- **10 个语言侧框架模块**：`std/gui.lm`（窗口/事件/主题/图表）、`std/widgets.lm`（9 个即时模式控件）、`std/net.lm` + `std/http.lm`（HTTP/1.1 服务端 + 客户端）、`std/path.lm`、`std/log.lm`、`std/config.lm`、`std/rand.lm`、`std/task.lm`（周期调度 + 线程池）、`std/app.lm`（应用容器）。
- **三个演示应用**：`apps/widget-gallery`（控件画廊，截图见 `apps/widget-gallery/shots/`）、`apps/http-lab`（路由/静态文件/畸形请求实验室）、`apps/consoled`（一个进程里同时跑 HTTP 服务 + GUI 实时看板 + 采样线程的「超大型服务」）。
- **一键验收**：`dev/verify-framework.sh`（编译全部演示 + 断言式自测 + Xvfb 截图做像素统计断言 + curl 断言 + 静态目录逃逸防护）。
- **四个真 bug，都是本轮实测逼出来的**：`read_file` 读 `/proc` 这类 `st_size==0` 的伪文件恒为空；错误槽跨调用粘滞导致「日志读成功被当失败」；`substr` 严格越界让日志行变空串；**增量编译缓存没把运行时头纳入哈希**——改运行时 `static inline` 内建后模块 `.o` 命中旧缓存，改了却「没生效」。详见 `docs/CHANGELOG.md`。

文档：`docs/framework.md`（设计、原语表、模块、约束、验收证据）、`docs/std.md`（函数清单）。

## 快速开始

```bash
cd lumen
cargo build --release
./target/release/lumen run ../examples/hello.lm
./target/release/lumen build ../examples/fib.lm -o fib && ./fib
```

新建一个最小工程（生成 `lumen.toml`、`src/main.lm`、`.gitignore`）：

```bash
./target/release/lumen new myapp
cd myapp
../target/release/lumen build && ./myapp
```

多文件：

```bash
./target/release/lumen build a.lm b.lm -o app
```

有 `lumen.toml` 时可以不带文件名：

```bash
cd ../demo
../lumen/target/release/lumen build   # 读 [build] entry，产物名取 out
./demo
```

## v0.10.0 新增了什么

| 能力 | 试一下 |
|---|---|
| 新内建 `io_error_code()`：I/O 失败原因可辨别——文件不存在、权限不足、是目录、其他失败各有独立原因码，`std/fs` 的报错文案按原因分级，不再一律说「文件不存在」；无错误时返回零值 | 对不存在的路径、目录、无权限路径分别做 I/O，读 `io_error_code()` 对照原因码 |
| LSP `hover` 跨 import：结构体定义在被 `import` 的文件里（含传递 import）时，`p.x`、`a[i].x`、`f().x` 字段链也能给出真实类型；拿不到仍显示「未知类型」，不臆测 | LSP 客户端里悬停一个跨文件结构体的字段访问 |
| 闭包 env 生命周期：设 `LUMEN_JIT_ENV_STATS=1` 统计 env 缓冲的分配 / 释放次数；「闭包字面量直接调用」这一可证明安全的形状在调用返回后立即释放 env 缓冲；其余逃逸形状保持现有口径 | 带 `LUMEN_JIT_ENV_STATS=1` 跑直接调用闭包的用例，对照分配与释放计数 |

## v0.9.0 新增了什么

| 能力 | 试一下 |
|---|---|
| 新内建 `time_ms(): int`：返回 Unix 纪元毫秒（墙钟），量墙上真实经过的时间；默认 C 后端、`--legacy`、自举编译器三侧都支持 | 在 Lumen 源码里调 `time_ms()`，和 `clock()` 的 CPU tick 对照看 |
| `std/time.lm` 加墙钟三件套：`wall_now()` / `wall_ms_since(t0)` / `wall_elapsed_str(t0)`，耗时格式定死为 `S.MMMs`（如 `1.234s`）；原有 `now_sec` / `ms_since` / `elapsed_str` 不动，仍是 CPU 时钟 | 对照下面「CPU 时钟 vs 墙钟」的示例，分别跑忙等与等待场景 |
| 解释档（`lumen run` 纯解释路径）补齐 `extern clock()` 时钟源：进程 CPU tick 解释档也能取到，三档计时口径对齐 | 解释档跑一段忙等后读 `clock()`，与编译档输出对照 |
| 闭包 JIT 阶段三：闭包体内可以再调用同作用域的其他闭包（嵌套句柄调用），不再退回解释；未被引用的闭包不再生成合成入口 | `LUMEN_JIT_DEBUG=1` 跑同作用域互相调用的闭包用例，`docs/JIT-CLOSURE.md` 有阶段表 |
| LSP hover 语义补齐：`f().x`、`arr[i].x`、`map[k].x`、数组 / 映射字面量元素类型、块级遮蔽与闭包形参遮蔽都能给出类型；拿不到仍是「未知类型」 | LSP 客户端里悬停一个 `arr[i].x` 字段访问，以及被遮蔽后的局部 |

### CPU 时钟 vs 墙钟

`clock()` 是 CPU 时钟 tick：只算进程占用处理器的时间，进程在等待 I/O、挂起睡觉时不计入；`time_ms()` 是墙钟：从 Unix 纪元到现在的毫秒数，量的是墙上真实经过的时间。`std/time.lm` 两组 API 分别对应这两个时钟：

```lm
import "../time.lm"

function main(): int
  -- CPU 时钟：进程占用的 tick，适合量一段忙等
  local c0 = now_sec();
  -- 墙钟：Unix 纪元毫秒，适合量真实经过的时间
  local w0 = wall_now();

  local s = 0;
  local i = 0;
  while i < 200000 do
    s = s + i;
    i = i + 1
  end;

  print("cpu: " .. elapsed_str(c0))          -- 例如 0.005s
  print("wall: " .. wall_elapsed_str(w0))    -- 例如 0.006s
  print("time_ms = " .. to_string(time_ms()))
  return 0
end
```

- `now_sec` / `ms_since` / `elapsed_str`：CPU 时钟（`clock()` tick）。
- `wall_now` / `wall_ms_since` / `wall_elapsed_str`：墙钟（`time_ms()` 毫秒）。
- 给等待外部事件的代码算超时，用墙钟；评估一段计算本身烧了多少 CPU，用 CPU 时钟。

## v0.8.0 新增了什么

| 能力 | 试一下 |
|---|---|
| `lumen lsp` 支持 `textDocument/hover`：变量 / 形参显示类型，函数显示签名与返回类型，内建显示文档，结构体类型显示字段摘要，`p.x` 这样的字段访问显示字段类型；空白处返回 `null` | LSP 客户端里悬停 `builtins.rs` 里的任何一个内建名或自己写的结构体字段 |
| 内建名单**真正**只剩一张表：`BuiltinSig` 带上 C 符号名，`codegen` 与 `jit` 不再各手抄一份 27 条名单，`builtins_table` 还会核对每个 C 符号在 `rt.rs` 里真有定义 | `grep -rn "BUILTIN_NAMES\|builtin_c_name" lumen/src`，再跑 `cargo test builtins_table` |
| 修掉 `--legacy` 结构体数组的真缺陷：`local a: Point[] = []; push(a, …)` 之前运行时 SIGSEGV（退出码 139），现在三档一致；compact 结构体数组布局只留给 `--legacy` 之外的默认后端 | `lumen/tests/struct_array.rs`（8 种形状，含空字面量起步与结构体字段里的空数组） |
| 三个非致命文件内建的错误文案三档逐字节一致（去掉解释档的 `(os error N)` 尾缀），`last_error()` 拿去日志不再因后端不同而变 | `lumen/tests/fs_error_text.rs` |
| `scripts/package.sh` 有真闸门：非 Linux / 非 x86_64 / 无网 / 缺 `gh` / 工作树脏 / `--tag` 与 HEAD 不一致，各自专用诊断并退出非 0，不静默跳过 | `bash scripts/package.sh --help`，再试试 `--tag v9.9.9` |
| 官网站内搜索（纯前端、零外链、`/` 聚焦、↑↓ 选择、Enter 跳转、Esc 关闭）+ skip-link / `aria-current` 无障碍收口 | 打开官网按 `/` 搜「自举」 |

验收基线：`cargo test` 全绿（121 项）、自举固定点成立、`verify.sh` 21/21、对拍 55 个零问题、护栏九内核不超阈值。

## v0.7.0 新增了什么

| 能力 | 试一下 |
|---|---|
| 三个非致命文件内建：`read_file_ok` / `write_file_ok` / `file_exists`。I/O 失败返回 `""` / `false` 并写 `last_error()`，不再直接把进程带走 | 往不存在的目录 `write_file_ok`，看返回 `false` 与 `last_error()` |
| `std/fs.lm` 真正返回失败：`write` / `append` 返回 real `bool`，`exists` 改走 `stat`（不再借 `exec("test -e …")`，路径含单引号也能用） | `std/examples/fs_demo.lm`，以及 `lumen/tests/fs_ok.rs` 的三档比对 |
| `lumen lsp` 增量文档同步（`textDocumentSync = 2`）：带 range 的编辑按 UTF-16 码元换算，中文 / emoji / CRLF 都对，越界 range 不崩 | 在 LSP 客户端里连续编辑中文或 emoji 行，补全结果与全量替换一致 |
| 闭包进 JIT 第二阶段：捕获 `int` / `bool` / `float` 的闭包（按声明时快照）进机器码；捕获容器、闭包进容器、跨函数传递仍安全退回解释 | `LUMEN_JIT_DEBUG=1` 跑 `lumen/tests/jit_closure2.rs` 的用例，`docs/JIT-CLOSURE.md` 有阶段表 |
| 性能护栏换稳健口径：每内核 5 子轮 × 3 次、子轮取最小再取中位数；25% 硬门槛不动，高方差内核（`struct` / `arr`）标注上抬带与 CV | `./bench/guard.sh`，口径见 `bench/BENCH.md` |
| 仓库清理：删掉误提交的旧副本 `lumen/src/lib.rs.orig`（v0.4.0 时代的残留，无任何引用） | `git ls-files lumen/src` |

验收基线：`cargo test` 全绿（109 项）、自举固定点成立、`verify.sh` 21/21、对拍 55 个零问题、护栏九内核不超阈值。

## v0.6.0 新增了什么

| 能力 | 试一下 |
|---|---|
| `bool[]` 元素读写三档打通（读 / 写 / `push` / `#b` / 遍历 / 越界文案全对齐），`std/map.lm` 的 `used` 槽回到原生 `bool[]` | `lumen run` / `lumen build` / `lumen build --legacy` 跑 `lumen/tests/barr.rs` 里的用例 |
| `[deps]` 传递性依赖：依赖自己的 `lumen.toml` 也读，环报错给出完整路径 | 造 A→B→C 三级工程，A 里 `import` C 的模块 |
| 标准库第三批：`std/fs.lm`（读 / 写 / 追加 / 存在 / 拼接 / 切行）、`std/time.lm`（CPU 计时） | `std/examples/fs_demo.lm`、`time_demo.lm` |
| 内建名单单一来源（`lumen/src/builtins.rs` 一张表），加内建漏实现会被测试抓住 | `cargo test builtins_table` |
| 零捕获闭包进 JIT（有捕获 / 跨函数传递仍安全退回解释） | `LUMEN_JIT_DEBUG=1` 下跑零捕获闭包用例，`docs/JIT-CLOSURE.md` 有阶段划分 |
| 多段编译 extern 包装去重（多模块 + `extern fn` 不再 `multiple definition`） | 两个模块的程序里调 `extern fn clock()` 后 `lumen build` |
| 全量验收接入性能护栏（`SKIP_GUARD=1` 可跳过但会明写跳过） | `./dev/verify-all.sh` |

验收基线：`cargo test` 全绿（98 项）、自举固定点成立、`verify.sh` 21/21、对拍零问题、护栏不超阈值。

## v0.5.0 新增了什么

| 能力 | 试一下 |
|---|---|
| 用户定义可遮蔽内建函数（两档口径统一，`std/string.lm` 的 `len`/`substr` 因此一致） | 自定义 `function substr(...)` 后 `run` / `build` 两档输出一致 |
| 标准库第二批：`std/map.lm`（string→int 哈希表）、`std/set.lm`、`std/json.lm` | `std/examples/map_demo.lm`、`set_demo.lm`、`json_demo.lm` |
| `lumen lsp` 重命名与范围格式化 | LSP 客户端里 `F2` 改名、选中几行格式化 |
| `lumen.toml` 的 `[deps]` 路径依赖 + 落盘增量 manifest | 工程里写 `[deps]` / 看 `.lumen-build/<out>/manifest.json` |
| 性能护栏 `bench/guard.sh`（超阈值 exit 1） | `./bench/guard.sh`、`./bench/guard.sh --update` |

验收基线：`cargo test` 全绿（83 项）、自举固定点成立、`verify.sh` 21/21、对拍零问题、护栏不超阈值。

## v0.4.0 新增了什么

| 能力 | 试一下 |
|---|---|
| `?` 短路错误传播：错误槽非空则按返回类型零值提前返回，错误槽保留给调用方 | `examples/` 之外看 `grammar-tests/valid/v32_question.lm` |
| `lumen fmt` 行内空格规范化（幂等、`--check` 语义不变） | `./target/release/lumen fmt ../examples/sort.lm --check` |
| `lumen lsp` 补全 + 跳转定义（关键字/内建/函数/类型/局部，跨 import 文件） | 任意 LSP 客户端接 `lumen lsp` |
| 标准库 `std/`：math / string / list（字节语义，无泛型所以按类型分函数） | `docs/std.md`、`std/examples/` |
| `lumen new <name>` 生成可构建工程 | `./target/release/lumen new foo` |
| CI（Linux 全流程 + Windows 编译冒烟）与发行打包 | `.github/workflows/ci.yml`、`scripts/package.sh` |

验收基线不变：`cargo test` 全绿（52 项）、自举固定点成立、`verify.sh` 21/21、对拍零问题。

## v0.3.1 修了什么

三项，都是压测工程 tbox（22528 行 / 131 编译单元）顶出来的问题：

| 问题 | 现象 | 修法 |
|---|---|---|
| 编译档数组字面量读错数据 | `local a = [7,8]` 打成 `[1,7]` | 字面量按元素类型推断表示 + 调用点传形参类型 + 形参/局部入口做表示归一化 |
| 解释档字符串拼接会丢字节 | 逐字节重建中文，12 字节变 36 字节 | `..` 改按原始字节拼接，与 C 后端一致 |
| 改公共类型全量重编 | 改一个字段重编 130 个、80.9 s | 结构体描述符只在定义模块生成，其余模块出 `extern`，降到 2 个、3.5 s |

## P0–P6 工程阶段一览

| 阶段 | 能力 | 试一下 |
|---|---|---|
| P0 | 多文件输入 | `lumen build a.lm b.lm -o app` |
| P1 | `import` + 依赖图 | `examples/` 与 `demo/src/main.lm` |
| P2 | 分单元编译 + 增量 | `build --verbose` 看"重编 N，命中缓存 M" |
| P3 | `module ... end` + `export` | `demo/src/util.lm` 两个模块各有 `helper()` |
| P4 | 可恢复错误槽 | `set_error` / `last_error` / `has_error` / `clear_error` |
| P5 | 闭包 | `demo/src/main.lm` 的高阶函数与循环建闭包 |
| P6 | 工程化 | `lumen.toml`、`lumen fmt`、`lumen lsp` |

## 目录

```text
lumen/            编译器（Rust）：src/ 是全部实现
  src/lexer.rs    词法
  src/parser.rs   语法（含 import / module / 闭包）
  src/loader.rs   import 展开 + 依赖图 + 循环检测
  src/names.rs    模块私有函数改名（{mod}__{name}）
  src/checker.rs  类型检查
  src/interp.rs   解释执行
  src/jit.rs      JIT（闭包不走这里）
  src/codegen.rs  C 后端
  src/rt.rs       C 运行时（split_rt 切成 lm_rt.h + rt.c）
  src/toml.rs     lumen.toml 解析
  src/fmt.rs      lumen fmt
  src/lsp.rs      lumen lsp
selfhost/         用 Lumen 写的编译器 + 自举脚本
examples/         21 个示例程序（verify.sh 双档比对的对象）
std/              标准库：math / string / list（第一批）、map / set / json（第二批，json 为序列化 + 解析）、fs / time（第三批，见 docs/std.md）
grammar-tests/    语法用例：valid 33 / invalid 30
tests/cases/      编译版端到端用例
bench/            基准（BENCH.md 数据说明；guard.sh 是带基线的性能护栏，baseline.json 为实测基线）
docs/             使用手册、路线图与实施记录
demo/             lumen.toml 演示工程
verify.sh         一键验收
index.html        官网（单文件，字体在 assets/fonts/misans/ 自托管）
```

## 验收

```bash
cd lumen && cargo test      # 单元 + 集成
./selfhost/bootstrap.sh     # 自举固定点：产出与原编译器完全一致
./bench/fastcmp.sh          # 默认后端 vs --legacy 逐字节对拍
FAST=1 ./verify.sh          # 21 个示例双档比对
```

v0.8.0 实测（2026-12-19，4 核云主机）：cargo test 121 项全绿、自举固定点一致、对拍 55 个零问题、verify 21/21、护栏九内核不超阈值。

## 已知边界

- 闭包按值捕获，不支持自引用递归；捕获 `int`/`bool`/`float` 的闭包可进 JIT（按声明时快照），阶段三起同作用域闭包之间的嵌套句柄调用也进机器码；捕获容器、存进容器、跨函数传递的仍自动退回解释（结果一致）。
- **结构体字段顺序是 ABI**：加字段只能追加在末尾，插在中间会让所有引用该类型的模块重编。
- 导出函数名仍全局唯一，命名空间只隔离私有实现。
- 错误处理是"字符串槽 + 手动判断"：支持 `?` 短路传播（出错即按返回类型零值提前返回，错误槽不清空，调用方仍可读），无异常机制。
- 没有泛型、没有线程安全的数据竞争检测、Windows FFI 未实现。
- `lumen fmt` 行内规范化只覆盖 lexer token 能定位的位置，覆盖不全的行整行跳过；不重排注释内容；语法 / 词法坏掉的文件报错退出 1，不写回原文件。
- `lumen lsp` 提供补全、跳转定义、重命名、范围格式化、悬停提示（hover）、大纲（`documentSymbol`）、折叠（`foldingRange`）与诊断，已支持增量文档同步（`textDocumentSync = 2`，按 UTF-16 码元换算）；增量编辑仍会整文档重解析，还没有增量 AST；跨文件重命名只覆盖已 import 的导出函数。hover 是词法层推断：`f().x`、`arr[i].x`、`map[k].x` 这类调用 / 下标取字段、数组与映射字面量元素类型、块级遮蔽与闭包形参遮蔽已能给出类型；结构体定义在被 `import` 的文件里（含传递 import）时，`p.x`、`a[i].x`、`f().x` 字段链也能给出真实类型；推不出的直接写「未知类型」，不猜。
- 紧凑结构体数组（SARR 槽位布局）只在默认 C 后端启用；`--legacy` 单 TU 一律走通用装箱数组，所以同样的结构体数组程序在 `--legacy` 下能跑但更慢——这是 v0.8.0 修掉 `--legacy` 段错误的代价，换来的是两侧语义一致。

详见 `docs/Lumen-使用手册.md` 第 18 章与 `docs/ROADMAP.md` 的「实施记录」。

## 开源协议

MIT + NO CLAUDE License (MITNC-1.0)，见 [LICENSE](LICENSE) 与 [NOTICE](NOTICE)。官网自托管的 MiSans 字体来自
[`misans`](https://www.npmjs.com/package/misans)（第三方，同样 Apache-2.0）。
