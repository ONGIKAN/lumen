# Lumen 标准库 `std/`（第一批 + 第二批 + 第三批 + 第四批：框架层）

> 版本基线：编译器 v0.5.0。本批标准库全部用 Lumen 自身编写，位于仓库 `std/` 目录。
> 函数级泛型已可用（见 §2.13）；语言没有异常，错误统一走可恢复错误槽 `set_error` / `last_error` / `has_error` / `clear_error`。
> 第一批：`math` / `string` / `list`；第二批：`map` / `set` / `json`（见 §2.4–2.6）；第三批：`fs` / `time`（见 §2.7–2.8）；第四批：`sort` / `test`（见 §2.9–2.10）；第五批：`cli`（见 §2.11）；第六批：`date`（见 §2.12）；第七批：`seq`（见 §2.13）。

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

> 本模块有两套口径：下表前半部分（`len` / `substr` / `split` / `trim` …）**全部按字节**工作，多字节字符按原始字节透传，证据：`len("中文abc") == 9`（3 个汉字 × 3 字节 + 3 个 ASCII）；后半部分码点 API 按 Unicode 字符工作，选型见 2.2.1。

| 签名 | 行为 | 非法参数行为 |
|---|---|---|
| `len(s: string): int` | 字节长度（与 `#s` 等价） | — |
| `is_empty(s: string): bool` | 是否为空串 | — |
| `trim(s: string): string` | 去掉首尾 ASCII 空白（空格 32 / tab 9 / CR 13 / LF 10）；中间空白保留 | 空白串返回空串 |
| `starts_with(s: string, prefix: string): bool` | 字节前缀匹配 | `prefix` 长于 `s` 返回 `false` |
| `ends_with(s: string, suffix: string): bool` | 字节后缀匹配 | `suffix` 长于 `s` 返回 `false` |
| `contains(s: string, sub: string): bool` | 是否含子串 | — |
| `index_of(s: string, sub: string): int` | 子串首字节下标；找不到返回 `-1` | — |
| `substr(s: string, lo: int, hi: int): string` | 字节区间 `[lo, hi)` 取子串 | `lo < 0` / `hi > 长度` / `lo > hi`：写错误槽，返回空串（解释档与 C 编译档行为一致）|
| `split(s: string, delim: string): string[]` | 按单字节分隔符切分，空字段保留（`"a,,b" → ["a", "", "b"]`） | `delim` 不是单字节：写错误槽，返回空数组 |
| `join(parts: string[], delim: string): string` | 用 `delim` 拼接；空数组返回空串 | — |
| `repeat(s: string, n: int): string` | 重复 `n` 次；上限 1048576 次 | `n < 0` 或超过上限：写错误槽，返回空串；`n == 0` 或 `s` 为空返回空串 |
| `to_int(s: string): int` | 解析十进制整数，允许首尾空白与前导负号 | 失败（空串 / 无数字 / 夹杂非数字）：写错误槽，返回 0 |
| `from_int(v: int): string` | 整数转十进制字符串 | — |
| `to_upper_ascii(s: string): string` | 仅 `a–z` 转大写；其余字节原样透传 | 多字节字符的首/尾字节不会被误转 |
| `to_lower_ascii(s: string): string` | 仅 `A–Z` 转小写；其余字节原样透传 | 同上 |

以下为**按码点（UTF-8 字符）**工作的一层，下标 / 长度 / 区间都是码点，切分只落在码点边界，输出的任一段都是合法 UTF-8：

| 签名 | 行为 | 非法参数行为 |
|---|---|---|
| `utf8_len(s: string): int` | 码点数量（不是字节数） | 非法 UTF-8 串按首字节归类计数，判定口径以 `utf8_valid` 为准 |
| `utf8_valid(s: string): bool` | 是否合法 UTF-8：查截断序列、非法首字节、超长编码（overlong）、代理区 U+D800..U+DFFF、码点 > U+10FFFF | — |
| `char_substr(s: string, lo: int, hi: int): string` | 按码点区间 `[lo, hi)` 切片；只切在码点边界 | `lo < 0` / `hi > utf8_len(s)` / `lo > hi`：写错误槽，返回空串 |
| `truncate_chars(s: string, n: int): string` | 保留前 `n` 个码点，不会切出半个字符 | `n < 0`：写错误槽返回空串；`n >= utf8_len(s)`：原样返回 `s` |
| `split_lines(s: string): string[]` | 按 `\n` 切分，`\r\n` 归一为 `\n`（不留 `\r`）；空串 → `[""]`；末尾 `\n` 产生一个空尾元素（`"a\n" → ["a", ""]`） | — |
| `replace_all(s: string, from: string, to: string): string` | 非重叠、从左到右替换所有 `from` | `from` 为空：写错误槽并原样返回 `s`；找不到 `from`：原样返回 `s` |

### 2.2.1 字节 API vs 码点 API 怎么选

`std/string.lm` 同时存在两套口径，**不要混用**：

- **码点 API（`utf8_len` / `char_substr` / `truncate_chars` / `split_lines` / `replace_all` / `utf8_valid`）**：面向人读的界面文本——中文标题截断、分页切行、对话框按字符计数、日志按行拆分、多语言文案替换。这些场景下字节切片会把一个 UTF-8 序列切成两半，得到非法串。
- **字节 API（`len` / `substr` / `split` / `trim` / `index_of` / `starts_with` / `ends_with` …）**：面向 ASCII 或协议解析——固定宽度字段、分隔符为单字节的格式、哈希 / 校验 / 编码变换、只含 `a–z` / `0–9` 的标识符。这些场景下按字节算更省，也不需要 Unicode 边界判断。

选型判据：这段文本最终会不会显示给用户看？会 → 码点 API；只是在搬运 / 比对原始字节 → 字节 API。两套 API 的下标口径不同，同一个串在 `len`（字节）与 `utf8_len`（码点）下长度可能差好几倍，互相传下标会直接越界。

### 2.3 `std/list.lm`（module `list`）

> 本模块按元素类型分别提供函数（整数 / 浮点 / 字符串各一套），本身不带类型参数；通用的泛型序列工具见 §2.13 `std/seq`。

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

### 2.4 `std/map.lm`（module `hashmap`，类型 `StrIntMap`）

> string → int 的开放寻址哈希表。**无泛型**：键固定 `string`、值固定 `int`，不存在其他键值类型版本。
>
> **冲突策略**：线性探测（linear probing），哈希为 32 位乘法哈希（djb2 风格 `h = h*33 + byte`，对素数 2^32-59 取模，结果归一到非负）。**扩容**：装载因子 `len/cap > 0.7` 时把全部槽位 rehash 到 2 倍容量的新表。**删除**：不用墓碑，采用 Knuth 向后压缩，把探测链上可前移的记录前移，保持空槽可终止探测。
>
> **复杂度**：平均查找 / 插入 / 删除 O(1)（负载因子 ≤ 0.7）；最坏情况（哈希冲突扎堆、探测链退化）O(n)；扩容一次性 O(n)。`map_keys` 为 O(cap)。
>
> **值语义注意**：结构体按值拷贝、数组字段共享缓冲，标量字段（`cap` / `len`）在被调函数内的修改不会回写调用方。因此所有写操作**返回更新后的表**，调用方必须重新接回：`m = map_put(m, k, v)`。

结构体字段顺序即 ABI（只能末尾追加）：

```
type StrIntMap = struct
  keys: string[]   -- 槽位键（空槽为 ""）
  vals: int[]      -- 槽位值
  used: bool[]     -- 占用标志：true 已用 / false 空槽
  cap: int         -- 槽位容量
  len: int         -- 已用键值对个数
end
```

| 签名 | 行为 | 非法参数行为 / 复杂度 |
|---|---|---|
| `map_new(cap: int): StrIntMap` | 新建空表，预分配 `cap` 个槽位 | `cap <= 0` 回退默认容量 16；O(cap) |
| `map_put(m: StrIntMap, k: string, v: int): StrIntMap` | 键存在覆盖原值；不存在插入；超 0.7 先扩容。返回更新后的表 | 平均 O(1)，最坏 O(n)；扩容 O(n) |
| `map_get(m: StrIntMap, k: string): int` | 取键值 | 键不存在：`set_error("map_get: 键不存在")`，返回 0；平均 O(1) |
| `map_has(m: StrIntMap, k: string): bool` | 是否包含键 | 平均 O(1)；不写错误槽 |
| `map_del(m: StrIntMap, k: string): StrIntMap` | 删除键并做向后压缩。返回更新后的表 | 键不存在：静默无操作，不写错误槽；平均 O(1)，最坏 O(n) |
| `map_len(m: StrIntMap): int` | 已用键值对个数 | O(1) |
| `map_keys(m: StrIntMap): string[]` | 返回全部已用键 | 顺序为**槽位下标顺序**（稳定可测，不保证与插入顺序一致）；O(cap) |

### 2.5 `std/set.lm`（module `set`，类型 `IntSet`）

> int 集合：内部数组始终保持升序，查找走二分。**无泛型**：元素固定 `int`，不存在字符串 / 浮点集合版本。
>
> **复杂度**：`set_has` O(log n)；`set_add` / `set_del` O(n)（数组搬移 / 重建）；`set_union` / `set_inter` O(n+m) 双指针归并。
>
> **值语义注意**：与 `map` 同理，`set_add` / `set_del` 返回更新后的集合，调用方重新接回：`s = set_add(s, x)`。

```
type IntSet = struct elems: int[] end
```

| 签名 | 行为 | 非法参数行为 / 复杂度 |
|---|---|---|
| `set_new(): IntSet` | 新建空集 | O(1) |
| `set_add(s: IntSet, x: int): IntSet` | 按序插入；已存在不重复。返回更新后的集合 | O(n) |
| `set_has(s: IntSet, x: int): bool` | 二分查找 | O(log n) |
| `set_del(s: IntSet, x: int): IntSet` | 删除元素。返回更新后的集合 | 不存在：静默无操作，不写错误槽；O(n) |
| `set_len(s: IntSet): int` | 元素个数 | O(1) |
| `set_to_array(s: IntSet): int[]` | 返回升序数组的拷贝 | O(n) |
| `set_union(a: IntSet, b: IntSet): IntSet` | 并集 a ∪ b，升序去重 | O(n+m) |
| `set_inter(a: IntSet, b: IntSet): IntSet` | 交集 a ∩ b，升序去重 | O(n+m) |

### 2.6 `std/json.lm`（module `json`）

> 本模块分**序列化侧**与**解析侧**两组原语，互补可独立使用。**无泛型**：序列化数组按元素类型分函数（`int[]` / `string[]`）；解析侧按路径取值，不构造通用对象。
>
> - **序列化侧**：把内存值拼成 JSON 片段，适用于向外输出 JSON 文本；片段合法性由调用方保证。
> - **解析侧**：判断外部 JSON 文本是否合法、按路径取原始片段 / 解码取值，适用于手里已有一段 JSON 文本、需要读回内存值的场景；不构造 JSON、不做美化输出。

**选型表**

| 你的需求 | 用哪一侧 |
|---|---|
| 把内存值拼成 JSON 文本 / 报文 | 序列化侧（§2.6.1） |
| 校验一段外部 JSON 是否合法、拿拒绝原因 | 解析侧 `json_valid` / `json_error` |
| 按路径判断类型、取原始片段 / 解码取值 / 数成员 / 取键名 | 解析侧（§2.6.2 `json_type` / `json_get_raw` / `json_get_*` / `json_len` / `json_keys`） |

#### 2.6.1 序列化侧

| 签名 | 行为 | 非法参数行为 |
|---|---|---|
| `json_escape(s: string): string` | 转义内容（不含外层引号）：`"` → `\"`，`\` → `\\`，换行 / 回车 / 制表 → `\n \r \t`，其余 ASCII 控制字符（< 32）→ `\u00XX`；其余字节（含 UTF-8 多字节序列）原样透传 | — |
| `json_int(v: int): string` | 整数序列化为 JSON 数字片段 | — |
| `json_float(v: float): string` | 浮点序列化为最短可读形式（与运行时浮点格式一致，14 位有效数字去尾零；整值浮点不带 `.0`） | 不保证额外精度补全；NaN / Inf 沿用运行时文案 |
| `json_bool(v: bool): string` | 序列化为 `true` / `false` | — |
| `json_null(): string` | `null` 字面量片段 | — |
| `json_str(s: string): string` | 带外层引号的转义字符串 | — |
| `json_arr_int(a: int[]): string` | 整数数组 → JSON 数组；空数组 `[]` | — |
| `json_arr_str(a: string[]): string` | 字符串数组 → JSON 数组；空数组 `[]` | — |
| `json_obj(pairs: string[]): string` | 对象序列化。`pairs` 为扁平键值对 `["k1","v1","k2","v2"]`，值是调用方已序列化好的片段，键经 `json_str` 转义后拼接 `{...}` | 元素个数为奇数：`set_error("json_obj: 键值对个数必须为偶数")`，返回 `"{}"` |

#### 2.6.2 解析侧（S35）

严格按 RFC 8259 校验与取值。路径语法 `a.b[2].c`：根用 `""` 或 `"$"`；`.键` 接对象成员名，`[下标]` 只接在数组之后；键名步骤按 JSON 键的原始字节比对，键名本身不得含 `.` `[` `]`（本语法不支持转义键名）。

| 签名 | 行为 | 非法参数行为 / 承诺值 |
|---|---|---|
| `json_valid(s: string): bool` | 判整串是否合法（允许首尾空白，拒绝尾随垃圾）；不写错误槽 | 非法返回 `false` |
| `json_error(s: string): string` | 合法返回 `""`；非法返回 `"字节偏移 N：原因"` 一句话；不写错误槽 | — |
| `json_type(s: string, path: string): string` | 返回 `object` / `array` / `string` / `number` / `bool` / `null` | 路径不存在或整串非法：`set_error`，返回 `""` |
| `json_get_raw(s: string, path: string): string` | 取该路径的原始 JSON 片段（字符串含引号、对象含花括号、数组含方括号） | 失败：`set_error`，返回 `""` |
| `json_get_string(s: string, path: string): string` | 取字符串值并解转义（`\" \\ \/ \b \f \n \r \t \uXXXX`，含代理对 `\uD83D\uDE00`） | 类型不符 / 路径不存在：`set_error`，返回 `""` |
| `json_get_int(s: string, path: string): int` | 取整数值（含负号） | 带小数 / 指数的数字、类型不符、路径不存在：`set_error`，返回 `0`；超出 int64 位数（>20 位）按越界处理 |
| `json_get_float(s: string, path: string): float` | 取浮点值（整数也按浮点读回） | 类型不符 / 路径不存在：`set_error`，返回 `0.0` |
| `json_get_bool(s: string, path: string): bool` | 取布尔值 | 类型不符 / 路径不存在：`set_error`，返回 `false` |
| `json_len(s: string, path: string): int` | 数组元素数 / 对象成员数（重复键计为两个成员） | 不是容器：`set_error`，返回 `0` |
| `json_keys(s: string, path: string): string[]` | 对象的键，按首次出现顺序返回，重复键去重 | 不是对象 / 路径不存在：`set_error`，返回空表 |

**解析边界（务必阅读）**

- **数字形态**：只认 RFC 8259 形态。`01`（前导零）、`1.`（小数点后缺数字）、`1e`（指数缺数字）、`+1`、`.5`、`-`、`1e+` 均判非法；`json_get_int` 遇到带小数 / 指数的数字判类型不符。
- **转义**：`\" \\ \/ \b \f \n \r \t` 全量支持；`\uXXXX` 解码为 UTF-8 字节；高位代理（`D800..DBFF`）后必须紧跟低位代理（`DC00..DFFF`），孤立代理 / 高位代理后接非低位代理判非法；其余转义符（如 `\x`）判非法。字符串内裸控制字符（< 0x20，含裸 tab / CR / LF）判非法。
- **重复键**：后者覆盖前者（查找取最后一次出现）；`json_keys` 按首次出现顺序返回去重后的键。
- **嵌套上限**：解析显式栈迭代，嵌套超过 200 层判非法并写错误槽，不崩；200 层及以内合法。
- **路径失败**：下标越界、对象用下标、数组用成员名、叶子值继续下钻、键不存在，一律 `set_error` 并返回承诺零值，不崩、不返回半截片段。
- **整串非法**：上述取值 API 在整串非法时按「路径不存在」处理并写错误槽；`json_valid` / `json_error` 本身不写错误槽。

### 2.7 `std/fs.lm`（module `fs`）

> 最小文件与路径工具。I/O 失败不再直接退出：`read_file_ok` / `write_file_ok` / `file_exists`
> 把失败写成返回值 + 全局错误槽（`last_error()`）；旧内建 `read_file` / `write_file` 保留原
> fatal 语义，标准库模块不调用它们。

| 签名 | 行为 | 非法参数行为 / 限制 |
|---|---|---|
| `read(path: string): string` | 读回整文件文本 | 失败按原因码分级（`io_error_code()`：2 不存在 / 13 权限不足 / 21 是目录 / 1 其他）：不存在 → `fs.read: 文件不存在: <path>`；权限不足 → `fs.read: 权限不足: <path>`；是目录 → `fs.read: 是目录，不是文件: <path>`；其他 → `fs.read: 读取失败（原因码 N）: <path>`；返回 `""`，进程不退出 |
| `write(path: string, text: string): bool` | 覆盖式写整文件；成功 `true` | I/O 失败（目录不存在 / 权限不足）返回 `false`，原因写入错误槽，进程不退出 |
| `append(path: string, text: string): bool` | 读旧内容 + 新文本后整体写回；**非原子** | 运行时没有 `O_APPEND` 直写内建，故为读改写；并发写入或中途失败会留下残缺文件；失败返回 `false` |
| `exists(path: string): bool` | 路径是否存在（文件 / 目录 / 符号链接目标都算） | 走 `stat(2)`，不经 shell，路径可含单引号等字符；不区分文件与目录 |
| `join(a: string, b: string): string` | 拼两段路径，中间插一个 `/`，去掉 `a` 末尾与 `b` 开头的重复斜杠 | **不做规范化**：不解析 `.` / `..`、不折叠重复斜杠之外的语义、不处理符号链接 |
| `lines(text: string): string[]` | 按 `\n` 切行；末尾换行不产生空尾行，中间空行保留 | 字节语义，不做 UTF-8 字符边界；空文本返回空数组。边界：`"" → []`；`"a\n" → ["a"]`；`"a\n\nb" → ["a", "", "b"]`；`"a\n\n" → ["a", ""]` |

### 2.8 `std/time.lm`（module `time`）

> 两类时间源，语义不同，不要混用：
> - **CPU 时钟**：libc `clock()`（extern FFI），返回进程 CPU 时钟 tick（按 `CLOCKS_PER_SEC` 计），
>   **不是墙钟时间**；在 Linux glibc 上 `CLOCKS_PER_SEC = 1,000,000`。受调度 / CPU 占用影响，不能做墙钟截止。
> - **墙钟**：内建 `time_ms()`，返回 Unix 纪元以来的毫秒（`CLOCK_REALTIME`），表示墙上时间；可被调表 /
>   NTP 回拨，两次调用之间不保证单调不减。
>
> 纯解释档（`run_capture`）已接入时钟源：extern `clock` 与内建 `time_ms` 在该档均可调用，与 JIT / C 原生
> 后端口径一致。

| 签名 | 行为 | 非法参数行为 / 限制 |
|---|---|---|
| `now_sec(): int` | 当前 `clock()` 读数（tick，作为 `t0` 传给下面两个函数） | 读数是 CPU 时间，受调度 / CPU 占用影响，不能做墙钟截止；tick 差按整数处理，不做溢出检测 |
| `ms_since(t0: int): int` | 距 `t0` 的毫秒数 `(clock() - t0) / 1000`（沿用仓库 bench 口径） | 当前读数早于 `t0` 时返回 `0`，不产生负值 |
| `elapsed_str(t0: int): string` | 距 `t0` 耗时，格式定死为 `S.MMMs`（秒整数部分 + 三位毫秒小数 + 后缀 `s`） | 全程整数运算补零，不依赖浮点格式化：`0ms → "0.000s"`，`5ms → "0.005s"`，`1234ms → "1.234s"` |
| `wall_now(): int` | 当前墙钟读数（Unix 纪元毫秒，与 CPU 时钟无关） | 墙钟可被调表回拨，不保证单调；只适合做墙上时间戳，不适合做性能计时 |
| `wall_ms_since(t0: int): int` | 距 `t0` 的墙钟毫秒数 `time_ms() - t0` | 当前读数早于 `t0`（回拨）时返回 `0`，不产生负值 |
| `wall_elapsed_str(t0: int): string` | 距 `t0` 的墙钟耗时，格式与 `elapsed_str` 一致：`S.MMMs` | 全程整数运算补零，不依赖浮点格式化；回拨情形按 `wall_ms_since` 钳 0 |

### 2.9 `std/sort.lm`（module `sort`）

> 本模块按元素类型分函数：int / float / string 各一套，本身不带类型参数（通用泛型序列工具见 §2.13）。
> 算法为原地堆排序（heap sort），升序，最坏 O(n log n)，不分配临时数组；空数组 / 单元素原样返回。
> 字符串比较按字节序（与 `strcmp` / `memcmp` 一致，无符号字节比较），不做 UTF-8 字符边界检测。

| 签名 | 行为 | 复杂度 / 非法参数 |
|---|---|---|
| `sort_int(a: int[]): void` | 原地升序排序（整数） | O(n log n)；空数组 / 单元素原样返回 |
| `sort_float(a: float[]): void` | 原地升序排序（浮点） | O(n log n)；空数组 / 单元素原样返回 |
| `sort_str(a: string[]): void` | 原地升序排序（字符串，字节序） | O(n log n)；空数组 / 单元素原样返回 |
| `bsearch_int(a: int[], x: int): int` | 二分查找；命中返回下标，未命中返回 `-1` | O(log n)；要求 `a` 已升序；空数组返回 `-1`，不写错误槽 |
| `is_sorted_int(a: int[]): bool` | 自检：数组是否非降序（含相等） | O(n)；空数组 / 单元素返回 `true` |
| `is_sorted_float(a: float[]): bool` | 自检：浮点数组是否非降序 | O(n)；空数组 / 单元素返回 `true` |
| `is_sorted_str(a: string[]): bool` | 自检：字符串数组是否非降序（字节序） | O(n)；空数组 / 单元素返回 `true` |

示例（解释档与编译档输出一致）：

```lumen
import "../std/sort.lm"

function main(): int
  local a: int[] = [5, 3, 9, 1, 7, 2, 8];
  sort_int(a);
  for v in a do
    print(v)
  end;
  print(bsearch_int(a, 7));
  return 0
end
```

输出：

```
1
2
3
5
7
8
9
4
```

### 2.10 `std/test.lm`（module `test`）

> 断言失败只打印差异并累加失败计数，**默认不中断进程**；只有显式调用 `test_exit()` 才按失败数退出。
>
> **计数载体（已知限制）**：本语言没有模块级可变变量，也没有全局表，因此计数通过进程环境变量保存
> （固定键 `LUMEN_TEST_PASS` / `LUMEN_TEST_FAIL`）。环境变量在进程内持久、进程退出即清空；测试代码
> 不要自行读写这两个键。同一进程内跑多个独立用例前，应清掉这两个键，避免串计数。

| 签名 | 行为 | 非法参数 / 限制 |
|---|---|---|
| `assert_true(cond: bool, msg: string): void` | 条件断言；为真计通过，为假打印 `msg` 并计失败 | 不中断进程 |
| `assert_eq_int(got: int, want: int, msg: string): void` | 整数相等断言；失败打印「期望」与「实际」并计失败 | 不中断进程 |
| `assert_eq_str(got: string, want: string, msg: string): void` | 字符串相等断言；失败打印「期望」与「实际」并计失败 | 不中断进程；比较为字节序 |
| `test_failures(): int` | 返回已累计失败用例数；不打印 | 计数来自上述环境变量 |
| `test_summary(): int` | 打印汇总行 `PASS n / FAIL m`，返回失败数 | 不中断进程 |
| `test_exit(): void` | 按当前失败数退出进程：0 失败退出 0，否则退出失败数 | 放在 `main` 末尾调用；调用后进程不再继续 |

示例（解释档与编译档输出一致）：

```lumen
import "../std/test.lm"

function main(): int
  assert_true(1 < 2, "one less than two");
  assert_eq_int(42, 42, "same int");
  assert_eq_int(1, 2, "int mismatch");
  return test_summary()
end
```

输出：

```
FAIL: int mismatch | 期望: 2 | 实际: 1
PASS 2 / FAIL 1
```

### 2.11 `std/cli.lm`（module `cli`，类型 `Cli`）

> 命令行参数解析，纯函数；**不读取运行环境 argv**，入参一律是调用方传入的 `string[]`（保持 argv 原样，含程序名），便于在解释档 / 编译档下用固定数组做确定性测试。
>
> **解析结果载体**：位置参数与旗名到值的映射分开存放；重复旗后者覆盖前者，显式空值与缺失值都在映射中占一个键。

```
type Cli = struct positionals: string[], flags: map[string, string] end
```

| 签名 | 行为 | 非法参数 / 限制 |
|---|---|---|
| `parse(args: string[]): Cli` | 按下方边界表解析参数数组，返回位置参数与旗映射 | 纯函数，不写错误槽；未知旗不报错 |
| `has_flag(c: Cli, name: string): bool` | 是否存在旗 `name`（值为空串也算存在） | 不写错误槽 |
| `flag_value(c: Cli, name: string): string` | 取旗 `name` 的值 | 旗不存在：`set_error("cli: 旗不存在: <name>")`，返回空串，程序不崩；旗存在但值为空串时返回空串且不写错误槽 |
| `positionals(c: Cli): string[]` | 返回位置参数数组 | O(1) 取字段句柄 |

**解析边界表（锁死）**：

| 形状 | 口径 |
|---|---|
| `--key=value` | 按首个 `=` 拆分；`--key=` 表示「有此旗、值为空串」；值内其余 `=` 保留 |
| `--key value` | 值取下一个 token；若下一个 token 以 `-` 开头（含裸 `-`），视为空串值，且不吞下一个 token |
| `-abc` | 拆成三个布尔短旗 `a` / `b` / `c`，值统一记为 `"1"`；短旗不支持带值 |
| 裸 `-`（单字符） | 不解析为旗，整体作为位置参数 |
| `-o=x`（短旗簇含 `=`） | 按未知 token 处理，整体保留为位置参数，不拆旗、不解析等号 |
| `--` | 其后的全部 token 一律作为位置参数 |
| 重复旗 | 后者覆盖前者 |
| 未知长旗 / 未知短旗 | 不报错：长旗记入 `flags`，短旗拆为布尔旗 |

示例（自构造入参，解释档与编译档输出一致）：

```lumen
import "../std/cli.lm"

function main(): int
  local args: string[] = ["prog", "build", "--target=release", "--jobs", "4", "-abc", "--config=", "--", "extra"];
  local c = parse(args);
  return 0
end
```

### 2.12 `std/date.lm`（module `date`）

> epoch 毫秒 ↔ 公历年月日 / 星期 / 格式化，纯整数运算（不使用浮点），**UTC 口径**：不做本地时区、
> 夏令时与时区偏移。入参 / 返回值一律是 Unix 纪元毫秒（与 `time_ms()` / `std/time` 的 `wall_now()` 同口径）。
>
> - **闰年规则**：能被 4 整除且不被 100 整除，或能被 400 整除。
> - **负毫秒**：支持 1970 年之前；`-1` → 1969-12-31 23:59:59.999（UTC，周三）。
> - **星期口径**：`0 = 周日 … 6 = 周六`；1970-01-01 为周四（`dt_weekday(0) == 4`）。
> - **解析失败**：写全局错误槽（`set_error`）并返回承诺零值 `-1`，进程不崩；原因见 `last_error()`。

| 签名 | 行为 | 非法参数 / 限制 |
|---|---|---|
| `dt_is_leap(y: int): bool` | 闰年判定 | 对负年份同样按整除规则判定 |
| `dt_days_in_month(y: int, m: int): int` | 返回 y 年 m 月天数 | `m` 越界时按 28/30/31 表回退，不写错误槽 |
| `dt_days_from_civil(y: int, m: int, d: int): int` | 公历日期 → 自 1970-01-01 以来的天数（允许负数） | `dt_days_from_civil(1970, 1, 1) == 0`；不校验日期合法性 |
| `dt_year_of(ms: int): int` | 取 UTC 年 | — |
| `dt_month_of(ms: int): int` | 取 UTC 月（1..12） | — |
| `dt_day_of(ms: int): int` | 取 UTC 日（1..31） | — |
| `dt_hour_of(ms: int): int` | 取 UTC 时（0..23） | — |
| `dt_minute_of(ms: int): int` | 取 UTC 分（0..59） | — |
| `dt_second_of(ms: int): int` | 取 UTC 秒（0..59） | — |
| `dt_millis_of(ms: int): int` | 取毫秒分量（0..999） | — |
| `dt_weekday(ms: int): int` | 星期序号：0 周日 … 6 周六 | 1970-01-01 周四 → 4 |
| `dt_weekday_name_cn(ms: int): string` | 星期中文名："周日"…"周六" | — |
| `dt_weekday_name_en(ms: int): string` | 星期英文名（三字母）："Sun"…"Sat" | — |
| `dt_format_iso(ms: int): string` | 定死格式 `"YYYY-MM-DD hh:mm:ss"`（UTC，全部补零，不含毫秒） | — |
| `dt_format(ms: int, pattern: string): string` | 按 `pattern` 格式化；占位符 `YYYY` 年（四位补零）、`MM` 月、`DD` 日、`hh` 时、`mm` 分、`ss` 秒、`SSS` 毫秒；其余字符按字面量输出 | 未列入的占位符不做转义；`YYYY` 之外的年份写法不支持 |
| `dt_parse_iso(s: string): int` | 解析 `"YYYY-MM-DD hh:mm:ss"`（19 字节）或 `"YYYY-MM-DD"`（10 字节，时分秒取 0）为 epoch 毫秒 | 长度不符 / 分隔符错 / 含非数字 / 月日时分秒越界：`set_error("date: 非法日期时间格式（期望 YYYY-MM-DD hh:mm:ss 或 YYYY-MM-DD）")`，返回 `-1` |

**口径与边界（务必阅读）**：

- **纯整数运算**：年 / 月 / 日 / 时 / 分 / 秒 / 毫秒全部由整数除法与取模得到，不经过浮点，无舍入漂移；负数除法按向下取整处理。
- **时区不在范围**：本模块只表达 UTC 墙上时间；本地时区偏移、时区名、夏令时换算由调用方自行处理，本模块不提供。
- **日期合法性**：取值函数（`dt_year_of` 等）不校验输入日期是否存在；解析侧 `dt_parse_iso` 会校验月份 1..12、日 1..当月天数、时 0..23、分秒 0..59。
- **不支持**：农历、相对日期（加减天 / 周 / 月）、儒略日、12 小时制 / AM-PM、除中 / 英三字母外的星期文案。

### 2.13 `std/seq.lm`（module `seq`，函数级泛型）

> G2 函数级泛型落地的第一批标准库工具：同一套聚合 / 查找 / 切片 / 反转 / 最值函数直接作用于
> `int[]` / `string[]` / `float[]`（`sq_sum` 额外覆盖 `float[]`），不再像 `std/list` 那样按元素类型
> 各写一份。本模块只用**函数级泛型**；泛型结构体（G3，v0.21.0）已可用，第一个泛型容器见 §2.14。
>
> - **入参不改写**：`sq_reverse` / `sq_take` / `sq_skip` 均返回新数组，原数组保持原样。
> - **夹紧语义**：`sq_take` / `sq_skip` 的 `n` 一律夹紧到 `[0, #xs]`：负值按 0 处理，超过长度按全长处理，不写错误槽。
> - **空表约定**：`sq_sum` / `sq_min` / `sq_max` 写错误槽并返回元素零值（int `0` / float `0` / string `""`）；
>   `sq_contains` 返回 `false`，`sq_index_of` 返回 `-1`。

| 签名 | 行为 | 非法参数 / 限制 |
|---|---|---|
| `sq_sum<T>(xs: T[]): T` | 元素求和（int / float；`string[]` 不参与本函数） | 空表：`set_error("sq_sum: 空数组")`，返回 `0` |
| `sq_contains<T>(xs: T[], v: T): bool` | 是否存在与 `v` 相等的元素 | 空表返回 `false` |
| `sq_index_of<T>(xs: T[], v: T): int` | 命中返回首下标；找不到 / 空表返回 `-1` | — |
| `sq_reverse<T>(xs: T[]): T[]` | 返回反转副本，不修改入参 | 空表返回空数组 |
| `sq_take<T>(xs: T[], n: int): T[]` | 取前 `n` 个元素，返回新数组 | `n` 夹紧到 `[0, #xs]`；负值按 0，超长按全长 |
| `sq_skip<T>(xs: T[], n: int): T[]` | 跳过前 `n` 个元素，返回剩余新数组 | 同上夹紧 |
| `sq_min<T>(xs: T[]): T` | 最小值（数值序 / 字节序） | 空表：`set_error("sq_min: 空数组")`，返回元素零值 |
| `sq_max<T>(xs: T[]): T` | 最大值（数值序 / 字节序） | 空表：`set_error("sq_max: 空数组")`，返回元素零值 |

**口径与边界（务必阅读）**：

- **比较语义**：int / float 走数值序；string 走字节序（与 `std/sort` 的 `sort_str` 一致），中文 / emoji 按字节比较，不等同于 Unicode 码点序。
- **旧 API 仍在**：`std/list` 的按类型分函数（`sum_int` / `sum_float` / `contains_string` …）保留未删；新代码优先使用 `std/seq` 的泛型版本。
- **泛型能力边界**：本模块只在函数参数 / 返回位置使用类型参数 `T`；不提供泛型结构体、泛型集合 / 映射类型，容器能力见 §2.14（`std/stack`）。

### 2.14 `std/stack.lm`（module `stack`，泛型容器 `Stack<T>`）

> 标准库第一个**泛型容器**（v0.22.0）：用 G3 泛型结构体实现的 LIFO 栈，同一份代码对 `int` /
> `string` 元素成立，两个实例可在同一程序里共存、互不踩。它是 `docs/std.md` 此前那句
> 「泛型容器类型仍未支持」的正面回答。
>
> - **值语义（务必注意）**：结构体按值拷贝、数组字段共享底层缓冲、标量字段（`top`）不回写。
>   **所有写操作都返回更新后的栈**，调用方必须重新接回：`s = st_push(s, v)`；丢弃返回值等于丢写。
> - **空栈约定**：`st_pop` / `st_peek` 先写全局错误槽（`set_error`），`st_pop` 返回原栈（长度仍为 0）、
>   `st_peek` 返回元素零值（int `0` / string `""`）；用 `has_error()` / `last_error()` / `clear_error()` 读。
> - **边界（v0.22.0 实测）**：零参构造器 `st_new<T>(): Stack<T>` 在单态化阶段无法从返回位置推断
>   `T`（`E3023`），故 `st_new` 保留一个仅承载类型推断、函数体不读取的 `sample: T` 形参；
>   嵌套容器 `Stack<Stack<int>>` 三档实测可用（`st_peek(st_peek(outer))` 取回元素），但尚未进回归用例；
>   字段 / 下标表达式直接当泛型实参（`get(b.value)`）仍报 `E3023`。

| 签名 | 行为 | 非法参数 / 限制 |
|---|---|---|
| `st_new<T>(sample: T): Stack<T>` | 新建空栈（`sample` 只用来把 `T` 传给单态化，不会被读取） | — |
| `st_push<T>(s: Stack<T>, v: T): Stack<T>` | 压栈，返回压入后的新栈 | 需重新接回返回值 |
| `st_pop<T>(s: Stack<T>): Stack<T>` | 弹栈，返回弹出后的新栈 | 空栈：`set_error("st_pop: 空栈")`，原样返回 |
| `st_peek<T>(s: Stack<T>): T` | 读栈顶，不出栈 | 空栈：`set_error("st_peek: 空栈")`，返回元素零值 |
| `st_len<T>(s: Stack<T>): int` | 元素个数 | — |
| `st_empty<T>(s: Stack<T>): bool` | 是否为空 | — |

示例：`std/examples/stack_demo.lm`（三档输出与 `std/examples/expected/stack_demo.out` 逐字节一致）；
回归：`lumen/tests/stdlib_stack.rs`（含 v0.23.0 追加的嵌套 `Stack<Stack<int>>` 用例）。

### 2.15 `std/queue.lm`（module `queue`，泛型容器 `Queue<T>`）

> 标准库第二个**泛型容器**（v0.23.0）：用 G3 泛型结构体实现的 FIFO 队列，同一份代码对 `int` /
> `string` 元素成立，两个实例可在同一程序里共存、互不踩。写法与 `std/stack`（§2.14）完全同构。
>
> - **值语义（务必注意）**：结构体按值拷贝、数组字段共享底层缓冲、标量字段（`head` / `tail`）不回写。
>   **所有写操作都返回更新后的队列**，调用方必须重新接回：`q = qn_push(q, v)`；丢弃返回值等于丢写。
> - **空队列约定**：`qn_pop` / `qn_peek` 先写全局错误槽（`set_error`），`qn_pop` 返回原队列（长度仍为 0）、
>   `qn_peek` 返回元素零值（int `0` / string `""`）；用 `has_error()` / `last_error()` / `clear_error()` 读。
> - **非环形实现（v0.23.0 的实测形状，不是笔误）**：`head` 只向尾端前进，已弹出的槽位写零值后留在
>   `items` 里不回收；因此 `items` 长度 = 队列生命周期内**累计压入**的元素总数，而不是当前在队元素个数。
>   长时间持续 push / pop 的场景下缓冲只增不减——需要环形复用的调用方应自备环形缓冲或等待后续版本，
>   本模块不承诺环形语义。
> - **边界（v0.23.0 实测）**：零参构造器 `qn_new<T>(): Queue<T>` 在没有任何预期类型时仍报 `E3023`，
>   故 `qn_new` 保留一个仅承载类型推断、函数体不读取的 `sample: T` 形参。

| 签名 | 行为 | 非法参数 / 限制 |
|---|---|---|
| `qn_new<T>(sample: T): Queue<T>` | 新建空队列（`sample` 只用来把 `T` 传给单态化，不会被读取） | — |
| `qn_push<T>(q: Queue<T>, v: T): Queue<T>` | 队尾压入，返回压入后的新队列 | 需重新接回返回值 |
| `qn_pop<T>(q: Queue<T>): Queue<T>` | 队首弹出，返回弹出后的新队列 | 空队列：`set_error("qn_pop: 空队列")`，原样返回 |
| `qn_peek<T>(q: Queue<T>): T` | 读队首，不出队 | 空队列：`set_error("qn_peek: 空队列")`，返回元素零值 |
| `qn_len<T>(q: Queue<T>): int` | 当前在队元素个数 | — |
| `qn_empty<T>(q: Queue<T>): bool` | 是否为空 | — |

示例：`std/examples/queue_demo.lm`（三档输出与 `std/examples/expected/queue_demo.out` 逐字节一致）；
回归：`lumen/tests/stdlib_queue.rs`。

## 3. 错误约定

1. 标准库没有异常，也没有 `Result` 类型；可恢复错误统一写入全局字符串错误槽：
   - 触发错误时先 `set_error("说明")`，再按上表返回零值（`0` / `0.0` / `false` / `""` / 空数组）。
   - 调用方需要判断时用 `has_error() == 1`，再 `last_error()` 读说明，处理完 `clear_error()` 清空。
2. 错误槽只有一个字符串槽，`set_error` 覆盖旧内容；跨模块（多个 `.o`）读的是同一个槽。
3. 除上表明确标注的非法路径外，其余参数组合按正常语义处理；整数除零 / 模零仍是运行时错误，标准库内部已避免在 `gcd` / `lcm` 路径上触发它。
4. **原因码内建 `io_error_code()`**：只读，返回上次非致命 I/O（`read_file_ok` / `write_file_ok`）的原因码，与字符串错误槽配套：`0` 无错误；`2` ENOENT 文件不存在；`13` EACCES 权限不足；`21` EISDIR 是目录；`1` 其他失败。解释档、默认 C 后端（多段）、`--legacy` 三档同码；`clear_error()` 同时把原因码清零。

## 4. 已知边界（务必阅读）

- **字节语义，不是字符语义**：`substr` / `split` / `trim` / `len` / 下标全部按字节工作。中文、emoji 等多字节序列可能被切到字符中间。按字符（码点）切割请用 2.2 节的码点 API（`char_substr` / `truncate_chars` / `utf8_len` 等）；那一组只切在码点边界，但不做整词换行、等宽字体宽度（全角 / 半角）等排版语义。
- **泛型现状（v0.23.0 更新）**：函数级泛型（G2）与泛型结构体（G3）均已可用。`std/seq`（§2.13）提供一套通用序列工具，可直接作用于 `int[]` / `string[]` / `float[]`；旧的按类型分函数 API（`sum_int` / `sum_float` / `contains_string` …）仍在 `std/list`，未删除。泛型容器已有两个：`std/stack`（§2.14）与 `std/queue`（§2.15）。v0.23.0 起，字段访问表达式与下标表达式可以直接当泛型实参（`get(b.value)`、`id(bag.items[1])`），零参泛型构造器在标注局部处按注解类型回填类型参数（`local s: Stack<int> = st_new()`），且 `lumen check` 与 `run` / `build` 口径一致。仍未覆盖：`return` 表达式与赋值右侧的期望类型尚未贯通到单态化；跨模块 / `extern` 结构体字段表暂不参与推断；`map` / `set` / JSON 等第二批类型仍是固定类型（见下一条）。
- **泛型容器的实现边界（v0.23.0 实测）**：`std/stack` 与 `std/queue` 都是**非环形**实现——弹出时只把槽位写零值、不回收，缓冲长度等于生命周期内累计压入数；`std/queue` 用 `sample: T` 形参承载类型传递（零参构造器只在有标注期望类型时可用，见 G2-infer-2）。
- **溢出不检测**：`pow_int` / `lcm` / 乘法等结果超出 `int64` 时按整数回绕，本批不做溢出检查。
- **同名内建遮蔽（已统一两档口径）**：`str.len`、`str.substr` 与语言内建函数同名。现行解析规则为**用户定义优先于内建**：顶层用户函数 / `extern` / 局部绑定遮蔽同名内建，内建只在没有任何用户定义时才参与解析；调用表达式、标识符当值、checker 签名判定三处口径一致，解释档（`lumen run`）与 C 后端（`lumen build`）行为逐字节一致。标准库模块内部不依赖被遮蔽的内建同名函数；需要访问原内建语义时，本语言不提供绕过遮蔽的语法，应在遮蔽前另起名字调用。
- **字符串按字节复制**：拼接、切分都会产生新字符串，没有 rope 或写时共享；长文本处理性能见使用手册第 18 章。
- **第二批类型固定**：`map` 键固定 `string` / 值固定 `int`，`set` 元素固定 `int`，JSON 数组只提供 `int[]` / `string[]` 两套；这几个模块本身没有类型参数，不存在 `T` 版本（函数级泛型序列工具见 §2.13，泛型容器见 §2.14）。
- **第二批值语义**：`map` / `set` 的写操作因结构体按值拷贝，必须返回更新后的容器并由调用方重新接回；直接丢弃返回值会导致标量字段（容量 / 长度）不回写。
- **JSON 双侧分工**：序列化侧（`json_obj` 等）的值片段由调用方保证是合法 JSON，不做对象嵌套构造；解析侧（S35，见 §2.6.2）负责 RFC 8259 校验、路径导航与解码取值，不构造 JSON。
- **哈希表键顺序**：`map_keys` 按槽位下标顺序返回，不等于插入顺序；需要有序输出时由调用方自行排序。
- **`bool[]` 读写缺口（已修）**：此前运行时 `lm_push` / `lm_idx_get` / `lm_idx_set` 缺少 `T_BARR` 分支，结构体字段上的 `bool[]` 在默认 C 后端报“push 的第一个参数必须是数组”，在 `--legacy` 档报“该类型不支持下标赋值”。现已在运行时补齐 `T_BARR` 的 `push`、下标读、下标写路径（越界检查复用与解释器同文案的 `LM_CHECK_IDX`），代码生成侧补全 `for..in` 遍历 `bool[]` 的特化分支；`StrIntMap.used` 已从 `int[]` 的 0/1 标志改回原生 `bool[]`。元素读 / 元素写 / `push` / `#b` 长度 / 遍历 / 越界报错文案在解释档、默认 C 后端、`--legacy` 三档逐字节一致，回归用例见 `lumen/tests/barr.rs`。剩余边界：`T_SARR`（结构体数组）的槽位写回路径不在本批范围内。

### 第三批（`fs` / `time`）已知边界

- **文件 I/O 失败不再 fatal（本轮收口）**：新增非致命内建 `read_file_ok` / `write_file_ok` / `file_exists`——读失败返回 `""`、写失败返回 `false`、存在性判定失败返回 `false`，原因经全局错误槽（`set_error` / `last_error()`）暴露，进程继续运行；`fs.read` / `fs.write` / `fs.append` / `fs.exists` 全部走这一套。保留的旧内建 `read_file` / `write_file` 在打不开 / 写不进时仍走 `lm_fatal`（受控退出，不是段错误），语言没有异常或 `Result` 可在标准库层接住；标准库模块已不再调用它们。
- **非致命内建失败文案三档一致**：`read_file_ok` / `write_file_ok` 把失败原因写进错误槽时，解释档、默认 C 后端、`--legacy` 三档文案逐字节一致；解释档不再拼接 Rust `io::Error` Display 自带的 ` (os error N)` 尾缀，原因与 C 侧 `strerror(errno)` 对齐。`file_exists` 走 `stat(2)`，本身不写错误槽。回归用例见 `lumen/tests/fs_error_text.rs`；结构体数组槽位写回的三档回归用例见 `lumen/tests/struct_array.rs`。
- **I/O 失败原因码可辨别（S17 / v0.10.0）**：内建 `io_error_code()` 只读返回上次非致命 I/O 的原因码：`0` 无错误；`2` ENOENT 不存在；`13` EACCES 权限不足；`21` EISDIR 是目录；`1` 其他失败。解释档、默认 C 后端（多段）、`--legacy` 三档同码；`clear_error()` 同时清零原因码。`fs.read()` 按原因分级文案，`fs.append()` 读失败时不发起写、不清空读原因。回归用例见 `lumen/tests/io_error_code.rs`。
- **`exists` 不再依赖 shell**：改为 `stat(2)` 判定，路径可含单引号等 shell 元字符，不区分文件 / 目录。
- **`time` 区分 CPU 时钟与墙钟**：`now_sec` / `ms_since` / `elapsed_str` 走 libc `clock()` 的 CPU tick，受调度与 CPU 占用影响，用于性能计时；`wall_now` / `wall_ms_since` / `wall_elapsed_str` 走墙钟 `time_ms()`（Unix 纪元毫秒），用于墙上时间戳。纯解释档（`run_capture`）已接入时钟源，extern `clock` 与内建 `time_ms` 在解释档、JIT、C 原生后端均可调用。
- **多段编译 extern 包装去重（本轮已修）**：此前分模块编译时 extern 包装函数在每个编译单元都生成一份定义，多模块 + extern 会报 `multiple definition of lm_ext_<name>`，`std/time.lm` 因此在默认 `lumen build` 路径下链接失败。现改为「第一个模块出唯一一份包装定义，其余模块只出原型声明」（`codegen::generate_fast_module_owning` 的 `own_wrappers`，与结构体描述表的去重口径一致）；`std/examples/time_demo.lm` 已能在默认多段编译路径下构建并运行。
- **第三批明确不做**（运行时无对应能力，不硬造）：目录遍历、文件删除 / 重命名、创建目录、`sleep`、本地时区换算。墙钟时间已由内建 `time_ms()` 与 `std/time` 的 `wall_*` 接口提供；UTC 日期 / 星期 / 格式化已由 `std/date`（§2.12）补上，本地时区 / 夏令时换算仍不在范围。

## 4.5 第四批：框架层（v0.11.0）

第四批不是「更多小工具」，而是一整层**框架**：GUI、HTTP、日志、配置、调度。它们建立在编译器内置
原语（`gui_*` / `net_*` / `sys_*`）之上，函数清单与边界在 **`docs/framework.md`** 里逐个列出，
这里只给索引：

| 模块 | 前缀 | 导出数 | 用途 |
|---|---|---|---|
| `std/gui.lm` | `g` | 27 | 窗口、事件解码、主题、矩形切分、柱/线/仪表/迷你趋势图 |
| `std/widgets.lm` | `wg` | 9 | 标题栏、面板、标签、按钮、进度条、徽章、键值行、分隔线、表头 |
| `std/net.lm` | `ne` | 11 | TCP 封装 + HTTP 客户端（`ne_client_get/post`） |
| `std/http.lm` | `ht` | 17 | HTTP/1.1 服务端：解析、路由、序列化、静态文件 + MIME + 逃逸防护 |
| `std/path.lm` | `pt` | 9 | 纯字符串路径运算 + 递归列文件 |
| `std/log.lm` | `lg` | 9 | 分级日志、时间戳、尾部读取 |
| `std/config.lm` | `cf` | 8 | `key = value` + `[section]` + 环境变量优先 |
| `std/rand.lm` | `rd` | 6 | 确定性伪随机（32 位 LCG） |
| `std/task.lm` | `tk` | 11 | 周期调度器 + 基于 `chan`/`shared` 的线程池 |
| `std/app.lm` | `ap` | 7 | 应用容器：装机信息、uptime、ASCII 横幅、状态 JSON |

写框架层代码时必须记住的三条（血泪）：

- `substr` 是**严格越界**语义（`hi > #s` 返回空串并写错误槽），截断必须自己夹长度。
- 错误槽是**全局且粘滞**的：读文件前先 `clear_error()`，否则上一处失败会污染判断。
- 同一程序里 `std/fs.lm` 与 `std/string.lm` 都导出 `join`，同时 import 会重名报错——二选一。

## 5. 示例与测试

- 可运行示例在 `std/examples/`，每个示例配 `std/examples/expected/<名>.out` 黄金输出：
  - `math_demo.lm`：数学函数与负指数 / 负平方根边界。
  - `string_demo.lm`：字符串功能、中文 9 字节证据、解析失败与大小写转换。
  - `list_demo.lm`：数组聚合、反转、排序、换行拼接与空数组最值。
  - `boundary.lm`：空串 / 中文串 / 负数 / 越界区间 / 除零保护 / 解析失败集中断言。
  - `map_demo.lm`（第二批）：写入 / 覆盖 / 查找 / 删除、空表边界、扩容后全部查回。
  - `set_demo.lm`（第二批）：增删查、升序输出、并集 / 交集、空集与自并。
  - `json_demo.lm`（第二批）：各序列化原语、中文 / 引号 / 反斜杠 / 换行 / 制表 / 控制字符转义、对象拼接与奇数键值对报错。
  - `fs_demo.lm`（第三批）：写 / 读回、追加、exists 真假、缺失文件读取兜底、join 斜杠处理、lines 空文本 / 末尾换行 / 中间空行边界。
  - `time_demo.lm`（第三批）：计时单调性、毫秒非负、`elapsed_str` 定死格式；耗时数值随调度波动，故不提供黄金输出，只断言单调性与格式。
  - `cli_demo.lm`（第五批）：自构造参数数组，演示长旗等号 / 空格取值、短旗簇、空值、`--` 终止与缺失旗错误槽。
  - `date_demo.lm`（第六批）：闰年 / 月末天数、纪元锚点、1970 前负毫秒、解析往返、星期中英文名、自定义格式占位符与非法日期解析兜底。
  - `seq_demo.lm`（第七批）：`int[]` / `string[]` / `float[]` 的聚合、查找、反转、take/skip 夹紧、最值，以及空表与找不到边界。
- 测试：`lumen/tests/stdlib.rs`（收集 `std/examples/*.lm` 中所有带黄金输出的示例；无黄金输出且不在 `NATIVE_ONLY` 豁免表里的示例会直接判失败，防止漏写 expected 逃过对拍）、`lumen/tests/stdlib2.rs`（第二批三个示例）、`lumen/tests/stdlib3.rs`（第三批 `fs_demo` 双档三向对拍 + 边界断言；`time_demo` 解释档与原生后端单调性与格式断言）、`lumen/tests/stdlib4.rs`（第四批 `sort` / `test`：随机 1000 元素与插入排序参照实现比对、空 / 单元素 / 已排序 / 逆序四类边界、二分查找命中与未命中、断言家族计数与差异打印，解释档与 C 后端输出逐字节一致）、`lumen/tests/stdlib_string_utf8.rs`（S32 码点 API：中文 / 4 字节 emoji 的码点计数与切片边界、截断不切半字符、`utf8_valid` 对截断 / 超长 / 代理区 / 超范围 / 裸续字节判 false、`split_lines` 三种形状、`replace_all` 空 from 与未命中；解释档、fast 后端、`--legacy` 三档逐字节一致）、`lumen/tests/stdlib_json_parse.rs`（S35 JSON 解析侧：六类合法文档与全部非法边界、`json_error` 偏移与原因、类型判定、原始片段保留、转义 / `\uXXXX` / 代理对解码、四类取值兜底、容器长度与键顺序、路径越界 / 类型错配 / 叶子下钻、重复键后者覆盖、200 / 250 层嵌套；解释档、fast 后端、`--legacy` 三档逐字节一致）、`lumen/tests/stdlib_cli.rs`（`std/cli`：空数组 / 纯位置 / 长短混合 / `--key=value` / `--key value` / `-abc` / `--` 终止 / `--key=` 空值 / 重复键覆盖 / 未知裸 `-x` 及 `-o=x`、裸 `-` 边界；解释档与 C 后端逐字节一致）、`lumen/tests/stdlib_date.rs`（`std/date`：闰年 2000 / 1900 / 2024、月末 2 月 / 12 月、跨年秒跨、1970 前 `-1`、2026-12-29 06:00:00 往返、纪元锚点周几、星期中英文名、自定义格式占位符、闰年日合法 / 平年 2 月 29 非法、三类非法日期解析兜底；解释档与 C 后端逐字节一致）、`lumen/tests/stdlib_seq.rs`（`std/seq` 函数级泛型序列工具：`int[]` / `string[]` / `float[]` 求和、查找、反转、take/skip 夹紧、最值，空表与找不到边界；解释档、fast 后端、`--legacy` 三档逐字节一致并对黄金输出）。对每个可黄金比对的示例分别跑解释档与 C 后端，三向比对（解释档 == 编译档 == 黄金输出，逐字节一致）；边界用例在两档下单独断言关键行。
- 运行：

```bash
cd lumen && cargo test --offline          # 含 stdlib 两档对拍
FAST=1 ./verify.sh                         # 仓库原有 21 个示例双档比对，不受 std/ 影响
```
