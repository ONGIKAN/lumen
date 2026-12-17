# Wave 2 · v0.5.0（2026-12-18）

五个工作包并行，刻薄项目经理逐份独立复核后**全部通过**（P5 合并前回改了三处文档表述，已由总管改完）。审查全文见 `dev/reviews/wave-2-review.md`。

## 交付与评级

| 工作包 | 内容 | 评级 | 备注 |
|---|---|---|---|
| P1 | 内建遮蔽统一（用户定义优先，两档口径一致） | 通过 | 修掉 Wave-1 定级最高的双档分叉 |
| P2 | `std/` 第二批：map / set / json | 通过 | 三档逐字节一致；`bool[]` 缺口用 `int[]` 顶替并披露 |
| P3 | LSP rename + rangeFormatting | 通过 | 真实 JSON-RPC 会话，跨文件双 uri，范围外零改动 |
| P4 | `[deps]` + 增量 manifest 落盘 | 通过 | 多工程五分支实测，老工程逐字节不变 |
| P5 | 性能护栏 + 官网/文档同步 | 通过（回改 3 处） | 护栏能人为失败；文档过期表述已改 |

## 合并时人工处理的地方

1. **`docs/ROADMAP.md` 同锚点冲突**（P4 与 P5 都往「实施记录」末尾追加）：合并成 `## v0.4.0 · Wave-1` 与 `## v0.5.0 · Wave-2` 两节，把 P5 的"性能护栏"条目归到 Wave-2。
2. **`lumen/src/lib.rs` / `main.rs` 补丁打不上**：我先改了 `VERSION` 常量（0.4.0），补丁上下文对不上，`git apply` 整体回滚。改用 `patch --fuzz=3` 单独应用这两个文件的 hunk。
3. **文档过期表述**（审查第 1 条）：README 与 index.html 仍写"lsp 没有重命名、range 格式化"，与 P3 矛盾，已按现状改写（保留"还没有增量文档同步"这句真话）。
4. **`VERSION` 常量**：`lumen/src/lib.rs` 与 `main.rs` 里的常量长期停在 0.3.1，与 Cargo.toml 不一致，本轮统一到 0.5.0。

## 撞墙点（下一轮必须修）

1. **C 后端 `bool[]` 元素赋值缺口**：`lm_idx_set` 缺 `T_BARR` 分支，P2 只能用 `int[]` 0/1 顶替 `used` 槽。这是运行时正确性问题，优先级高于新功能。
2. **LSP 内建名单双写**：`checker::builtin_names()` 与 `check_builtin` 各一份，改内建要两处同步，Wave-3 收敛为单一来源。
3. **传递性依赖**：`[deps]` 不递归读取依赖自身的 `lumen.toml`。
4. **单 TU 路径未接 manifest**：`--legacy` / `--emit-c` 仍走时间戳缓存。

## 验收（本轮合并后实跑）

- `cargo test` 83 项全绿（Wave-1 的 52 项一条未删改）
- `./selfhost/bootstrap.sh` 固定点成立（C1 == C2）
- `FAST=1 ./verify.sh` 解释档 / 编译档各 21/21
- `./bench/fastcmp.sh` 零问题
- `./bench/guard.sh` 九内核全部在 25% 容差内
