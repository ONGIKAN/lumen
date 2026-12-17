# 示例程序

每个 `.lm` 都有一份 `expected/<名字>.out` 黄金输出，由 `lumen/tests/interp.rs` 自动比对。
修改任何示例后重新生成：

```bash
cd lumen && cargo build
cd .. && for f in examples/*.lm; do b=$(basename $f .lm); \
  ./lumen/target/debug/lumen run "$f" > "examples/expected/$b.out" 2>&1; done
cd lumen && cargo test
```

| 文件 | 验证的语言特性 |
| --- | --- |
| `hello.lm` | 函数、`;` 分隔、数组、映射、`..`、`#`、for 区间 |
| `fib.lm` | 递归、`while`、局部遮蔽、大整数（fib(50)=12586269025） |
| `containers.lm` | 数组引用语义、映射缺失键返回零值、`for k,v in m`、嵌套容器 |
| `structs.lm` | 结构体值语义 vs 数组字段的共享缓冲（§5.3）、传参深拷贝、缺省字段补零 |
| `strings.lm` | 7 个字符串内建、字节下标、`parse_*`、字符串比较 |
| `sort.lm` | 原地修改数组、双重循环、块内声明 |
| `wordcount.lm` | 映射当哈希表、字符串扫描、`substr`、累加 |
| `control.lm` | `break`/`continue` 与步进的交互、降序 for、整除截断、混合类型比较 |
| `mini_parser.lm` | **用 Lumen 写递归下降解析器**：优先级、括号、负号、1 元数组当可变位置 |
| `concurrent.lm` | `spawn`/`future`/`chan`/`shared`：4 线程归约、通道收发、原子自增与 CAS |
| `parfor.lm` | `parfor` 按块分到线程，体内不可改外层变量（E3017），结果经 `shared` 汇总 |
| `ffi.lm` | **调用 C 库**：`extern "m"` 用数学库、`extern fn` 用 libc；参数/返回值跨 ABI 转换 |

`mini_parser.lm` 是自举的前置验证：它证明 Lumen 自身足以承载 lexer/parser 这类工作
（无闭包、结构体是值类型这两个限制都能用"1 元数组当可变槽"绕开）。