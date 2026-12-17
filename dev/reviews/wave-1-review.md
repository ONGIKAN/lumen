# Wave-1 审查报告：W1–W5 补丁独立复核

> 审查人：刻薄项目经理。方法：每个补丁在 `HEAD` 干净 worktree 上单独 `git apply`，自行复跑 `cargo build --release --offline`、`cargo test --offline`，再做点穴式复核；不接受报告里的"已验证"自述。
> 环境：云主机 4C7G，Rust 1.100.1，cargo 全程 `--offline`。基线 HEAD `6314f83`：release 构建 8 warnings，`cargo test` 基线 25 个全绿（18+2+1+1+1+2）。
> 复核 worktree：`.work/rev/p1..p5`；共享缓存 `.work/rev/shared-target`。

## 一、总体结论表

| 编号 | 工作包 | 评级 | 一句话理由 |
|---|---|---|---|
| W1 | `?` 短路错误传播运算符 | **通过** | 双档对拍、E2008/E3020/E3021 边界、JIT 回退、自举固定点全部独立复现；代码范围与报告一致，无输入路径 panic。 |
| W2 | `lumen fmt` 行内空格规范化 | **有条件通过** | 幂等/`--check`/两档 golden/invalid 零改写均复核通过；但 `#(` 间距被规则顺序错误地插入空格，需先修这一处。 |
| W3 | `lumen lsp` 补全 + 跳转定义 | **通过** | 真实 stdio JSON-RPC 会话跑通：补全三类候选、函数/局部/形参/跨文件跳转、未知名 null、未打开文档 `[]`；UTF-16 往返有单测。 |
| W4 | 标准库 std/（math/string/list） | **有条件通过** | 四个示例双档 golden、边界行为复核通过；但 `substr` 越界错误槽只在 C 后端生效，解释档静默裁剪——这是已披露但尚未修的双档语义差。 |
| W5 | CI + 发行打包 + `lumen new` | **通过** | 出包后解包跑通包内二进制；`new` 成功/已存在/非法名三分支退出码 0/1/2 实测；CHANGELOG 条目均可回溯到 README/ROADMAP/git log。 |

---

## 二、逐份详审

### W1 — `?` 短路错误传播运算符

#### 待核清单（报告自述 → 复核结果）

| # | 报告说法 | 结果 | 证据 |
|---|---|---|---|
| 1 | `cargo build --release --offline` 通过，原有 8 条 warning 保留 | ✅ | `Finished release profile [optimized] target(s) in 13.48s`；`warning: 'lumen' (lib) generated 8 warnings`。 |
| 2 | `cargo test --offline` 30 个全绿，原有测试一条未删改 | ✅ | 实跑：18+2+1+1+**5**+1+2 = 30，无 FAILED。`git diff HEAD -- lumen/tests/grammar.rs` 显示旧 E1/E2 解析断言原样保留，仅新增 E3 分支；`lumen/tests/question.rs` 为新增文件。 |
| 3 | 解释档与 C 编译档逐字节一致（无错/有错短路/两层嵌套/闭包/跨模块） | ✅ | 自建探针 `short/nested/closure/zero.lm`：`lumen run` 与 `lumen build` 产物输出均为 `0\nboom\n`；`zero.lm` 四类型零值（string→`""`、array→`#[]`、bool→`false`、float→`0`）两档一致。 |
| 4 | 函数体外 `?` 真报错 E2008 | ✅ | `lumen check grammar-tests/invalid/e2008_question_outside_fn.lm` → `error[E2008]: ? 只能出现在函数体内…`，exit=1。 |
| 5 | 结构体返回类型 `?` 拒绝 E3020 | ✅ | `e3020_question_struct_ret.lm` → `error[E3020]: 返回类型 T 没有自然零值…`，exit=1。 |
| 6 | 过程函数里 `?` 作用非 void 拒绝 E3021 | ✅ | `e3021_question_in_void_fn.lm` → `error[E3021]: void 函数里的 ? 只能作用于无返回值的调用…`，exit=1。合法用例 `v32_question.lm`（含语句形态 `log()?;`）`check` 通过。 |
| 7 | JIT：含 `?` 的函数整只不进机器码，回退解释（不是嘴上说） | ✅ | 代码：`jit.rs:357` `Exp::Question(..) => false`（Scan 判否）；`interp.rs:214-251` 调度时 JIT 无入口即落到解释执行。运行证据：`LUMEN_JIT_DEBUG=1 lumen run plain.lm`（plain 普通函数 + risky 含 `?`）→  stderr `[jit] ok = ["plain"]`，`risky`/`main` 均被排除，输出 `42` 正确。 |
| 8 | 自举固定点 `./selfhost/bootstrap.sh` 仍成立 | ✅ | `== 4 固定点检查 / C1 == C2，固定点成立（193025 字节的 C）`；`check.sh` 结尾 `全部一致：自举前端与 Rust 前端…`。 |
| 9 | `FAST=1 ./verify.sh` 两档 21/21 | ✅ | 解释档 21/21、编译档 21/21，全部通过。 |
| 10 | 范围外改动仅 `lexer.rs`/`names.rs`/`tests/grammar.rs` 三处连带 | ✅ | `git diff HEAD --name-only`：src 改动即 `ast/checker/codegen/interp/jit/lexer/names/parser/token`，与申报一致；`Cargo.toml` 未动。 |

#### 代码挑刺

- **输入路径无 panic**：`git diff HEAD -- lumen/src/` 中新增代码无 `unwrap()`/`panic!`/`expect(`。
- **级联噪声（非致命）**：`e3020` 用例在 E3020 之外还带一条 `E3002: 未定义的名字 x`，是被拒声明的级联报错，不影响判定，但报告未提及。
- **零值类型串测措辞与实测对不上**：报告 §3 称零值串测输出 `[]、0、false、0、e`；实测四类型零值为 `""`、`#[]`、`false`、`0`，无 `e` 字样。行为正确，描述措辞需修正。
- `has_natural_zero` 支持集（checker.rs:35-40）与规格 §3.4.1 表格一致：int/int32/int64/float/bool/string/array。

#### 必须修的点

无阻断项。建议下一轮：把 `e3020` 级联的 E3002 抑制或在报告中说明；修正零值串测的输出措辞。

---

### W2 — `lumen fmt` 行内空格规范化

#### 待核清单

| # | 报告说法 | 结果 | 证据 |
|---|---|---|---|
| 1 | release 构建通过 | ✅ | `Finished release … in 15.69s`，8 warnings。 |
| 2 | 全量测试 34 个全绿，新增 `fmt_inline.rs` | ✅ | 18+**9**+2+1+1+1+2 = 34，无 FAILED；旧测试文件零改动。 |
| 3 | 幂等：连跑两遍 byte-identical，二遍 `--check` 全 0 | ✅ | 自建 `dirty.lm`（`a: int , b: int` / `a+b` / `x=42` / `add(x,1)`）：首遍 `fmt` 改写为 `add(a: int, b: int): int`、`return a + b;`、`local x = 42;`、`print(add(x, 1));`；快照与第二遍产物 `diff -q` 无差异；`--check` 二遍 exit=0。 |
| 4 | `--check` 返回码：脏=1，净=0 | ✅ | 脏文件 `--check` → `需要格式化`，exit=1；净文件 → `已是规范格式`，exit=0。 |
| 5 | 格式化 examples/ 后两档输出与 expected 逐字节一致 | ✅ | 21 个示例复制到临时目录先 `fmt`，再逐个 `run`/`build` 跑原生：`RUN_FAIL=0 CC_FAIL=0`，两档全部对 golden 逐字节一致。 |
| 6 | invalid 目录 27 个文件 0 改写、不 panic | ✅ | 遍历 `grammar-tests/invalid/`：`files=27 rewrites=0`，无 panic、无 stderr 报错。 |
| 7 | 范围仅 `fmt.rs` + 新测试 + 使用手册 | ✅ | `git diff HEAD --name-only`：src 仅 `lumen/src/fmt.rs`；`Cargo.toml` 未动；未引入依赖。 |

#### 代码挑刺（发现一处规则顺序缺陷）

- **`#(` 间距被错误插入空格**：`fmt.rs` `gap_between` 中，`Sym::LParen` 臂（`fmt.rs:302-308`）先于 `Hash` 前缀判定（`fmt.rs:352-354`）执行，导致 `#([1,2])` 被改成 `# ([1, 2])`，与表头注释"前缀一元 `-`、`#` 后不留空格"及手册规则"前缀一元 `#` 后不留空格"矛盾。
  - 复现：`grammar-tests/valid/v13_operators.lm` 第 14 行 `local i = #([1, 2]);` → 格式化后 `local i = # ([1, 2]);`。
  - 建议：把 `ps == Some(Sym::Hash)` 的不留空格判定提到 LParen 臂之前。
- **统计口径对不上（非致命）**：报告 §3.7 称 examples 667 行、首遍差异 37 行。实测 `examples/*.lm` 合计 667 行（已核）；但变更仅 5 个文件、16 行被改（`diff -r` 计数），"37 行"未能复现，需核对统计口径。
- **跳过策略属实**：`v13_operators.lm` 的 `~=` 行因 token 文本对不上被整行保留；`v22_comments.lm` 夹块注释的行跳过；无 token 覆盖不到的硬改。
- 新增代码无输入路径 `unwrap()`/`panic!`。

#### 必须修的点（先修这条再合入）

1. 修 `gap_between` 的规则顺序：`#` 后（以及一元 `-` 前缀）不留空格的判定不得被 `LParen` 臂 preempt；补一条 `#([1,2])` 回归用例。
2. 核对并修正报告 §3.7 的差异行数口径。

---

### W3 — `lumen lsp` 补全 + 跳转定义

#### 待核清单（真实 stdio JSON-RPC 会话，非单测自述）

| # | 报告说法 | 结果 | 证据（驱动 `lsp_driver.py` / `lsp_driver2.py`，Content-Length 帧喂入） |
|---|---|---|---|
| 1 | release 构建通过 | ✅ | `Finished release … in 15.93s`，8 warnings。 |
| 2 | 全量测试 32 个全绿 | ✅ | 18+2+1+**3**+**4**+1+1+2 = 32，无 FAILED。 |
| 3 | initialize 回报 completionProvider / definitionProvider + serverInfo 0.3.1 | ✅ | `result.capabilities = {textDocumentSync:1, completionProvider:{}, definitionProvider:true, serverInfo:{name:"lumen-lsp", version:"0.3.1"}}`。 |
| 4 | 补全候选：关键字 kind14、内建 kind3、函数/类型 kind3/5、形参/局部 kind6 | ✅ | 会话 `a.lm`(import `b.lm`)：completion 共 64 项；`function` 等 kind=14，`print/len/…` kind=3；`d.lm` 中形参 `a`、局部 `sum` kind=6，`add/main` kind=3。`greet/main/helper` 均在候选。 |
| 5 | 跳同文件函数 | ✅ | 光标 `greet` 调用 → `DEF greet: {uri: a.lm, range:{line:2, char:9-14}}`，落到定义行。 |
| 6 | 跳跨文件 import 函数 | ✅ | 光标 `helper` → `DEF helper: {uri: b.lm, range:{line:0, char:9-15}}`。 |
| 7 | 不存在名字返回 null，不瞎指位置 | ✅ | `nosuchfn` → `DEF nosuchfn: null`。 |
| 8 | 文档未打开 → 返回 `[]`，不报错 | ✅ | 从未 didOpen 的 uri 请求 completion → `[]`（代码 `lsp.rs:691-693` 同证）。 |
| 9 | 中文/emoji 多字节位置换算 | ✅ | 单测 `utf16_position_roundtrip_with_chinese_and_emoji`：`你好😀abc` 列 2↔字节 6、列 4↔10、列 7↔13 往返一致；含中文注释行的 ASCII 标识符列换算不被带偏。另起 live 会话在中文注释行上 definition，进程退出 0、无 panic。 |
| 10 | 范围：仅 lsp.rs/lsp_index.rs/token.rs/checker.rs 只读名单/lib.rs + 新测试 | ✅ | `git diff HEAD --name-only` 与申报一致；parser/checker/codegen 语义未改；`Cargo.toml` 未动。 |

#### 代码挑刺

- **关键字计数差 1（文档小误）**：报告 §3 称"36 关键字"，`token.rs` `Kw::all()` 实测 **37** 个。内建名单 `checker::builtin_names()` 实测 24 个，与报告一致。
- **内建镜像漂移风险（已披露）**：`builtin_names()` 是 `check_builtin` 判定表的只读镜像；日后新增内建若漏更镜像，LSP 补全会缺候选。判定逻辑仍只在 `check_builtin`，未参与类型检查——符合报告 §2.5 声明。
- **单文件诊断视角（既有行为，披露属实）**：didOpen `a.lm` 后，import 来的 `helper` 仍被报 `E3002 未定义的函数 helper`，`nosuchfn` 同报。这是基线既有行为，W3 未回退；报告 §4.3 已如实写明。
- 新增代码无输入路径 `unwrap()`/`panic!`/`expect(`；既有测试零删改。

#### 必须修的点

无阻断项。建议：把报告/手册里的关键字数 36 改成 37；后续给 `builtin_names` 与 `check_builtin` 加一致性自检（或由单一表派生）。

---

### W4 — 标准库 std/（math/string/list）

#### 待核清单

| # | 报告说法 | 结果 | 证据 |
|---|---|---|---|
| 1 | release 构建通过，未改 `lumen/src/` | ✅ | `Finished release … in 15.70s`；`git diff HEAD -- lumen/src/` 为空；`Cargo.toml` 未动。 |
| 2 | 全量测试：新增 `stdlib.rs` 2 个，其余全绿 | ✅ | 18+2+1+1+1+2+**2** = 27，无 FAILED。`stdlib_examples_two_modes_match_golden`（示例三向对拍）+ `stdlib_boundary_cases`（11 条边界行两档断言）。 |
| 3 | 四个示例两档输出与 golden 逐字节一致 | ✅ | `math_demo/string_demo/list_demo/boundary` 逐个 `run`/`build` 原生：`FAIL=0`，两档全部对 `std/examples/expected/*.out` 逐字节一致。 |
| 4 | 边界：空串、负数、越界、中文 9 字节按声称行为 | ✅ | 探针 `bound2.lm` 两档一致：`split("",",")` → 1 个空字段；`join([])` → `""`；`repeat("x",2000000)` / `repeat("x",-3)` → 0 长度且错误槽=1；`to_int("-42")` = -42；`len("中文abc")` = 9；`substr` 越界返回空串。 |
| 5 | 示例未进 `examples/` 根目录，根目录仍 21 个 | ✅ | `ls examples/*.lm | wc -l` = 21；`std/examples/` = 4。 |
| 6 | 范围仅 std/ + docs/std.md + README 一行 + 新测试 | ✅ | `git diff HEAD --name-only`：tracked 仅 `README.md`；新文件 `std/`、`docs/std.md`、`lumen/tests/stdlib.rs`。 |

#### 代码挑刺（一处已披露的双档语义差）

- **`substr` 越界错误槽：只在 C 后端生效，解释档静默裁剪**（报告 §4 自述撞墙点，复核属实）：
  - 探针 `substr("abc", 5, 9)`：解释档 `has_error()=0`（静默裁剪成空串），编译档 `has_error()=1`（写错误槽返回空串）。两档 stdout 同为空串，但错误槽状态不一致。
  - 成因：内建同名遮蔽，解释档调用解析内建优先，C 后端优先用户函数；两档合法路径输出一致，越界分支分叉。
  - 披露位置：报告 §4 + `docs/std.md` §4"同名内建遮蔽（撞墙点）"，写明归属编译器侧待办、本批未改编译器。**不是隐瞒，但属于带缺陷交付。**
- **手册表格对解释档越界分支略有过claim**：`docs/std.md` §2.2 表称 `substr` 越界"写错误槽，返回空串"，未区分两档；按实测解释档该分支不触发。建议表格补注两档差异。
- 逐文件复核：`math.lm` gcd(0,0)=0 不除零、lcm 含 0 返回 0、负指数/负平方根写错误槽返回 0；`string.lm` 按字节、`repeat` 上限 1048576；`list.lm` 空数组 sum=0、max/min 空数组写错误槽返回 0。与文档一致。
- 未改既有测试；新测试内无输入路径 `unwrap()` 炸盘隐患（`unwrap` 仅出现在测试 harness 的临时目录/文件读取上）。

#### 必须修的点（先修这条再宣布 std 可用）

1. **编译器侧统一两档调用解析优先级**：用户定义应优先于内建（或内建表显式标注可被遮蔽），消除 `substr` 越界在解释档/编译档的错误槽分叉。归属 `interp.rs` 调用解析顺序，W4 按规则未动编译器。
2. 同步修正 `docs/std.md` §2.2 表格：明确 `substr` 越界错误槽行为的两档差异，不要写成两档一致。

---

### W5 — CI + 发行打包 + `lumen new`

#### 待核清单

| # | 报告说法 | 结果 | 证据 |
|---|---|---|---|
| 1 | release 构建通过 | ✅ | `Finished release … in 15.72s`，8 warnings。 |
| 2 | 全量测试 28 个全绿（原有 25 + 新增 3） | ✅ | 18+2+1+1+**3**+1+2 = 28，无 FAILED。`new_project.rs` 三例：创建布局 / 已存在非零 / 非法名非零且不留目录。 |
| 3 | `scripts/package.sh` 真能出包，包里二进制能跑 | ✅ | `bash scripts/package.sh` → `dist/lumen-0.3.1-x86_64-unknown-linux-gnu.tar.gz` + `SHA256SUMS`；解包后包内 `./lumen version` → `lumen 0.3.1`；`run examples/hello.lm` 输出 `hello, lumen / 43 / 3 / 1 / hi! / 1 / 2 / 3`；`build examples/fib.lm` 产物 `0 1 1`。`sha256sum -c SHA256SUMS` → OK。 |
| 4 | `lumen new` 成功分支：三件套落盘、可 build 可跑 | ✅ | `new foo` exit=0；`foo/lumen.toml`（name=foo/version=0.1.0/entry=src/main.lm/out=foo）、`foo/src/main.lm`（`print("hello from foo")`）、`foo/.gitignore`（忽略 `foo` + `.lumen-build/`）；`cd foo && lumen build && ./foo` → `hello from foo`。 |
| 5 | 已存在目录：报错退出 1，拒绝覆盖 | ✅ | 预置 `bar/` 后 `new bar` → `目录 bar 已存在，拒绝覆盖`，exit=1。 |
| 6 | 非法名：报错退出 2，磁盘不留目录 | ✅ | `a/b`、`foo bar`、`foo\tbar` 均 exit=2，`非法工程名 …`；`new` 无参数 exit=2；复核 `/tmp/w5probe` 无残留非法目录。 |
| 7 | CHANGELOG 条目可回溯 README/ROADMAP/git log，无编造 | ✅ | 见下"CHANGELOG 出处核查"。 |
| 8 | CI YAML 结构：linux 8 step / windows 4 step | ✅ | `python3 yaml.safe_load` 解析：`linux ubuntu-latest steps=8`、`windows windows-latest steps=4`。 |
| 9 | 自举固定点 + verify.sh 两档 | ✅ | `bootstrap.sh`：`C1 == C2，固定点成立（193025 字节）`；`check.sh` 全部一致；`verify.sh` 21/21 两档。 |
| 10 | 范围：main.rs 仅加 `new` 分发；Cargo.toml 未动 | ✅ | `git diff HEAD -- lumen/src/` 仅 `main.rs`；`Cargo.toml` 无 diff；`.gitignore` 增 `dist/`；README 增 CI 徽章 + `new` 用法。 |

#### CHANGELOG 出处核查（逐条对仓库材料）

| 版本 | 条目 | 仓库内出处 | 判定 |
|---|---|---|---|
| 0.3.1 | 数组字面量读错 / 字符串拼接丢字节 / 公共类型全量重编 | `README.md:51-53`「v0.3.1 修了什么」；`docs/ROADMAP.md:333-341`「v0.3.1 · 压测后的三项修复」 | ✅ 可回溯 |
| 0.3.0 | typed slots 默认后端 / 并发原语 / JIT(Cranelift 0.115) / P0–P6 / 验收基线 54 对拍 · 21-21 | `lumen/README.md:71,107,145`；`docs/ROADMAP.md:7,13,236`；`stress/REPORT.md:301`（一致 54 个） | ✅ 可回溯 |
| 0.2.0 | ~4 千行基线 / 自举编译器 4317 行 / 代码库 11345 行（分项 codegen 3092…parser 884） | `docs/ROADMAP.md:16,204`；`docs/Lumen-使用手册.md:5` 抬头 0.2.0 | ✅ 可回溯 |
| 0.1.0 | 早期词法/语法/检查/解释/C 生成/运行时 | `lumen/README.md`「目录」表；`git log` 仅 3 条提交、无 0.1 tag | ✅ 且措辞克制：明确"不补写未记录的功能明细" |

- **未发现编造条目**。0.1.0 段落主动声明仓库未保留更早提交明细，属诚实标注。

#### 代码挑刺

- **打包清单漏 `std/`（跨补丁缺口）**：`package.sh` 暂存目录汇总了 binary/README/LICENSE/NOTICE/docs/examples/demo，未含 W4 的 `std/`。W4 合入后发行包会缺标准库，需在打包脚本里补 `std/`。
- **CI 未加 `--offline`（披露属实）**：linux job step 5/6 `cargo build --release` / `cargo test` 联网拉 Cranelift；报告 §2.1 已写明"未加 `--offline`"。Windows job 仅编译冒烟、不跑测试/自举，标注如实。
- `SHA256SUMS` 仅对 tar.gz 求和、未逐文件列校验和（报告 §3.4 已披露）。
- 新增 `cmd_new` 无输入路径 `unwrap()`/`panic!`；既有子命令行为未改；旧测试零删改。

#### 必须修的点

1. `package.sh` 补打包 `std/` 目录（与 W4 联动），并在解包复验清单里加 `std/`。
2. 评估 CI 是否需要 `--offline` 固化构建复现性；当前联网行为已披露，不阻断。

---

## 三、跨补丁风险

### 1. 同文件改动交叠情况

| 文件 | 涉及补丁 | 交叠判定 |
|---|---|---|
| `lumen/src/checker.rs` | W1（`has_natural_zero`）、W3（`builtin_names` 只读镜像） | **真冲突点**：两个补丁都在 `type R<T> = …`（checker.rs:31）同一锚点后插入函数。顺序叠加时 `git apply` 报 `checker.rs:27 patch does not apply`，需 3-way 或手工归并。 |
| `README.md` | W1（边界行 103）、W4（目录树行 73）、W5（徽章行 2、用法行 19） | 区域互不重叠，可顺序叠加；无 hunk 级冲突。 |
| `docs/Lumen-使用手册.md` | W2（§14.3 fmt，行 815）、W3（§14.4 lsp，行 825） | 相邻小节、不重叠；叠加时注意行号上下文漂移。 |
| `lumen/src/token.rs` | W1（`Sym::Question` 枚举+impl，行 169/200）、W3（`Kw::all()`，行 54） | 区域不相交，无冲突。 |

### 2. 合并顺序建议

- 推荐顺序：**W1 → W2 → W4 → W5 → W3**。
  - W1 先落地 `?` 基础；W3 的 LSP 索引/补全后叠在 checker.rs 上，归并 `has_natural_zero` 与 `builtin_names` 两个插入块。
  - W4（纯 std/ + 测试）与 W5（main.rs/CI/打包）互不触碰 src，可并行。
- 唯一必须人工处理的文本冲突：**checker.rs 顶部锚点**（W1 vs W3）。`git apply --3way` 通常可自动归并两个相邻插入块；若失败，手工把 `builtin_names` 放在 `has_natural_zero` 之前/之后均可，无语义依赖。
- 合并后务必整体复跑一次 `cargo test --offline` + `verify.sh` + `bootstrap.sh`（本审查只做了单补丁独立构建，五补丁合体未整体构建）。

### 3. 接口/集成隐患

- **打包脚本与 std 脱节**：W5 打包清单不含 `std/`，W4 合入后发行包缺标准库（见 W5 必须修点 1）。
- **LSP 内建名单双写**：W3 `builtin_names` 与 checker `check_builtin` 各一份，后续改内建要两处同步，建议下一轮收敛为单一来源。
- **W4 双档分叉依赖编译器侧修复**：`substr` 越界错误槽差异不是 std 自身能闭环的，需 interp/codegen 调用解析优先级统一后才能在两档间对齐。

## 四、给总管的下一轮建议（按优先级）

1. **先修编译器侧调用解析优先级（W4 撞墙点）**：统一解释档与 C 后端对内建/用户同名函数的解析顺序，消除 `substr` 越界错误槽的双档分叉；修完回头补 `docs/std.md` §2.2 表格的两档注记。
2. **归并 checker.rs 的 W1/W3 冲突**：合 W3 到 W1 之上时，手工/3-way 处理顶部插入锚点；合体后全量回归。
3. **W2 补 `#(` 间距规则顺序回归**：`gap_between` 把 `#`/一元 `-` 前缀判定提到 LParen 臂之前；补 `#([1,2])` 用例；核对报告差异行数口径。
4. **W5 打包脚本纳入 `std/`**；并确认 CI 构建复现性（是否离线）。
5. **W3 文档数字勘误**：关键字 36 → 37；评估内建名单单一来源化。
6. 合体回归基线：`cargo build --release --offline`、`cargo test --offline`、`FAST=1 ./verify.sh`（21/21 两档）、`selfhost/bootstrap.sh` 固定点、`selfhost/check.sh`。

### 审查口径备注

- 本审查未改任何业务代码、未 commit/push；仅产出本报告。我的 `git apply` 记录（见 trajectory）全部指向隔离 worktree `.work/rev/p1..p5`，未对主仓库工作树执行 apply。
- **工作树状态提醒（给总管）**：收尾复核时发现主仓库工作树已混入 W1/W4/W5 的补丁内容（`ast.rs/checker.rs/interp.rs/jit.rs/lexer.rs/names.rs/parser.rs/token.rs/main.rs` 等 06:25 mtime，含 `Question`/`has_natural_zero`/`cmd_new`/`stdlib.rs`/`std/`/`docs/std.md`/`.github/`/`scripts/`），而 W2（fmt）、W3（lsp completionProvider）内容缺席；该混合状态非本审查 apply 造成。**合并前不要把主工作树当作干净基线**，应在 `6314f83` 之上按本报告第三节顺序重新叠补丁并全量回归。
- 各补丁报告自述的测试计数均已独立复跑核对：W1=30、W2=34、W3=32、W4=27、W5=28。
- 未发现伪造测试通过；W4 的双档分叉在报告 §4 与 `docs/std.md` §4 均有主动披露，定性为"已知限制 + 待办"，非隐瞒缺陷。
