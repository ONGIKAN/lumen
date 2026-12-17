# selfhost —— 用 Lumen 写 Lumen

**状态：自举完成。** Lumen 编译器现在由 Lumen 自己编译，第二代与第三代的产物逐字节相同。

## 怎么复现

```bash
cd lumen && cargo build && cd ..
./selfhost/bootstrap.sh     # 自举链 + 固定点检查 + 9 个示例回归
./selfhost/check.sh         # 前端（词法/语法）与 Rust 版逐行对照
```

`bootstrap.sh` 做的事：

```
Rust 编译器 ──编译──> compiler.lm ──> C1 ──cc──> lumenc1
lumenc1     ──编译──> compiler.lm ──> C2 ──cc──> lumenc2
lumenc2     ──编译──> compiler.lm ──> C3
断言 C1 == C2（146 KB 的 C 源码逐字节相同）
```

## 实测结果

| 检查项 | 结果 |
| --- | --- |
| 自举编译器编译 9 个示例 | 输出与黄金文件逐字节一致 |
| C1 与 C2 | 逐字节相同（146276 字节） |
| lumenc2 与 lumenc3（同名中间文件编译） | 二进制逐字节相同 |
| 编译自身耗时 | 0.116 s（lumenc1，3112 行 C 输出） |

注：直接比对 `lumenc2` 与 `lumenc3` 二进制会差几十字节，原因是 `cc` 把输入文件名写进了符号表（`all1.c` vs `all2.c`）。改用同一文件名编译后完全相同——差异与程序语义无关。

## 文件构成

`compiler.lm` 不是手写的，由 `mk.py` 拼装：

```
parser.lm 的前半（Tok/Node/LP + 全部语法规则）
lexer.lm  的 lex() 及辅助函数
codegen_part.lm（代码生成 + 自己的 main）
        ↓
compiler.lm（1815 行）
```

改任何一个分片后重新 `python3 selfhost/mk.py` 即可。

| 文件 | 作用 |
| --- | --- |
| `lexer.lm` | 词法器，token 流与 Rust 版逐字节一致 |
| `parser.lm` | 语法器，能解析自己（6711 token / 59 个顶层项） |
| `codegen_part.lm` | AST → C，行为对齐 Rust 版 `codegen.rs` |
| `compiler.lm` | 拼装产物，被自己编译的文件 |
| `rt.c` | C 运行时，从 `lumen/src/rt.rs` 抽出，构建时前置 |
| `mk.py` | 拼装脚本 |
| `check.sh` | 前端一致性检查 |
| `bootstrap.sh` | 自举链与固定点验证 |
| `sync_rt.py` | 从 `lumen/src/rt.rs` 同步 `rt.c`（唯一真源是 rt.rs） |

## 表达力上的三个关键手法

Lumen 没有 union、没有闭包、结构体是值类型，写编译器要绕开这三条：

1. **token 用结构体 + kind 整数**：`Tok { kind, text, line, col }`，kind 分
   `0=EOF 1=NAME 2=INT 3=FLOAT 4=STR 5=SYM 6=KW` 六类，符号与关键字靠 `text` 区分。
2. **AST 用统一节点**：`Node { kind, sval, ival, kids }`，`kids` 是 `Node[]`。
   结构体虽是值类型，但数组字段是**引用**，所以 `add(n, kid)` 里的 `push(n.kids, kid)`
   能真正挂到父节点上——这是能建树的前提。
3. **可变状态一律放 1 元数组**：`LP { ts, i: int[] }`、`Cg { ntmp: int[], ind: int[], ... }`。
   结构体按值传参，`x.pos = x.pos + 1` 只改副本；`x.pos[0] = ...` 才改得到。

## 代码生成必须复刻的四个坑

这些都是 Rust 版踩过、自举版原样照抄的：

1. 每个子表达式先落临时变量，否则 C 的实参求值顺序会把副作用顺序打乱；
2. `while` 用 `for (;;) { cond; if (!c) break; }`，条件不能提到循环外
   （条件含短路块时只求值一次就会出错）；
3. `if/elseif` 的条件代码必须落在各自的 `else` 作用域，不能写进上一个分支块；
4. 结构体形参进来就 `lm_clone`，否则 C 里改形参会改到实参。

## 已知取舍

- 后端是 boxed 表示（带标签的动态值），不是 DESIGN 宣称的静态类型映射。
  代码生成因此不需要类型信息，这也是自举能这么快跑通的原因；代价是常数因子。
- C 运行时 `rt.c` 不在自举范围内：它是共享的数据，编译时前置拼接。
  编译器本身（词法、语法、代码生成）已全部由 Lumen 写成。
- `spawn` / `chan` / `future` / `shared` 已支持（与 Rust 版同构）。
- `parfor` 在自举版里**按顺序执行**，不切线程。因为检查器禁止 parfor 体内改外层变量
  （E3017），两种编译方式对合法程序结果必然相同，差异只在性能。
- `extern` 的 FFI 仍未接入（调用时报运行期错误）。
- 改 `lumen/src/rt.rs` 之后必须跑一次 `python3 selfhost/sync_rt.py`，
  否则 `selfhost/rt.c` 会过期——这一步会直接导致自举链里 `cc` 报隐式声明错误。