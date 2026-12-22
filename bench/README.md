# 数值内核基准（用于回答"Lumen 能不能写 llama.cpp"）

`mm.lm`：Lumen 写的朴素方阵乘（n=192，14.16 MFLOP）；`mm.c` 是同算法 C 版本。

```
lumen build bench/mm.lm -o /tmp/mm_lumen
cc -O1 -w bench/mm.c -o /tmp/mm_c
time /tmp/mm_c ; time /tmp/mm_lumen
```

本机（4 vCPU）实测：C 0.011s（1.29 GFLOPS），Lumen 原生 0.469s（30.2 MFLOPS），**差约 43 倍**。
两边 checksum 一致（1765502948224），说明算法等价，差的是表示与访存。

## 护栏留档（`guard.sh --json`）

`./bench/guard.sh --json <path>` 在现有对照判定之外，另写一份机器可读 JSON：
九内核各含 `name / median_ms / baseline_ms / ratio（实测÷基线）/ pct_over / over_threshold / checksum / checksum_drift`；
顶层含 `overall`（pass/fail）、`exit_code` 与 `state` 状态块（探针读数 / CPU / 核数 / loadavg / steal / `state_mismatch` / `state_reasons`），
供当日留档与次日比对。退出码语义、`--tolerance` / `--update` 口径不变。

状态指纹规则与基线重录协议见 `BENCH.md`「机器状态指纹与基线可比性」一节；`--strict-state` 在状态不一致时直接 `exit 2`，不进性能判定。

```
./bench/guard.sh --json guard-report/guard.json
```
