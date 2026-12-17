# Lumen 语法测试用例集

对照《Lumen 语法规格 v1.1》的 44 个产生式与 E1xxx / E2xxx 错误码编制。**只测语法层**，不测类型检查。

## 怎么用

每个 `.lm` 文件首行是一条注释，harness 可直接解析：

```
-- expect: accept
-- expect: reject(E2001)
```

建议 harness 直接调用 `parse_program(src)`，不要走 `lumen check`——因为 `valid/` 只为验证语法，个别片段保留了未定义符号以隔离语法层。

```
valid/    32 个，期望解析成功
invalid/  27 个，期望在 E1001–E2005 之一处失败
```

比对时只看**错误码**，不比对错误消息文本（消息措辞属实现自由）。`invalid/` 每个文件只构造一个错误，且放在最前，保证"首个错误"就是期望码。

## 清单

### valid/

| 文件 | 覆盖点 |
|---|---|
| `v00_empty_program.lm` | `program` 允许零个顶层项 |
| `v01_hello.lm` | `funcdef` / `params` / `param` / `block` / `statlist` / `localstat` / `callstat` / `fornumstat` / `returnstat` / `arraylit` / `maplit` / `postfix` / `args` |
| `v02_struct.lm` | `typedef` / `field` / `structlit` / `sfield`，含 `type Empty = struct end` |
| `v03_extern.lm` | `externdef` 带库名、`*void` 参数 |
| `v04_extern_fnptr.lm` | `typelist`、`fn` 类型作 extern 参数 |
| `v05_types.lm` | `base` 的 `map` / `chan` / `future` / `shared`，后缀数组叠加 |
| `v06_fn_type.lm` | `fn` 类型取值与调用 |
| `v07_ptr.lm` | `*void` 与 `*结构体名` 两种指针形态 |
| `v08_assign.lm` | `assignstat` / `lvalue`：索引、键、字段、组合路径 |
| `v09_control.lm` | `ifstat`（含 `elseif`/`else`）、`whilestat`、`break`、`continue` |
| `v10_fornum.lm` | `fornumstat` 三种形态（无步长 / 正 / 负） |
| `v11_forin.lm` | `forinstat` 单变量与双变量 |
| `v12_parfor_shared.lm` | `parforstat` / `sharedctor` / `fetch_add` / `load` |
| `v13_operators.lm` | 全部二元与比较运算符、`..` |
| `v14_spawn.lm` | `spawncall`、`future` 类型、`.get()`、`spawn f(x).get()` 链 |
| `v15_chan.lm` | `chanctor` 有界/无界、`send`/`recv`/`close`/`is_closed`/`len` |
| `v16_literals.lm` | `arraylit` 嵌套与空数组、`maplit` 两种 `entry`、统一尾逗号 |
| `v17_empty_blocks.lm` | 四种结构的空块体 |
| `v18_free_newlines.lm` | 整段程序写在一行——验证换行等同空白 |
| `v19_multidecl.lm` | `localstat` 多绑定（保留能力）、`bind` 带注解 |
| `v20_numbers.lm` | `1..5` 切分、十六进制、指数、小数 |
| `v21_strings.lm` | 七种转义、单双引号、空串 |
| `v22_comments.lm` | 行注释、跨行块注释、语句间块注释 |
| `v23_no_spaces.lm` | 记号间无需空格 |
| `v24_unary_chain.lm` | 一元运算符右结合链、`#` 作用于括号表达式 |
| `v25_struct_with_containers.lm` | 结构体字段为 map / 数组 |
| `v26_nested_call.lm` | 实参嵌套调用、括号表达式 |

### invalid/

| 文件 | 期望 | 触发点 |
|---|---|---|
| `e1001_unterminated_string.lm` | E1001 | 字符串内裸换行 |
| `e1002_bad_escape.lm` | E1002 | `\q` |
| `e1003_unterminated_block_comment.lm` | E1003 | `--[[` 未闭合 |
| `e1004_number_trailing_dot.lm` | E1004 | `1.` |
| `e1004_number_bad_hex.lm` | E1004 | `0x` 后无数字 |
| `e1004_number_ident.lm` | E1004 | `1abc` |
| `e1005_bang.lm` | E1005 | `!` |
| `e2001_brace_array.lm` | E2001 | `{1, 2}` 当数组用 |
| `e2001_for_typed.lm` | E2001 | `for i: int = …` |
| `e2001_spawn_bare.lm` | E2001 | `spawn work;` |
| `e2001_spawn_method.lm` | E2001 | `spawn obj.m(1)` |
| `e2001_chan_no_type.lm` | E2001 | `chan(64)` 缺类型参数 |
| `e2001_shared_no_type.lm` | E2001 | `shared(0)` 缺类型参数 |
| `e2001_type_alias.lm` | E2001 | `type X = int` |
| `e2001_param_no_type.lm` | E2001 | `function f(a)` |
| `e2001_missing_then.lm` | E2001 | `if` 缺 `then` |
| `e2001_extern_no_fn.lm` | E2001 | `extern function` |
| `e2001_structlit_bad_field.lm` | E2001 | `P { 1 }` |
| `e2002_missing_semicolon.lm` | E2002 | 两条 `local` 之间无 `;` |
| `e2003_empty_statement.lm` | E2003 | `;;` |
| `e2004_missing_end.lm` | E2004 | 缺 `end` 直到 EOF |
| `e2005_expr_statement.lm` | E2005 | `a + 1;` |
| `e2005_multi_assign.lm` | E2005 | `a, b = b, a;` |
| `e2006_call_target.lm` | E2006 | `f(1) = 2;` |
| `e2006_literal_target.lm` | E2006 | `1 = 2;` |

## 覆盖矩阵

### 产生式（44 个）

| 产生式 | 用例 |
|---|---|
| `program` | v00, v01 |
| `item` | v01 / v02 / v03 |
| `funcdef` `params` `param` | v01 |
| `externdef` | v03, v04 |
| `typedef` `field` | v02 |
| `type` `base` | v05, v07 |
| `typelist` | v04, v06 |
| `block` `statlist` `stat` | v01 |
| `localstat` `bind` | v01, v19 |
| `assignstat` | v08 |
| `callstat` | v01 |
| `ifstat` `whilestat` | v09 |
| `fornumstat` | v10 |
| `forinstat` | v11 |
| `parforstat` | v12 |
| `returnstat` | v01 |
| `lvalue` | v08 |
| `exp` `orexp` `andexp` `cmpexp` `catexp` `addexp` `mulexp` | v13 |
| `unary` | v24 |
| `postfix` `primary` `args` | v01 |
| `spawncall` | v14 |
| `chanctor` | v15 |
| `sharedctor` | v12 |
| `arraylit` `maplit` `entry` | v16 |
| `structlit` `sfield` | v02 |

### 错误码

| 码 | 用例数 | 文件 |
|---|---|---|
| E1001 | 1 | `e1001_unterminated_string` |
| E1002 | 1 | `e1002_bad_escape` |
| E1003 | 1 | `e1003_unterminated_block_comment` |
| E1004 | 3 | `e1004_number_trailing_dot` / `_bad_hex` / `_ident` |
| E1005 | 1 | `e1005_bang` |
| E2001 | 11 | `e2001_*` |
| E2002 | 1 | `e2002_missing_semicolon` |
| E2003 | 1 | `e2003_empty_statement` |
| E2004 | 1 | `e2004_missing_end` |
| E2005 | 2 | `e2005_expr_statement` / `_multi_assign` |
| E2006 | 2 | `e2006_call_target` / `_literal_target` |

E3xxx（类型检查）不在本用例集范围内，需 checker 落地后另建。