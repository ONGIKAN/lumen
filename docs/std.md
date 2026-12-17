# Lumen 标准库 `std/`（第一批）

> 版本基线：编译器 v0.3.1。本批标准库全部用 Lumen 自身编写，位于仓库 `std/` 目录。
> 语言没有泛型、没有异常；错误统一走可恢复错误槽 `set_error` / `last_error` / `has_error` / `clear_error`。

## 1. 引入方式

标准库文件就是普通 Lumen 源文件，用 `import` 按相对路径引入，导出函数按原名调用：

```lumen
import "../std/math.lm"
import "../std/string.lm"
import "../std/list.lm"

function main(): int
  print(gcd(12, 18));
  print(len("中文abc"));
  return 0
end
```

模块内部用 `module ... end` 封装，未 `export` 的辅助函数为模块私有；导出函数名全局唯一（本批三个模块之间已规避重名）。

## 2. 模块与函数清单

### 2.1 `std/math.lm`（module `math`）

| 签名 | 行为 | 非法参数行为 |
|---|---|---|
| `abs_int(x: int): int` | 整数绝对值 | `int64` 最小负数取负会溢出，本版本不特殊处理 |
| `abs_float(x: float): float` | 浮点绝对值 | — |
| `min_int(a: int, b: int): int` | 较小值 | — |
| `max_int(a: int, b: int): int` | 较大值 | — |
| `clamp_int(v: int, lo: int, hi: int): int` | 把 `v` 限制在 `[lo, hi]` 闭区间 | `lo > hi` 时返回 `lo` |
| `gcd(a: int, b: int): int` | 最大公约数；负数先取绝对值 | `gcd(0, 0)` 返回 0，不崩溃 |
| `lcm(a: int, b: int): int` | 最小公倍数 | 任一参数为 0 返回 0；结果超出 `int64` 回绕，不检测溢出 |
| `pow_int(base: int, exp: int): int` | 二进制快速幂；`0^0` 返回 1 | `exp < 0`：写错误槽，返回 0；溢出回绕 |
| `isqrt(n: int): int` | 整数平方根（floor），二分查找，全程整数运算，不经过浮点 | `n < 0`：写错误槽，返回 0 |
| `is_prime(n: int): bool` | 素数判定，试除到 `sqrt(n)` | `n < 2` 返回 `false` |

### 2.2 `std/string.lm`（module `str`）

> **全部下标、长度、区间都是字节，不是 Unicode 字符。** 多字节字符（如中文 UTF-8 序列）按原始字节透传，本模块不做按字符切割、不做 UTF-8 边界检测。证据：`len("中文abc") == 9`（3 个汉字 × 3 字节 + 3 个 ASCII）。

| 签名 | 行为 | 非法参数行为 |
|---|---|---|
| `len(s: string): int` | 字节长度（与 `#s` 等价） | — |
| `is_empty(s: string): bool` | 是否为空串 | — |
| `trim(s: string): string` | 去掉首尾 ASCII 空白（空格 32 / tab 9 / CR 13 / LF 10）；中间空白保留 | 空白串返回空串 |
| `starts_with(s: string, prefix: string): bool` | 字节前缀匹配 | `prefix` 长于 `s` 返回 `false` |
| `ends_with(s: string, suffix: string): bool` | 字节后缀匹配 | `suffix` 长于 `s` 返回 `false` |
| `contains(s: string, sub: string): bool` | 是否含子串 | — |
| `index_of(s: string, sub: string): int` | 子串首字节下标；找不到返回 `-1` | — |
| `substr(s: string, lo: int, hi: int): string` | 字节区间 `[lo, hi)` 取子串 | `lo < 0` / `hi > 长度` / `lo > hi`：写错误槽，返回空串（**仅 C 编译档**；解释档因内建同名遮蔽会静默裁剪成空串且不写错误槽，见 §4 撞墙点，待编译器侧修复）|
| `split(s: string, delim: string): string[]` | 按单字节分隔符切分，空字段保留（`"a,,b" → ["a", "", "b"]`） | `delim` 不是单字节：写错误槽，返回空数组 |
| `join(parts: string[], delim: string): string` | 用 `delim` 拼接；空数组返回空串 | — |
| `repeat(s: string, n: int): string` | 重复 `n` 次；上限 1048576 次 | `n < 0` 或超过上限：写错误槽，返回空串；`n == 0` 或 `s` 为空返回空串 |
| `to_int(s: string): int` | 解析十进制整数，允许首尾空白与前导负号 | 失败（空串 / 无数字 / 夹杂非数字）：写错误槽，返回 0 |
| `from_int(v: int): string` | 整数转十进制字符串 | — |
| `to_upper_ascii(s: string): string` | 仅 `a–z` 转大写；其余字节原样透传 | 多字节字符的首/尾字节不会被误转 |
| `to_lower_ascii(s: string): string` | 仅 `A–Z` 转小写；其余字节原样透传 | 同上 |

### 2.3 `std/list.lm`（module `list`）

> 没有泛型，因此按元素类型分别提供函数；整数、浮点、字符串各一套，不存在通用 `T[]` 版本。

| 签名 | 行为 | 非法参数行为 |
|---|---|---|
| `sum_int(a: int[]): int` | 整数求和 | 空数组返回 0 |
| `max_of_int(a: int[]): int` | 整数最大值 | 空数组：写错误槽，返回 0 |
| `min_of_int(a: int[]): int` | 整数最小值 | 空数组：写错误槽，返回 0 |
| `index_of_int(a: int[], v: int): int` | 查找首下标；找不到返回 `-1` | — |
| `contains_int(a: int[], v: int): bool` | 是否含 `v` | — |
| `reverse_int(a: int[]): void` | 就地反转 | — |
| `sort_int(a: int[]): void` | 冒泡排序，就地升序 | 空数组 / 单元素原样返回 |
| `sum_float(a: float[]): float` | 浮点求和 | 空数组返回 0.0 |
| `contains_string(a: string[], v: string): bool` | 是否含字符串 `v` | — |
| `join_lines(a: string[]): string` | 用换行 `\n` 拼接；空数组返回空串 | — |

## 3. 错误约定

1. 标准库没有异常，也没有 `Result` 类型；可恢复错误统一写入全局字符串错误槽：
   - 触发错误时先 `set_error("说明")`，再按上表返回零值（`0` / `0.0` / `false` / `""` / 空数组）。
   - 调用方需要判断时用 `has_error() == 1`，再 `last_error()` 读说明，处理完 `clear_error()` 清空。
2. 错误槽只有一个字符串槽，`set_error` 覆盖旧内容；跨模块（多个 `.o`）读的是同一个槽。
3. 除上表明确标注的非法路径外，其余参数组合按正常语义处理；整数除零 / 模零仍是运行时错误，标准库内部已避免在 `gcd` / `lcm` 路径上触发它。

## 4. 已知边界（务必阅读）

- **字节语义，不是字符语义**：`substr` / `split` / `trim` / `len` / 下标全部按字节工作。中文、emoji 等多字节序列可能被切到字符中间；本批不声称支持 UTF-8 字符切割。需要按字符处理时，应等后续加入 Unicode 边界能力。
- **无泛型**：数组工具按元素类型分函数（`sum_int` / `sum_float` / `contains_string` …），不存在通用容器函数。
- **溢出不检测**：`pow_int` / `lcm` / 乘法等结果超出 `int64` 时按整数回绕，本批不做溢出检查。
- **同名内建遮蔽（撞墙点）**：`len`、`substr` 与语言内建函数同名。解释档（`lumen run`）调用解析时内建优先，用户同名函数被遮蔽；C 后端（`lumen build`）则优先调用用户函数。两档在**合法路径**上输出一致；`substr` 越界时“写错误槽返回空串”的分支只在 C 后端生效，解释档会走内建的静默裁剪。该解析优先级差异记为编译器侧待办，本批未改动编译器代码。
- **字符串按字节复制**：拼接、切分都会产生新字符串，没有 rope 或写时共享；长文本处理性能见使用手册第 18 章。

## 5. 示例与测试

- 可运行示例在 `std/examples/`，每个示例配 `std/examples/expected/<名>.out` 黄金输出：
  - `math_demo.lm`：数学函数与负指数 / 负平方根边界。
  - `string_demo.lm`：字符串功能、中文 9 字节证据、解析失败与大小写转换。
  - `list_demo.lm`：数组聚合、反转、排序、换行拼接与空数组最值。
  - `boundary.lm`：空串 / 中文串 / 负数 / 越界区间 / 除零保护 / 解析失败集中断言。
- 测试：`lumen/tests/stdlib.rs`。对每个示例分别跑解释档与 C 后端，三向比对（解释档 == 编译档 == 黄金输出，逐字节一致）；边界用例在两档下单独断言关键行。
- 运行：

```bash
cd lumen && cargo test --offline          # 含 stdlib 两档对拍
FAST=1 ./verify.sh                         # 仓库原有 21 个示例双档比对，不受 std/ 影响
```
