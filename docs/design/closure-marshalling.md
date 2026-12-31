# S3c2 闭包跨边界封送设计文档（closure marshalling）

> 状态：设计稿（Wave-14 设计文档岗，未写任何代码）。对应 `dev/BACKLOG.md` S3c2：
> 「`Value::Closure` ↔ `lm_fnobj`、闭包进容器 / 跨函数传递（env 回收部分已由 S24 接手）」。
> 本文现状断言均标注源码位置（`文件:行`）；形状行为为本轮在 debug 编译器上实测，探针与输出见 §3。
> 配套既有文档：`docs/closure-env-lifetime.md`（env 所有权 / 回收边界）、`docs/JIT-CLOSURE.md`
> （JIT 闭包三阶段现状）。

## 1. 两侧闭包表示（读代码后的事实）

### 1.1 解释档（Rust 侧）

- 值类型：`Value::Closure(Rc<ClosureVal>)`（`lumen/src/value.rs:28`）；`ClosureVal` 字段
  `params: Vec<Param>`、`ret: Type`、`body: Block`、`caps: Vec<(String, Value)>`
  （`value.rs:32-38`）。
- env 就是 `caps` 这张按名快照的表：闭包字面量求值时，对 `free_vars` 候选集逐个在当前作用域
  取值塞进 `caps`（`lumen/src/interp.rs:1075-1088`）。快照语义：结构体深拷贝，数组 / 映射只拷
  句柄（`value.rs:142-154` `deep_copy`；`interp.rs:502-507` 形参 / 返回值结构体同样深拷贝）。
- 调用：`call_value` 识别 `Value::Closure` 后进 `call_closure`；新开作用域，先声明捕获值、再声明
  形参，解释执行函数体（`interp.rs:467-533`）。容器（数组 / 映射 / 结构体 / chan）内部存的就是
  `Value`，因此闭包值天然可以被容器持有，不需要额外装箱层。
- 判等：`values_equal` 逐变体匹配，`Value::Closure` 没有专属分支，落到兜底 `_ => false`
  （`interp.rs:1580-1596`）；即使两边是同一个 `Rc` 别名也判不等。

### 1.2 原生档（C 运行时侧）

- 统一间接调用约定：`typedef lm_val (*lm_fnp)(void* ep, i64 argc, lm_val* a)`；
  `typedef struct { lm_fnp fp; void* ep; } lm_fnobj;`（`lumen/src/rt.rs:1071-1072`）。
- `lm_mkfn(fp, ep)` 在堆上 `malloc` 一个 `lm_fnobj`，包成 `T_FN` 类型的 `lm_val` 返回
  （`rt.rs:1073-1079`）；`lm_call_fn(f, argc, a)` 校验 `T_FN` 后经 `o->fp(o->ep, …)` 间接调用
  （`rt.rs:1080-1084`）。**运行时 fnobj 设施已经存在**，不是待新建。
- 代码生成侧：`gen_closure` 为每个闭包字面量生成一个 helper 函数
  `static lm_val lm_cl_{n}(void* ep, i64 argc, lm_val* a)` 和一个 env 结构体
  `lm_cl_{n}_env { lm_val <捕获名>; … }`；env 由 `malloc` 分配，捕获值经 `lm_clone` 快照写入；
  零捕获时 `ep = NULL`（`lumen/src/codegen.rs:2568-2679`）。
- 变量持有闭包时的调用：`gen_closure_call` 按变量类型 `Type::Fn(..)` 判定，打包成 `lm_val` 数组走
  `lm_call_fn`（`codegen.rs:2682-2704`）；表达式形式的可调用值（数组元素等）在 `gen_call` 兜底
  路径同样走 `lm_call_fn`（`codegen.rs:2837-2852`）。
- env 释放：原生后端 env `malloc` 后**没有对应释放**（`codegen.rs:2671-2678`），与数组 / 映射缓冲
  同口径，进程结束随释放；JIT 后端的 env 是另一套 8 字节槽位布局，见 `docs/closure-env-lifetime.md` §1。
- 类型标注：`Type::Fn(Vec<Type>, Box<Type>)`（`ast.rs:181`）；局部 / 形参 / 返回值位置都能写
  `fn(…) -> T`；检查器把 `Type::Fn` 当作无自然零值类型（`codegen.rs:1679`、`checker.rs:42-51`）。

### 1.3 两侧对应关系

| 概念 | 解释档 | 原生档 |
|---|---|---|
| 闭包句柄 | `Value::Closure(Rc<ClosureVal>)` | `lm_val{ t=T_FN, u.p=lm_fnobj* }` |
| env | `caps: Vec<(String, Value)>` | `lm_cl_{n}_env` 堆块，`ep` 隐藏首参 |
| 捕获快照 | 结构体深拷贝、容器拷句柄 | `lm_clone` 逐槽拷贝（`rt.rs:1087-1095`） |
| 调用 | `call_closure` 新开作用域 | `lm_call_fn` → `fp(ep, argc, a)` |
| 跨容器持有 | 容器存 `Value`，直接可放 | 容器存 `lm_val`，`T_FN` 走指针槽 |

## 2. 与 S24（env 回收边界）的衔接

- S24 已落地的范围：JIT 后端里「绑定到局部、按名调用、未逃出当前词法块」的闭包，env 在块边界 /
  `return` 点归还；IIFE 即时归还（`docs/closure-env-lifetime.md` §3.2、§3.3）。
- S24 保守不释放的逃逸形状（容器、跨函数实参、返回值、重绑）在 JIT 扫描阶段整体判否，外层退回
  解释执行，JIT 根本不物化 env（`docs/closure-env-lifetime.md` §4 清单 1-6；`docs/JIT-CLOSURE.md`
  §2.3）。
- 本包（S3c2）要做的是**让这些逃逸形状在三档都语义正确**：闭包能进容器 / 跨函数 / 跨模块流转，
  调用结果逐字节一致。env 回收仍按 S24 的保守口径——封送正确性先行，逃逸 env 的 RC / 末使用点
  回收留到封送链路打通之后（`docs/closure-env-lifetime.md` §7 的前提 1、2）。
- 顺序红线：不能在句柄还不能装箱流转时先插桩 RC；跨边界漏一次 retain/release 就是 use-after-free
  （`docs/closure-env-lifetime.md` §6）。本包不引入引用计数 / GC。

## 3. 跨边界形状清单（本轮实测）

> 实测环境：worktree `HEAD=2f84d17`，`cargo build --offline` debug 编译器；解释档 `lumen run`，
> 原生档 `lumen build`（检查器报错的形状用 `LUMEN_NO_CHECK=1` 仅测代码生成是否落地）。
> 探针形状与输出逐条列出；标「未测」的本轮没有跑，不做推断。

| # | 形状 | 解释档现状 | 检查器现状 | 原生档现状 | 代码依据 / 实测 |
|---|---|---|---|---|---|
| 1 | 闭包进数组，下标取回再调用 | 可用，返回 42（`21*2`） | 类型标注必须写成 `(fn(int)->int)[]` 加括号；裸 `fn(int)->int[]` 被解析为「返回 `int[]` 的函数类型」，空数组推断报 E3015 | 加括号后编译通过、运行 42；`LUMEN_NO_CHECK=1` 下裸标注也能编出可运行二进制 | 解析：`parser.rs:351-358` 类型后缀循环；空数组推断：`checker.rs:731-750`；调用兜底：`codegen.rs:2837-2852` |
| 2 | 闭包进 map，按键取回再调用 | 可用，返回 42 | `map[string, fn(int)->int]` 检查通过 | 编译通过、运行 42 | map 值类型单独解析：`parser.rs:390-398`；原生 map 存 `lm_val`：`rt.rs:152` |
| 3 | 结构体字段持有闭包，经字段调用 | 可用，返回 42 | **拒绝**：`b.f(...)` 被路由成方法调用，报 E3014「`Box` 没有方法 `f`」 | **未接通**：`gen_call` 把 `Exp::Field` 形参直接送方法分派，闭包字段调用走不到 `lm_call_fn`，探针无任何输出（stdout 为空、rc=0，应为 42） | 检查器：`checker.rs:1053-1056`（先入 `check_method`，Fn 调用兜底在 `1060-1082`，到不了）；代码生成：`codegen.rs:2838` `!matches!(callee, Exp::Field(..))` 排除了 Field 兜底 |
| 4 | 闭包作实参传给跨函数 | 可用，返回 42 | 检查通过（形参 `fn(int)->int`） | 编译通过、运行 42 | 闭包值调用：`interp.rs:469`；原生形参按 `lm_val` 装箱传入：`codegen.rs:2706-2736` |
| 5 | 闭包作返回值返回 | 可用，返回 42 | 检查通过（返回类型 `fn(int)->int`） | 编译通过、运行 42 | 闭包字面量求值：`interp.rs:1075-1088`；helper 签名 `void* ep, i64 argc, lm_val* a`：`rt.rs:1071` |
| 6 | 闭包进 chan，send 后 recv 取回调用 | 可用，返回 42 | 检查通过（`chan[fn(int)->int]`） | 编译通过、运行 42；send 经 `lm_clone` 拷贝句柄 | `rt.rs:1524-1537`；chan 元素类型检查：`checker.rs:1088-1101` |
| 7 | 闭包判等（`==` / `!=`） | 恒 `false`：同一 `Rc` 别名也不等 | 检查通过（不拦比较） | 恒 `false`：`T_FN` 在 `lm_eqv` 走 `default: return 0` | 解释档兜底：`interp.rs:1595`；原生兜底：`rt.rs:484-510`（`T_FN` 无专属分支） |
| 8 | 闭包进 future / shared | 未测 | 未测 | 未测 | `Type::Future / Shared` 零值 `Vvoid`：`codegen.rs:1679`；本轮不宣称可用 |
| 9 | 闭包句柄整体重绑（`c = <另一个闭包>`） | 解释档可跑 | 未单独实测 | JIT 扫描器判否退回解释（既有口径） | `docs/JIT-CLOSURE.md` §2.5.6、§4.5 s4 |
| 10 | 捕获容器的闭包进容器 / 跨函数 | 解释档可快照 | 未单独实测 | JIT 退回解释；原生后端按装箱 `lm_val` 快照 | `docs/JIT-CLOSURE.md` §2.3、§4.5 s7 |

### 3.1 形状 1 的语法歧义（现存坑，先记档）

`fn(int)->int[]` 按现有 `type = base { "[" "]" }` 产生式（`parser.rs:351-358`）解析为
`fn(int) -> int[]`，而不是 `(fn(int)->int)[]`。要写「闭包数组」必须靠 `(T)` 括号
（`parser.rs:364-369`）：`local fs: (fn(int)->int)[] = []`。第一版封送落地时应在检查器 / 报错
文案里点明这个括号要求，避免用户写成裸标注后拿到 E3015 空数组推断错误。

### 3.2 JIT 档现状（既有结论，本轮未重测）

- 闭包进容器、作跨函数实参、作返回值、句柄重绑：扫描器整体判否，外层函数留在解释器，JIT 不物化
  env（`docs/closure-env-lifetime.md` §4；`docs/JIT-CLOSURE.md` §4.2 e1/e2、§4.5 s7/s9）。
- 已进 JIT 的形状仅限：零捕获 / 标量捕获闭包在声明它的函数体内直接调用，含嵌套句柄链式调用
  （`docs/JIT-CLOSURE.md` §2.1、§2.4、§2.5）。
- 封送链路打通后，JIT 要放开这些形状必须先有 fnobj 装箱与间接调用入口；当前机器码只有直接
  `FuncRef` 调用，没有 `call_indirect`（`docs/JIT-CLOSURE.md` §3.1）。

## 4. 影响文件清单（逐个写清改成什么）

> 本包只出设计，不改代码。下列为落地施工口径。

| 文件 | 现状位置 | 要改成什么 |
|---|---|---|
| `lumen/src/value.rs` | `Closure(Rc<ClosureVal>)` 28、`ClosureVal` 32-38 | 容器持有已成立；判等补 `Closure` 分支：别名按 `Rc::ptr_eq` 判定，语义相等暂不做（与数组 / 映射句柄口径一致，`interp.rs:1589-1590`） |
| `lumen/src/interp.rs` | `call_value` 467-480、`call_closure` 483-533、`values_equal` 1580-1596、方法调用 945-957 | 表达式调用兜底先查被调值类型 `Type::Fn`，再进方法分派；`values_equal` 补 `Closure` 别名比较；闭包作 chan / map / 结构体元素的求值路径补齐对拍 |
| `lumen/src/checker.rs` | 方法路由 1053-1056、Fn 调用兜底 1060-1082、`check_method` 1086 起、`assignable` 626-631 | `recv.m(...)` 先看 `recv` 字段 / 元素类型是否 `Type::Fn`：是则走闭包调用校验（形参个数 / 类型），不进 `check_method`；`assignable` 对同形 `Fn` 类型结构相等；补「闭包数组必须加括号」的明确报错 |
| `lumen/src/codegen.rs` | Field 排除兜底 2838、`gen_closure` 2568-2679、`gen_closure_call` 2682-2704、结构体 kinds 688-700 | `gen_call` 的 Field 形参先按字段类型查 `Type::Fn`，命中则打包走 `lm_call_fn`（与索引元素路径同口径）；结构体字段为 `Fn` 时 kind 保持 `0` 装箱（现状已成立，补回归用例）；env 生命周期仍按 S24 保守口径，不插桩释放 |
| `lumen/src/rt.rs` | `lm_fnobj` 1071-1084、`lm_eqv` 484-510、`lm_clone` 1087-1095 | `lm_eqv` 补 `T_FN` 分支：fnobj 指针相等即相等（别名语义）；不做闭包体深比较；确认 `lm_clone` 对 `T_FN` 只拷句柄（现状非结构体原样返回，1089-1090） |
| `lumen/src/jit.rs` / `lumen/src/jit_rt.rs` | 扫描器句柄守卫、`CapTy::EnvPtr`（`docs/JIT-CLOSURE.md` §2.5） | 第一版**不动** JIT 放开范围：逃逸形状继续退回解释；待原生 / 解释档封送对拍全绿后，再评估 fnobj 装箱 + 间接调用入口（`call_indirect`） |
| `lumen/src/builtins.rs` | `push` 数组元素一致性（`checker.rs:1197-1213` 走表内特判） | 元素类型为 `Fn` 时复用同一套可赋值校验；`send` / 容器内建不新增签名 |
| `lumen/tests/` | 现有 `jit_closure*.rs` 只覆盖同函数内调用 | 新增三档对拍用例：数组 / map / 结构体字段 / 实参 / 返回值 / chan 六种形状，解释档 = fast 原生 = `--legacy` 原生逐字节一致；判等用例断言两侧同为 `false` |
| `selfhost/parser.lm` | AST 节点段 12-22，**无闭包节点**（kind 到 67 `SharedCtor`） | 现状自举编译器不解析闭包字面量；本包不要求 selfhost 源码使用闭包。若后续要让 lumenc2 编闭包程序，需追加闭包节点编号与 `codegen_part.lm` 输出，排在封送链路 Rust 侧稳定之后 |
| `selfhost/codegen_part.lm` | 无 fnobj / mkfn 输出 | 同上；第一版不动 |

## 5. 自举固定点影响判断

- **本包第一版不要求 `selfhost/*.lm` 使用闭包**，因此不触碰 `compiler.lm` 语法来源；固定点风险低。
- 改动集中在 `lumen/src/{value,interp,checker,codegen,rt}.rs` 与测试；`rt.rs` 若补 `T_FN` 判等分支，
  当轮必须 `python3 selfhost/sync_rt.py` 重生成 `selfhost/rt.c` 并一起提交（`dev/ORG.md:66`），
  闸门：`tests/builtin_selfhost_parity.rs` 与 `bootstrap.sh` 第 6 步框架冒烟。
- 不新增内建 → 不需要同步 `selfhost/codegen_part.lm` 内建表（`dev/ORG.md:60`）。
- 若落地轮次需要给自举前端补闭包 AST 节点：节点编号接续现有段追加在末尾，`Node` 新字段只追加
  （`dev/ORG.md:71`），`python3 selfhost/mk.py` 后 `git diff --stat selfhost/compiler.lm` 为空。

## 6. 分步落地与每步可判定验收

> 命令口径来自 `dev/ORG.md:49-56`；每步全绿才进下一步。

### M1：检查器 + 原生调用路径接通「结构体字段闭包」

- 改动：`checker.rs` Field 调用先判 `Type::Fn`；`codegen.rs` Field 形参补 `lm_call_fn` 兜底；
  `rt.rs` `lm_eqv` 补 `T_FN` 别名比较；解释档 `values_equal` 同步。
- 验收：
  1. `export PATH=$HOME/.cargo/bin:$PATH && cd lumen && cargo build --release --offline && cargo test --offline` 全绿。
  2. 新增探针：结构体字段存闭包、字段调用，三档输出一致（本轮实测原生档返回 0 的形状应变为 42）。
  3. `FAST=1 ./verify.sh` 21/21；`./bench/fastcmp.sh` 零问题。
  4. `./selfhost/bootstrap.sh` `C1 == C2`；`sync_rt.py` 后 `selfhost/rt.c` 与 `rt.rs` 一致。

### M2：容器封送对拍（数组 / map / chan / 返回值 / 实参）

- 改动：补齐检查器对 `Fn` 元素 / 返回类型的可赋值校验；明确「闭包数组加括号」报错；
  原生侧确认容器存 `T_FN` 句柄路径（现状多数已通，补回归锁死）。
- 验收：
  1. `cargo test --offline` 全绿；新增六种形状三档对拍，stdout 逐字节一致。
  2. 判等用例：两个不同闭包、同一闭包别名，两侧结果一致为 `false`（别名口径按 M1 定的指针相等）。
  3. `FAST=1 ./verify.sh` 21/21；`./bench/fastcmp.sh` 零问题；`./bench/guard.sh` 中位数不超基线容差。
  4. JIT 调试集合：逃逸形状仍在退回解释名单内，既有可 JIT 函数不掉出（`docs/JIT-CLOSURE.md` §3.3）。

### M3：缺口补齐与文档同步

- 改动：future / shared 持有闭包的可用性核对（能用则补用例，不能用则报错文案写清）；
  `Lumen-语法规格.md` 闭包一节按现状修正（规格 §292 称闭包「可以进数组」，需补上括号要求与
  结构体字段调用口径）；`docs/closure-env-lifetime.md` 逃逸清单标注哪些已在原生 / 解释档接通。
- 验收：
  1. 全量闸门：`cargo test --offline`、`FAST=1 ./verify.sh`、`./bench/fastcmp.sh`、`./bench/guard.sh` 全绿。
  2. `./selfhost/bootstrap.sh` 固定点成立；`mk.py` 生成物 diff 为空。
  3. 未测形状（future / shared、捕获容器闭包）在文档里标「未测 / 退回解释」，不写可用结论。

### M4（后续轮，非本包承诺）：JIT 放开逃逸形状

- 前置：M1-M2 三档对拍稳定；fnobj 装箱进入 JIT 值模型；补间接调用入口。
- 验收口径参照 `docs/JIT-CLOSURE.md` §3.3：解释档黄金输出逐字节一致、`[jit] ok` 集合只增不减、
  退回解释形状输出仍一致、`cargo test` / `fastcmp` / `guard` 全绿。

## 7. 第一版不做 / 风险

### 7.1 明确不做

- **引用计数 / GC / 末使用点自动回收**：不做。逃逸 env 仍按 S24 保守泄漏，进程结束随释放
  （`docs/closure-env-lifetime.md` §6）。
- **闭包深比较 / 按值判等**：第一版 `==` 只做句柄指针相等；闭包体、捕获值内容不参与比较。
- **JIT 档放开容器 / 跨函数 / 返回值封送**：留给 M4；本包只保证退回解释时三档语义一致。
- **闭包进 future / shared 的专门支持**：M3 核对现状，不提前设计共享所有权语义。
- **跨模块 fnobj 签名核对**：闭包类型作 extern 形参 / 返回的一致性校验依赖类型系统既有口径，
  本包不新增跨模块签名比对设施。
- **自举编译器支持闭包字面量**：不改 `selfhost/*.lm` 语法来源。

### 7.2 风险与对冲

| 风险 | 触发条件 | 对冲 |
|---|---|---|
| 句柄跨容器流动后误用悬垂 env | 原生 env 只 malloc 不 free，容器 / 返回值持有后原作用域退出 | 第一版维持 S24 保守口径：不提前释放；任何释放插桩等封送链路与 RC 前提齐备后再做（`docs/closure-env-lifetime.md` §7） |
| 检查器放宽后把不兼容闭包类型互赋放过 | `assignable` 现状只做 `want == got`（`checker.rs:626-631`） | 同形 Fn 结构相等校验；补异构签名闭包互赋的拒绝用例 |
| 原生 Field 调用接通后误吞方法名 | `recv.m` 既有 chan / future / shared 方法分派 | 先判 `recv` 静态类型：容器 / shared / chan 走方法，结构体 `Fn` 字段走闭包调用，两路互斥 |
| 紧凑数组 / SARR 被闭包元素污染 | 闭包 `lm_val` 装箱进数组 | 元素为 `Fn` 时 kind 落 `0` 装箱；紧凑布局候选只按标量类型判定（`codegen.rs:688-700`、`dev/ORG.md:65`） |
| 三档口径漂移 | 解释档已能跑的形状，原生 / JIT 行为不同 | 每种形状落三档对拍用例；退回解释的形状输出必须与解释档逐字节一致 |
| 自举链被封送改动波及 | `rt.rs` 改动未同步 `rt.c` | 当轮 `sync_rt.py` + parity 测试 + 框架冒烟闸门（`dev/ORG.md:66`） |

## 8. 未能核实 / 留待落地轮确认的点

- future / shared 持有闭包（形状 8）本轮未跑探针；`codegen.rs:1679` 把 `Future / Shared / Fn`
  零值都置 `Vvoid`，真实存取路径需 M3 开工时实测后再下结论。
- 解释档闭包存入数组 / map 后，捕获值与容器句柄的别名共享语义（结构体深拷贝、数组 / 映射拷句柄，
  `value.rs:142-154`）在跨函数返回后是否有既有测试锁住，本轮未逐条核对；M2 补对拍时确认。
- 自举前端补闭包节点的工作量未估算：`selfhost/parser.lm` 当前无闭包表达式节点，`codegen_part.lm`
  也无 fnobj 输出；M4 之前若有用户程序要求 lumenc2 编闭包，需单列工作包评估。
- 原生 env 块边界回收与 S24 JIT env 回收不是同一套布局（`codegen.rs:2610-2615` 装箱 lm_val 槽 vs
  JIT 8 字节槽）；两套回收口径何时合并，本包不下结论。

## 9. Wave-18 形状矩阵（2026-12-30，P2 只读探测包）

> 基线 `fbe5042`（v0.20.0）；探测与回归用例：`lumen/tests/closure_shapes_matrix.rs`。
> 本节形状与 §3 的 10 条不重复；每条 `.lm` 源与期望输出都在该测试文件内可复现。
> 四档口径（`lumen --help` / `src/main.rs` 核实；本语言没有独立 `--interpret` 子命令）：
>
> | 档位 | 命令 | 说明 |
> |---|---|---|
> | interp | `LUMEN_NO_JIT=1 lumen run X.lm` | 树遍历解释执行，JIT 关闭 |
> | jit | `lumen run X.lm` | 热函数进 cranelift 机器码；逃逸形状按既有口径退回解释 |
> | fast | `lumen build X.lm -o prog && ./prog` | 默认 fast 多段 C 后端 |
> | legacy | `lumen build --legacy X.lm -o progL && ./progL` | 旧单 TU C 后端 |

### 9.1 判定矩阵

| # | 形状 | interp | jit | fast | legacy | 分类 |
|---|---|---|---|---|---|---|
| S1 | 闭包存结构体字段，结构体作实参跨函数传入，被调函数里调字段闭包 | rc=0 `42` | rc=0 `42` | rc=0 `42` | rc=0 `42` | 全档一致通过 |
| S2 | 闭包从函数返回：先绑名字再调用；另探立即调用 `make_adder(100)(5)`；捕获外层形参 | rc=0 `13`/`105` | 同 | 同 | 同 | 全档一致通过 |
| S3 | 闭包作实参传给 `store`，存进结构体字段，返回后延迟调字段闭包 | rc=0 `42` | rc=0 `42` | rc=0 `42`（Wave-19 已修） | rc=0 `42`（Wave-19 已修） | 全档一致通过 |
| S4 | 闭包捕获结构体字段 `p.x` | rc=0 `11` | rc=0 `11` | rc=0 `11` | rc=0 `11` | 全档一致通过 |
| S5 | 闭包捕获数组元素 `a[0]` | rc=0 `42` | rc=0 `42` | rc=0 `42`（Wave-19 已修） | rc=0 `42`（Wave-19 已修） | 全档一致通过 |
| S6 | 闭包捕获另一个闭包（外层局部 `g` 是闭包值，内层调它） | rc=0 `42` | rc=0 `42` | rc=0 `42` | rc=0 `42` | 全档一致通过 |
| S7 | 两层闭包：外层返回中层闭包，中层返回内层闭包，两层各捕获外层变量 | rc=0 `6` | rc=0 `6` | rc=0 `6`（Wave-19 已修） | rc=0 `6`（Wave-19 已修） | 全档一致通过 |
| S8 | `for` 循环内逐个建闭包存数组，循环结束后再调用 | rc=0 `1`/`2`/`3` | 同 | 同 | 同 | 全档一致通过（env 按创建当轮快照，非共享终值） |
| S9 | 结构体在函数内构造、按值返回，回到 main 后调字段闭包 | rc=0 `42` | rc=0 `42` | rc=0 `42`（Wave-19 已修） | rc=0 `42`（Wave-19 已修） | 全档一致通过 |
| S10 | 闭包体内对调用结果加 `?` 后缀（与错误传播 / 早退混用） | rc=0 `[\t\t]` | 同 | 同 | 同 | 全档一致通过（短路分支本轮未用用户层探针触发，见 §9.4） |
| S11 | 闭包值进 `spawn`（`spawn f(1)`，`f` 是局部闭包） | rc=1 编译拒绝 E3013（Wave-19 已统一） | rc=1 编译拒绝 E3013（Wave-19 已统一） | rc=1 编译拒绝 E3013 | rc=1 编译拒绝 E3013 | 全档一致（编译期拒绝） |
| S12 | 闭包捕获 map 元素 `m["k"]` | rc=0 `42` | rc=0 `42` | rc=0 `42` | rc=0 `42` | 全档一致通过 |
| S13 | 数组元素是结构体，字段持闭包；取出元素结构体后调字段闭包 | rc=0 `42` | rc=0 `42` | rc=0 `42` | rc=0 `42` | 全档一致通过 |
| S14 | 闭包作实参传给普通函数，内部被链式调用两次（标量捕获跨函数） | rc=0 `25` | rc=0 `25` | rc=0 `25` | rc=0 `25` | 全档一致通过 |

### 9.2 分类统计（14 条）

> **Wave-19 收盘后口径（2026-12-31，v0.22.0）**：14 条形状**全部四档一致**——
> 全档一致通过 13 条（S1–S10、S12–S14，其中 S3/S5/S7/S9 由 Wave-19 P2 修复），
> 全档一致编译期拒绝 1 条（S11，Wave-19 P3 统一口径）。静默错误仍为 0 条。
>
> Wave-18 当时的分类（历史留档）：全档一致 9 条；档间不一致 4 条（S3、S5、S7、S9，原生两档
> 代码生成失败）；S11 在 fast/legacy 编译期拒绝、在 interp/jit 运行时错误。

### 9.3 缺陷根因与证据（失败形状）

#### S3 / S9：返回结构体的局部类型未推断，字段 Fn 调用落空

- 现象：检查器通过（`lumen check` rc=0），fast / legacy 生成的 C 在 `lm_fn_main` 里落到
  `lm_fatal("codegen: 无法识别的成员调用 f")`，C 编译报 `void value not ignored as it ought to be`。
- 证据命令（探针源见测试文件 `s3_arg_to_field_delay_call` / `s9_struct_return_field`）：
  - `lumen build X.lm -o prog` → rc=1，stderr 关键行：
    `t4 = lm_fatal("codegen: 无法识别的成员调用 f"), Vvoid();`
- 根因：`codegen.rs` 局部绑定只给「带标注的局部 / 闭包字面量 / 结构体字面量」往 `vtypes`
  记类型（`codegen.rs:976-979`）；由函数调用返回得到的结构体局部（`local w = store(...)`、
  `local b = make()`）类型查不到，`type_of_exp`（`codegen.rs:368-378`）返回 `None`，
  字段 Fn 类型推断落空，调用落到方法分派兜底（`codegen.rs:2871-2905`）。
- 绕过：局部加类型标注 `local w: Wrap = store(...)` / `local b: Box = make()`，四档即通过
  （探针 `s3b_annot` / `s9b_annot` 实测 rc=0、`42`）。

#### S5 / S7：闭包 env 槽位名与 helper 形参 C 标识符冲突

- 现象：fast / legacy 生成的 helper `static lm_val lm_cl_N(void* ep, i64 argc, lm_val* a)`
  内，env 槽直接沿用捕获变量原名；捕获局部叫 `a` 时与形参 `a` 重定义：
  - `error: ‘a’ redeclared as different kind of symbol`
  - `lm_val a = lm_clone(e->a);`（env 槽）撞 `lm_val* a`（helper 形参）
  - S7 另报 `subscripted value is neither array nor pointer nor vector`（同一冲突的连带症状）。
- 证据命令：`lumen build X.lm -o prog` → rc=1，stderr 关键行见上；interp / jit rc=0 `42`（S5）/ `6`（S7）。
- 根因：`gen_closure`（`codegen.rs:2610-2660`）env 槽按 `lm_val <捕获名> = lm_clone(e-><捕获名>);`
  直出，未与 helper 形参（固定名 `a`）、闭包形参名做名字隔离。
- 绕过：捕获局部改不冲突的名字（`arr` / `va,vb,vc`），四档即通过（探针 `s5b_rename` / `s7b_rename` 实测）。

#### S11：`spawn` 不接受闭包值，且两档拒绝口径不一致

- 现象：
  - interp / jit：rc=1，`lumen runtime error: spawn 的目标函数 f 不存在  [main.lm:6]`
    （`interp.rs:1103` 只在顶层 `prog.items` 里按名查表）。
  - fast / legacy：rc=1，`error[E3013]: 函数 main: spawn 只能作用于顶层函数，f 不是`，
    连带 `error[E3002]: 函数 main: 未定义的名字 g`（`checker.rs:894-897` 同样只查顶层 `self.funcs`）。
- 语言现状：`spawn` 语法只接受具名函数调用（`Exp::Spawn(name, args)`，`parser.rs:1084-1090`），
  不接受闭包字面量 / 闭包变量；解释档在运行时才查表落空，原生档在检查期拒绝。
- 这是能力缺口 + 口径分裂两层问题：是否让 `spawn` 接收闭包值（fnobj 入 future）属产品决策，
  本轮只登记，不改代码。

### 9.4 留待下一轮核对的点

- S10 的 `?` 短路分支：本轮探针 `read_file_ok` 失败时返回空串、string 零值也是空串，
  四档输出一致但无法区分「`?` 短路返回零值」与「函数原样返回空串」；短路分支在闭包体内的
  一致性需要一个返回值可区分的失败探针（或内建错误值约定）再核。
- S8 循环闭包语义：四档均为每轮快照（输出 1/2/3）；若后续语言改成共享可变绑定，需要新对拍用例。
- 旧 §3 形状 8（future / shared 持有闭包）本轮仍未实测，结论保持「未测」。

### 9.5 下一轮可派的 3 条最小修复切法（Wave-18 留档，Wave-19 已全部落地）

1. **补齐返回结构体局部的类型推断（修 S3 / S9）**
   - 动文件：`lumen/src/codegen.rs`（局部绑定 vtypes 填充段 ~976 行；`type_of_exp` 368 行）。
   - 修法：局部初始化表达式为 `Call` 且被调函数有返回类型标注时，把返回的结构体类型写入
     `vtypes`；字段 Fn 推断失败时回退按函数返回类型表查字段。
   - 验收：S3 / S9 探针四档 rc=0、stdout `42`、stderr 为空；既有 287 个测试与
     `./bench/fastcmp.sh` 全绿；不改检查器判定逻辑。
2. **闭包 env 槽位名字隔离（修 S5 / S7）**
   - 动文件：`lumen/src/codegen.rs`（`gen_closure` env 槽生成段 2610-2660）。
   - 修法：env 槽与局部变量统一改名 `cap_<原名>`（helper 形参已用 `a0..`），消除与固定
     形参 `a` 及闭包形参名的重名；核对 env 槽之间、槽与形参两组名字互不冲突。
   - 验收：S5 / S7 探针四档 rc=0、stdout 分别 `42` / `6`；改名前后既有闭包回归用例输出
     逐字节一致。
3. **统一 spawn 拒绝口径（收 S11 口径分裂；能力缺口另立工作包）**
   - 动文件：`lumen/src/checker.rs`（spawn 目标校验 883-897）、`lumen/src/interp.rs`
     （spawn 查表 1091-1104）。
   - 修法：解释档在求值 `Spawn` 前先按静态类型 / 作用域判定目标不是顶层函数时，报与检查器
     同码的编译期错误（E3013 口径），不再留到运行时查表落空；若下一轮决定支持 spawn 闭包，
     再单列「fnobj 装箱进 future / future 持有闭包」工作包（对应 §3 形状 8 与 M4 前置）。
   - 验收：S11 四档都在编译期报同一错误码；既有 `v14_spawn.lm` / chan / future 测试不回归。

### 9.6 Wave-19 落地记录（2026-12-31，v0.22.0）

> 本节为**已合并代码**的留档，不是设计稿。探针与回归：`lumen/tests/closure_shapes_matrix.rs`
> （13 形状四档断言 + S11 编译期拒绝用例）、`lumen/tests/spawn_reject.rs`。

| 切法 | 改的文件 | 实际改法 | 四档实测 |
|---|---|---|---|
| S5/S7 env 槽名冲突 | `lumen/src/codegen.rs` | `gen_closure` 的 env 字段、helper 局部、env 填值三处统一 `cap_<原名>` 前缀，与 helper 固定形参 `ep/argc/a` 和闭包形参局部 `a0/a1/…` 隔离；槽间去重后唯一 | S5 `42` / S7 `6`，四档 stdout+stderr+rc 逐字节一致 |
| S3/S9 返回结构体局部类型 | `lumen/src/codegen.rs` | 新增 `fn_ret` 表（Func / Extern 声明的返回类型）；`Local` 初值为 `Call(Name n)` 时把返回类型登记进 `vtypes`（`Void` 不登记）。未改检查器，认不出的成员调用仍运行期 `lm_fatal` 明确报错 | S3 `42` / S9 `42`，四档一致 |
| S11 spawn 拒绝口径 | `lumen/src/checker.rs`、`lumen/src/main.rs` | 从检查器抽出窄检查 `check_spawn_targets`，`run` 兜底分支在执行前只调它；`check` / `build` 路径一字未动，其余类型错误仍按 G2 口径留给运行时 | 四档 `5:3: error[E3013]: 函数 main: spawn 只能作用于顶层函数，f 不是` + 汇总行，rc=1 |

**仍然不做（不要重提）**：`spawn` 接受闭包值（fnobj 进 future）属能力缺口，需另立工作包；
`run` 侧 `interp.rs` 的「spawn 目标函数不存在」运行时分支保留为不可达防御路径（测试侧直调
解释器仍会走到）。
