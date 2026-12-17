# lumen —— Lumen 语言实现（Rust 引导版）

按 `Lumen-语法规格.md` **v1.1** 与 `DESIGN-v1.1.md` 实现。零第三方依赖。

## 构建与测试

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cd lumen
cargo build            # 产出 target/debug/lumen
cargo test             # 52 个语法用例 + 9 个示例黄金输出 + 健壮性检查
```

## 用法

```bash
./target/debug/lumen build ../examples/fib.lm -o fib   # 编译为原生可执行文件
./target/debug/lumen build ../examples/fib.lm -o fib --emit-c   # 保留生成的 C
./target/debug/lumen run   ../examples/fib.lm          # 解释执行（标量热函数自动 JIT）
./target/debug/lumen run   ../examples/hello.lm -- a b # 程序参数（get_args）
./target/debug/lumen check ../examples/fib.lm          # 语法检查
./target/debug/lumen parse ../examples/fib.lm          # 只跑词法+语法
./target/debug/lumen version
```

退出码：`0` 成功，`1` 语法/运行错误，`2` 用法或读文件失败，`70` 执行引擎内部 panic。
`main` 的整数返回值即进程退出码（截 8 位）。

## 目录

| 文件 | 内容 |
| --- | --- |
| `src/token.rs` | 34 关键字、25 符号、`Tok`/`Pos` |
| `src/lexer.rs` | 手写字符扫描：数字切分、7 种转义、两种注释、符号最长匹配 |
| `src/ast.rs` | 完整 AST |
| `src/parser.rs` | 递归下降 + 9 级优先级爬升，含全部消歧规则 |
| `src/value.rs` | 运行时值：`int/float/bool/string/数组/映射/结构体`，严格对齐 §5.3 引用语义 |
| `src/interp.rs` | 树遍历解释器 + 20 个内建函数 |
| `src/rt.rs` | C 运行时（boxed 值模型），内联进生成的 main.c |
| `src/codegen.rs` | AST → C 代码生成 |
| `src/main.rs` | CLI 驱动 |
| `tests/grammar.rs` | 27 合法 + 25 非法，校验错误码 |
| `tests/interp.rs` | 示例程序输出与黄金文件逐字节比对 |
| `tests/native.rs` | 双模式一致性：解释器与原生程序输出逐字节比对 |
| `tests/robust.rs` | 全用例逐字节截断/逐字符删除，验证不 panic |

另有 `../selfhost/`（用 Lumen 写的完整编译器，已自举）：
`check.sh` 做前端一致性对照，`bootstrap.sh` 跑完整自举链并断言固定点。

## 已实现的语义要点

- **换行即空白**，语句靠 `;` 分隔，不做 ASI；块尾可省一个 `;`
- **数组 0 基**，`for i = 0, #a - 1` 才是正确遍历写法（DESIGN §2.1 原文示例已修正）
- **期望类型传播**（§5.2 最小版）：`local f: float = 2`、空 `[]`/`{}`、映射缺失键零值
- **结构体值语义 / 数组映射引用语义**：`local q = p` 深拷贝字段，但数组字段共享缓冲
- **短路求值**、整数截断除/取模、`..` 自动转字符串
- `parfor` 在解释器中顺序执行（语义等价，仅少并行）

## 尚未实现（路线图）

| 里程碑 | 内容 | 状态 |
| --- | --- | --- |
| M1 | Lexer / Parser | ✅ |
| M1 | Checker（类型检查 + E3001–E3016） | ✅ |
| M2 | 解释器（单线程全语义） | ✅ |
| M2 | C 后端 + 运行时 → 原生可执行文件 | ✅ |
| M2 | FFI（`extern fn` 经 dlopen/dlsym 真实调用） | ✅（限原语与 string，含 int32/int64 宽度标注） |
| M5 | `spawn`/`future`/`chan`/`shared` 真并行（pthread） | ✅ |
| M5 | `parfor` 自动分块到线程 | ✅ |
| M4 | 自举：词法 / 语法 / 代码生成全部由 Lumen 写成，固定点验证通过 | ✅ |
| M6 | JIT：解释器把标量函数（int/bool/float）编成机器码，其余回退解释 | ✅（Cranelift 0.115，`LUMEN_NO_JIT=1` 可关） |

## 类型检查

```bash
lumen check foo.lm        # 只检查，通过打印 ok
```

`build` 也会先跑一遍类型检查，有错就中止；`LUMEN_NO_CHECK=1` 可跳过。
采用双向检查（期望类型向下传播），所以 `local f: float = 2`、`local a: int[] = []`
这类需要上下文的写法能正确推断。错误码：

| 码 | 含义 | 码 | 含义 |
| --- | --- | --- | --- |
| E3001 | 顶层重名 | E3009 | 条件必须是 bool |
| E3002 | 未定义的名字 | E3010 | 循环外 break/continue |
| E3003 | 类型不匹配 | E3011 | return 与函数返回类型不符 |
| E3004 | 实参个数不对 | E3012 | 变量既无标注也无初值 |
| E3005 | 调用非函数 | E3013 | spawn 目标不是顶层函数 |
| E3006 | 未知字段 | E3014 | 类型没有该方法 |
| E3007 | 下标类型不对 | E3015 | 空字面量缺少上下文 |
| E3008 | 未知类型名 | E3016 | 同作用域重复声明 |
| | | E3017 | parfor 体内改外层变量 |
| | | E3018 | extern 签名含 FFI 不支持的类型 |
| | | E3019 | int32/int64 出现在 extern 签名之外 |

错误会带行列号（语句粒度）：

```
foo.lm: 3:3: error[E3003]: 函数 main: 算术运算需要数值，实际 int 与 string
```

实现方式：`Block` 里用一条与 `stats` 平行的 `poss` 数组记录每条语句的起始 token
位置，不往每个 `Stat` 变体里塞字段，改动面最小。表达式本身仍不带位置，所以错误
定位到「该语句的行列」而非「错的那个 token」。

## 并发

`spawn` 起 pthread，`chan` 是互斥量 + 双条件变量的 MPMC 队列（容量 0 无界），
`shared` 是加锁单元。实测 4 线程归约：墙钟 0.129 s vs 串行 0.331 s，CPU 总时间不变。

`parfor` 把区间按 `cpu_count()` 切成 N 份，循环体提升为独立线程函数，可见变量
按值拷进上下文后每线程再深拷贝一份——**默认隔离**，体内写不到外层变量（检查器
用 E3017 强制）。跨线程累加只能走 `shared`/`chan`。线程数可用 `LUMEN_THREADS` 覆盖。

实测（释放编译，`cell(i)` 每次 400 步内循环）：1 线程 0.776 s、4 线程 0.406 s、
8 线程 0.313 s。这台机器是 4 vCPU，扩展性明显低于线性，属于环境限制而非实现问题。

解释器是单线程：`spawn` 立即执行到结束并返回已完成的 future，`chan` 当无界队列，
空且未关闭时 `recv` 直接报错而不是等待。凡是依赖调度顺序或背压才成立的程序，
只有原生版本能跑对。

## 后端策略（重要取舍）

C 后端采用**带标签值的 boxed 表示**（`{tag, union}`），而不是把 Lumen 类型直接映射成
`int64_t`/`double`。原因：

1. 代码生成不需要类型信息——结构体字段按名字查表，空字面量的零值由期望类型给出；
2. 与解释器的 `Value` 一一对应，**双模式一致性几乎免费**（`tests/native.rs` 逐字节比对）；
3. 自举编译器是批处理程序，正确性远比常数因子重要。

代价是常数因子慢，但已经在收窄：

- 运行时热点函数（`lm_add`/`lm_mul`/`lm_clone`/`Vint` 等 19 个）标为 `static inline`，
  `lm_clone` 对纯标量直接返回，不做堆分配判断；
- 编译参数从 `-std=c11 -O1` 提到 **`-O2`**（`-O3`、`-march=native` 实测无进一步收益）。

效果（`bench/`，4 内核 × 9 门语言，3 次取最小）：`loop` 从 1049 ms 降到 128 ms（8.2×），
`fib(32)` 190→89 ms，`sieve` 231→117 ms，`arr` 124→53 ms。相对 C 从几何平均 28.3× 收到 **9.4×**，
紧循环只差 2.1×，已经快过 Python 3.12 并和 PUC Lua 互有胜负。

剩下的差距在**值的表示**而不是优化档位：手写"形参是 `long long`"的 fib 只要 3.5 ms，
而 boxed 版本 89 ms。第二轮就换成原生表示，见下。

## typed slots：默认后端

```
lumen build app.lm -o app            # 默认就是 typed slots
lumen build app.lm -o app --legacy   # 退回旧的 boxed 后端，仅用于对拍
```

给标量局部变量与形参分配原生 C 变量（`int`→`i64`、`float`→`double`、`bool`→`int`），
只在跨函数边界、进容器、调内建时才装箱。类型来源只有两种：显式标注，或初始化表达式本身的形态
（`local s = 0` 就是 int）。推不出来就退回 `lm_val`，语义完全不变。

产物长这样：

```c
static i64 lm_fn_fib(i64 a0) {
  if (((a0) < (2LL))) return a0;
  return ((lm_fn_fib(((a0) - (1LL)))) + (lm_fn_fib(((a0) - (2LL)))));
}
```

实测（4 基准，见 `bench/BENCH.md`）：`fib` 90→4ms（C 是 3.8）、`loop` 146→61ms（C 60）、
`sieve` 118→57ms、`arr` 56→25ms。前两项已经和 C 持平。

**限制（当前）**：

- 只有 Rust 后端实现了，`selfhost/codegen_part.lm` 还没有——所以自举产物（`lumenc1`/`lumenc2`）
  仍然是 boxed 的，比 Rust 产物慢。固定点只比对两个自举产物的输出，两者都走 Lumen 侧 codegen，
  因此这个不对称不会破坏 `C1 == C2`。
- 数组仍是 16 字节 `lm_val` 的元素，`int[]` 不是 `i64*`。`sieve`/`arr` 剩下的差距在这里。
- parfor 的线程函数是独立 C 函数，看不到外层原生槽位，捕获变量一律按箱值传。
- `bench/fastcmp.sh` 会把 41 个程序用「默认 vs `--legacy`」各编一次做逐字节对拍，改 codegen 后跑一遍即可。

## 调用 C 库（FFI）

```
extern "m" fn sqrt(x: float): float      -- 指定库名（会试 m → libm.so → libm.so.6）
extern fn strlen(s: string): int         -- 不写库名：查当前进程（libc 已在表内）
```

原生模式走 `dlopen` + `dlsym`：每个 extern 在生成的 C 里有一个包装函数，用**声明里的签名**
构造函数指针，再按 ABI 类型逐个转换实参、转换返回值——不做 `void*` 强转调用，避免未定义行为。
符号地址有缓存，循环里调用不会反复 `dlsym`。

```
$ lumen run examples/ffi.lm      # 解释器：走内置表
$ lumen build examples/ffi.lm -o ffi && ./ffi
```

**边界规则**（v1）：

- 只支持 `int` / `int32` / `int64` / `float` / `bool` / `string` / `void`，其它类型（指针、结构体、
  数组、映射、函数类型）由检查器以 **E3018** 拒绝；
- `int` 在边界上是 64 位（`long long`）。C 原型是 32 位 `int` 时（`strcmp`、`abs` 这类）**必须写成
  `int32`**，否则返回值按 64 位读，负数会变成大正数（如 `-1` → `4294967295`）；
- `int32` / `int64` 只是**边界宽度标注**，只能出现在 extern 签名里（放到变量、字段、普通函数上
  报 **E3019**）；调用处的类型仍然是 `int`，两者可直接赋给 `int` 变量；
- `bool` 在边界上是 C 的 `int`（0/1），不是 `_Bool`；
- `float` 形参接受 `int` 实参（与语言内 int→float 拓宽一致）；
- 解释器只模拟了常用数学函数（`sqrt/sin/cos/tan/asin/acos/atan/exp/log/log10/log2/floor/
  ceil/round/trunc/fabs/cbrt/sinh/cosh/tanh`、二元 `pow/atan2/fmod/hypot`）与 `strlen/strdup`；
  表外的 extern 在 `lumen run` 下明确报错，请用 `build` 跑原生；
- Windows 未实现（`dlopen` 系列为 POSIX）。

已知偏差：解释器是单线程的——`spawn` 立即跑完、`chan` 当无界队列（空且未关闭时 `recv` 直接
报错而非等待）、`parfor` 在自举编译器里退化为顺序循环。原生后端这三者都是真线程。