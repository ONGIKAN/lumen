/*
 * 固定内存带宽探针（bench/guard.sh 每次 cc -O2 现编现跑）。
 *
 * 目的：给护栏提供一个与内核无关的机器状态读数。基线若是在编译负载档记的，
 * 访存敏感内核（arr / struct）会被拖慢数倍；探针在同样的争用下读数会明显偏移，
 * 护栏据此判定「本次读数与基线不可比」，而不是把脏基线当成守住的线。
 *
 * 口径：固定 1,000,000 个 double（8 MiB），先写满再读回求和；**先跑一次不计时的热身**
 * （把刚 malloc 的页写脏、把 TLB 与缓存状态做出来），再重复 5 次取墙钟最小值
 * （与护栏「子轮取最小」同口径，剔除孤立上行尖刺）。stdout 末列是毫秒。
 *
 * 为什么要热身（2026-12-22 实测）：不热身时，紧接着别的负载跑，同一个探针读数会从
 * 1.04 ms 漂到 1.99 ms（+82%），把「空载但页是冷的」误判成「机器状态不可比」；
 * 加一次热身之后同一场景下的漂移落到测量噪声量级。
 */
#include <stdio.h>
#include <stdlib.h>
#include <time.h>

#define PROBE_N 1000000

static double now_ms(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (double)ts.tv_sec * 1000.0 + (double)ts.tv_nsec / 1e6;
}

int main(void) {
    double *a = (double *)malloc(sizeof(double) * PROBE_N);
    if (!a) {
        fprintf(stderr, "probe_bw: malloc %zu bytes failed\n", sizeof(double) * PROBE_N);
        return 2;
    }

    double best = 1e30;
    volatile double sink = 0.0;
    /* 热身（不计时）：把 8 MiB 页写脏，付掉首次缺页与冷缓存的钱。 */
    for (size_t i = 0; i < PROBE_N; i++) {
        a[i] = (double)i * 0.25;
    }
    {
        double acc = 0.0;
        for (size_t i = 0; i < PROBE_N; i++) {
            acc += a[i];
        }
        sink += acc;
    }
    for (int rep = 0; rep < 5; rep++) {
        double t0 = now_ms();
        for (size_t i = 0; i < PROBE_N; i++) {
            a[i] = (double)i * 0.25;
        }
        double acc = 0.0;
        for (size_t i = 0; i < PROBE_N; i++) {
            acc += a[i];
        }
        double t1 = now_ms();
        sink += acc;
        double ms = t1 - t0;
        if (ms < best) best = ms;
    }

    free(a);
    if (sink < 0.0) printf("%f", sink); /* 防死码消除，正常分支不会触发 */
    printf("%.3f\n", best);
    return 0;
}
