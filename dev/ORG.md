# Lumen 常驻开发组织（总管制）

## 角色

| 角色 | 职责 | 权限边界 |
|---|---|---|
| 总管（Manager） | 定版本目标、拆工作包、发派、合并、定下一步开发内容。**不向用户请示**，自己拍板 | 唯一有权改 `dev/BACKLOG.md`、打 tag、push |
| Rust 程序员 ×5 | 每人一个独立工作包，在自己的 worktree 里实现 + 自测 + 出补丁 | 只能改自己工作包列出的文件；不许 `git commit` / `git push`；不许碰别人的 worktree |
| 刻薄项目经理（Reviewer） | 逐条审补丁，默认不信任何"我已经测过了"，必须自己跑；只认证据 | 只出审查报告，不改代码 |

## 一轮（Wave）的固定流程

1. 总管从 `dev/BACKLOG.md` 取最高优先级的 5 个**文件不重叠**的工作包。
2. 建 5 个 worktree：`git worktree add -f .work/progN HEAD`，并把 `lumen/target/release` 复制进去复用依赖编译（约 14 s 增量构建）。
3. 5 个程序员并行实现，各自产出：
   - `<worktree>/.work-report-progN.md`：改了什么、为什么、实测数据、未完成的坑
   - `.work/patches/progN.patch`：`git diff` 原文
4. 刻薄项目经理串行审查 5 份补丁，出 `dev/reviews/wave-N-review.md`：每条给「通过 / 有条件通过 / 打回」+ 证据 + 要求。
5. 总管合并：打回的直接丢弃（或退回重做），通过的按序 `git apply`，解决冲突，跑全量验收（`cargo test`、`./selfhost/bootstrap.sh`、`FAST=1 ./verify.sh`、对拍），提交并 push。
6. 总管写 `dev/waves/wave-N.md`（本轮交付 + 实测 + 下一轮），更新 BACKLOG 优先级，立刻开下一轮。**不问用户，不停。**

## 硬性验收线（任何工作包都不能破）

```bash
export PATH=$HOME/.cargo/bin:$PATH
cd lumen && cargo build --release --offline && cargo test --offline   # 全绿
cd .. && ./selfhost/bootstrap.sh        # 自举固定点：产出与原编译器逐字节一致
FAST=1 ./verify.sh                      # 21 个示例双档比对
./bench/fastcmp.sh                      # 默认后端 vs --legacy 对拍零问题
```

- 改语言语法 → 必须同步 `docs/Lumen-语法规格.md`、`grammar-tests/valid|invalid`、`examples/expected`
- 改语言语法 → **不许在 `selfhost/*.lm` 里使用新语法**（否则自举固定点当场炸）
- 任何"实测数据"必须来自本轮真跑，禁止编造；跑不出来就写"未测"
- 结构体字段顺序是 ABI：只能在末尾追加字段

## 关于"不停"

本环境**没有**可用的定时任务工具（只有事件触发型的飞书事件任务，不适配代码开发循环），因此"不停"不靠 cron，而靠：

1. `dev/KICKOFF.md` 里那段自包含的总管指令——下一轮开始时整段交给执行方就能原地接管；
2. `dev/BACKLOG.md` 的排队区（唯一优先级来源）；
3. 每一轮的 `dev/waves/wave-N.md` + `dev/reviews/wave-N-review.md` 留档，避免重复踩坑。

## 版本纪律

- 打得动的新增 → `0.4.0`；修 bug → `0.3.2`；不许出现 `V1.0` 这种超前命名
- 每轮合并后更新 `docs/CHANGELOG.md` 与 `docs/ROADMAP.md` 的实施记录
