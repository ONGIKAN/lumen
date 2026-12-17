# Wave 1 · v0.4.0（2026-12-18）

5 个程序员并行、1 个刻薄项目经理独立复核、总管合并的全流程首轮。组织规则见 `dev/ORG.md`，审查全文见 `dev/reviews/wave-1-review.md`。

## 交付

| 工作包 | 内容 | 审查评级 | 合并状态 |
|---|---|---|---|
| W1 | `?` 短路错误传播运算符（E2008 / E3020 / E3021 三条边界） | 通过 | 已合并 |
| W2 | `lumen fmt` 行内空格规范化（幂等、保守跳过） | 有条件通过 → 总管修完 `#(` 规则顺序 | 已合并 |
| W3 | `lumen lsp` 补全 + 跳转定义（含跨 import） | 通过 | 已合并 |
| W4 | 标准库 `std/` math / string / list | 有条件通过（双档分叉属编译器侧待修） | 已合并 |
| W5 | CI + 发行打包 + `lumen new` | 通过 → 总管补打包 `std/` | 已合并 |

## 合并时人工处理的地方（如实记录）

1. **补丁顺序叠加的三处文本冲突**：`checker.rs` 顶部（W1 `has_natural_zero` vs W3 `builtin_names`）、`README.md`（W1/W4/W5 三处不同段落）、`docs/Lumen-使用手册.md`（W2 §14.3 vs W3 §14.4）。全部用 `git apply -3` 自动归并，无手工改代码。
2. **`fmt_inline.rs` 断言失效**：W2 的"invalid 文件逐字节原样返回"在 W1 引入 `grammar-tests/invalid/e3020_question_struct_ret.lm`（语法合法、仅检查期报错）后失真。改为按词法/语法阶段区分：解析失败必须原样，解析成功则要求幂等。
3. **`fmt.rs` 规则顺序**：`#(` 被 `LParen` 分支抢占，插成 `# (`。把 `ps == Hash => ""` 提前，补 `hash_prefix_not_separated_from_paren` 回归用例。
4. **`scripts/package.sh` 漏 `std/`**：W5 与 W4 的跨包缺口，已补进暂存目录。
5. **主工作树曾被污染**：三个程序员把改动写进了主仓库而不是自己的 worktree（审查报告 §四 收尾提醒）。合并前已 `git checkout --` 复原 + 删除新增未跟踪文件，回到 `6314f83` 干净基线再叠补丁。下一轮必须在派单里把"只准写自己 worktree"写成硬红线并逐个交代。

## 下一轮（Wave 2）总管决策

按收益排，直接进 `dev/BACKLOG.md` 的排队区顶部：

1. **统一两档调用解析优先级**（W4 撞墙点）：解释档内建优先、C 后端用户函数优先，导致 `substr` 越界错误槽分叉。这是"同一个程序两档行为不同"，优先级最高。
2. **LSP 内建名单单一来源化**：`checker::builtin_names()` 是只读镜像，新增内建漏更就漂移。
3. **闭包进 JIT**：现在含闭包的函数整段退回解释，写回调很吃亏。
4. **`lmtypes.h`**：跨模块共享 `lm_stdesc` 声明。
5. **`lumen lsp` 重命名 + range 格式化**。
