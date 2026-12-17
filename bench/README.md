# 数值内核基准（用于回答"Lumen 能不能写 llama.cpp"）

`mm.lm`：Lumen 写的朴素方阵乘（n=192，14.16 MFLOP）；`mm.c` 是同算法 C 版本。

```
lumen build bench/mm.lm -o /tmp/mm_lumen
cc -O1 -w bench/mm.c -o /tmp/mm_c
time /tmp/mm_c ; time /tmp/mm_lumen
```

本机（4 vCPU）实测：C 0.011s（1.29 GFLOPS），Lumen 原生 0.469s（30.2 MFLOPS），**差约 43 倍**。
两边 checksum 一致（1765502948224），说明算法等价，差的是表示与访存。
