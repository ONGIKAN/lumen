# 2026-12-23（Wave-11）总管复核：P3 报上来的三条"疑似缺陷"逐条裁决

> 证据全部来自本机 `3a6450c` 的 release 产物（`lumen/target/release/lumen`），自己复跑，不采信作者说法。
> 复现源码在本目录：`def1.lm` / `def2.lm` / `d1.lm`（与 P3 报告里的探针等价）。

## D1「fast 后端对未被读取的局部绑定 RHS 不生成下标检查」——**判定：非缺陷，属死代码消除，登记为口径项**

```bash
$ lumen build def1.lm -o def1 --safe && ./def1          # rc=0，静默
$ lumen build def1.lm -o def1l --safe --legacy && ./def1l
lumen runtime error: 数组越界：下标 0，长度 0  [def1.lm:8]   # rc=1
```

根因不是"死代码消除把检查丢了"，而是 fast 的**借用读**快捷路径（`lumen/src/codegen.rs:993-1012`）：
`local p = ps[i]`（`p` 只读、`ps` 是紧凑结构体数组）时只发射

```c
lm_sarr* sa1 = (ps).u.sa;
i64     si1 = i;
```

**不做任何解引用**，越界检查被推到"真正读 `p.x`"的地方。`p` 从头到尾没被读 → 没有任何解引用 →
既没有越界访问，也没有可观察的错误。**内存安全没有被破坏**（没读到 `sa1->data`），
只是"用户写了 `--safe` 却等不到一个死表达式的报错"。

裁决：不算缺陷，不改代码；记进 `dev/BACKLOG.md` 作为口径项（若将来要"`--safe` 对每个下标表达式都检查"，
就得让借用读在绑定点也发一次检查，代价是每次借用读一次分支）。

## D2「越界行号 fast 比 legacy/interp 晚一行」——**判定：成立，但属借用读的既有代价，登记为低优先级缺陷**

```bash
$ lumen build def2.lm -o def2 --safe && ./def2
lumen runtime error: 数组越界：下标 0，长度 0  [def2.lm:9]   # 报在 print 语句
$ lumen build def2.lm -o def2l --safe --legacy && ./def2l
lumen runtime error: 数组越界：下标 0，长度 0  [def2.lm:8]   # 报在 local p = ps[0]
```

同一个程序，同一个错误，fast 报 9（使用点）、legacy/interp 报 8（绑定点）。行号都指向真实语句，
但**三档不一致**——这与 Wave-10「三档统一 `[文件:行]`」的承诺有缝。
修法要把绑定语句的行号记进 `strefs`，在解引用处用它；改动面在 `codegen.rs` 的借用读路径，今天不动。
登记 `S29`。

## D3「字符串越界文案三档不一致」——**判定：成立（既有差异，非本波次引入）**

- native（`rt.rs`）：`字符串越界，下标 5`
- interp（`interp.rs`）：`字符串越界：下标 5，长度 3`

旧网 `lumen/tests/runtime_error_loc.rs` 早已按分档断言（注释里明写"既有差异，本波次不改文案"）。
登记 `S30`，与 D2 一起作为"文案/位置三档一致性"的收尾项。

## 附带发现（总管自查，非 P3 报告）：默认档对空紧凑数组的借用读会段错误

```bash
$ lumen build def2.lm -o def2n && ./def2n
Segmentation fault (core dumped)    # rc=139
```

`docs/Lumen-使用手册.md:385` 说"默认编译档不检查……读出垃圾值"，实测 `sa->data == NULL` 时是**段错误**而不是
"读到垃圾值"。这是文档口径比现实乐观，不是新缺陷（默认不检查是既定设计）。今天顺手把手册那句改准
（`docs/Lumen-使用手册.md`），避免用户拿"最多读到垃圾"去评估风险。
