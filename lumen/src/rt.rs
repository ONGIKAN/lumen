//! C 运行时（带标签值的动态表示），作为字符串内联进生成的 main.c。
//!
//! 设计取舍：v1 用 {tag, union} 的 boxed 表示，而不是静态类型到 C 原生类型。
//! 好处是代码生成不需要类型信息（字段按名字查表），语义与解释器的 Value 一一对应，
//! 双模式一致性容易保证。代价是常数因子慢，后续可用 typed 后端替换。

pub const RT: &str = r##"/* ---------- lumen runtime (generated, do not edit) ---------- */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE
#endif
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <math.h>
#include <pthread.h>
#include <errno.h>
#include <sys/stat.h>

#ifdef _WIN32
#include <windows.h>
#else
#include <unistd.h>
#include <dlfcn.h>
#include <time.h>
#endif
#if defined(__linux__)
#include <sys/mman.h>
#define LM_HAVE_MREMAP 1
#endif

typedef long long i64;
#if defined(__GNUC__)
#define LM_UNLIKELY(x) __builtin_expect(!!(x), 0)
#else
#define LM_UNLIKELY(x) (x)
#endif

/* 大块缓冲分配：256 KB 以上走 mmap，增长时用 mremap 原地扩（或整体搬移）。
   原因：realloc 在倍增时每次都要在一块全新的大内存上重新缺页，2e6 个 i64 的增长
   过程累计触碰约 32 MB 的页；mremap 只让「新增的那部分」缺页，页表项直接搬过来。 */
#define LM_BIG (1u << 18)
static inline void lm_buf_oom(void) { fprintf(stderr, "lumen: 内存不足\n"); exit(1); }
static inline size_t lm_page_up(size_t n) { return (n + 4095u) & ~(size_t)4095u; }
/* 批量建页表：让内核在一个系统调用里把页准备好，而不是每写一页触发一次缺页。
   只用在 mremap 扩容的新增区间上——那里页表已经被搬家，补页比重新缺页便宜。
   一次性大块新映射（reserve / 首次分配）**不要**预取：实测 arr 内核
   （2M 个 int，一次 reserve 16 MB）全量 populate 反而慢 2~4 ms，
   内核的顺序缺页本来就能批处理，madvise 的成本抵不过收益。 */
#ifndef MADV_POPULATE_WRITE
#define MADV_POPULATE_WRITE 23
#endif
static inline void lm_populate(void* p, size_t bytes) {
#ifdef __linux__
  /* 阈值 4 MB：更小的块预取收益抵不过清零成本（2 MB 的 bool[] 实测反而慢 1.2 ms） */
  if (bytes >= (LM_BIG * 16u)) (void)madvise(p, lm_page_up(bytes), MADV_POPULATE_WRITE);
#else
  (void)p; (void)bytes;
#endif
}
static inline void* lm_buf_new(size_t bytes) {
  if (bytes == 0) bytes = 1;
#ifdef LM_HAVE_MREMAP
  if (bytes >= LM_BIG) {
    void* p = mmap(NULL, lm_page_up(bytes), PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (p != MAP_FAILED) return p;
  }
#endif
  void* p = malloc(bytes);
  if (!p) lm_buf_oom();
  return p;
}
/* mremap 要求 old_size 页对齐，否则 EINVAL —— 所以映射按 4K 向上取整，
   逻辑容量仍用调用方的字节数；数组只写不读容量外的尾部，多余映射无影响。 */
static inline void* lm_buf_grow(void* old, size_t oldb, size_t newb) {
  if (newb == 0) newb = 1;
#ifdef LM_HAVE_MREMAP
  if (newb >= LM_BIG) {
    if (old && oldb >= LM_BIG) {
      size_t ob = lm_page_up(oldb), nb0 = lm_page_up(newb);
      void* p = mremap(old, ob, nb0, MREMAP_MAYMOVE);
      if (p != MAP_FAILED) {
        if (nb0 > ob) lm_populate((char*)p + ob, nb0 - ob);
        return p;
      }
    } else {
      size_t nb = lm_page_up(newb);
      void* p = mmap(NULL, nb, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
      if (p != MAP_FAILED) {
        /* 预取只在「搬的量够大」时划得来：随后那次 memcpy 会写满映射的前半段，
           先建好页表能把这段缺页摊平。搬得少（reserve 一次性分配，只拷几十字节）
           时预取纯属额外成本 —— 实测 arr 内核因此慢 2~4 ms，struct 内核靠它快 20%。 */
        if (old) {
          if (oldb >= LM_BIG) lm_populate(p, newb);
          memcpy(p, old, oldb < newb ? oldb : newb);
          free(old);
        }
        return p;
      }
    }
  }
#endif
  if (!old) return lm_buf_new(newb);
  if (oldb < LM_BIG) {
    void* p = realloc(old, newb);
    if (p) return p;
  }
  void* p = lm_buf_new(newb);
  memcpy(p, old, oldb < newb ? oldb : newb);
#ifdef LM_HAVE_MREMAP
  if (oldb >= LM_BIG) { munmap(old, oldb); return p; }
#endif
  free(old);
  return p;
}

typedef struct lm_val lm_val;
typedef struct lm_str lm_str;
typedef struct lm_arr lm_arr;
typedef struct lm_iarr lm_iarr;
typedef struct lm_farr lm_farr;
typedef struct lm_map lm_map;
typedef struct lm_imap lm_imap;
typedef struct lm_st  lm_st;
typedef struct lm_sarr lm_sarr;
typedef struct lm_barr lm_barr;

struct lm_val {
  int t;
  union { i64 i; double f; int b; lm_str* s; lm_arr* a; lm_map* m; lm_st* st; void* p;
          lm_iarr* ia; lm_farr* fa; lm_imap* im; lm_sarr* sa; lm_barr* ba; } u;
};
typedef union { i64 i; double f; } lm_slot;
struct lm_str { i64 len; char* data; };
static inline lm_val lm_st_slot_get(lm_st* s, int i);
static inline lm_st* lm_sarr_at(lm_sarr* s, i64 i);
static inline lm_slot* lm_sarr_slot(lm_sarr* s, i64 i);
static inline void lm_st_slot_set(lm_st* s, int i, lm_val x);
static inline void lm_barr_push(lm_barr* a, int v);
struct lm_arr { i64 len, cap; lm_val* items; };
/* 原生元素数组：元素 8 字节，不装箱 */
struct lm_iarr { i64 len, cap; i64* d; };
struct lm_farr { i64 len, cap; double* d; };
struct lm_barr { i64 len, cap; unsigned char* d; };
struct lm_map { i64 n, cap; lm_val* keys; lm_val* vals; lm_val zero; i64* idx; i64 icap; };
/* map[int,int] 专用：键值都是 i64，槽位 8+8 字节，负载因子 ≤ 1/2 */
struct lm_imap { i64 n, cap; i64* k; i64* v; unsigned char* used; };
/* kinds[i]: 0 = 装箱 lm_val，1 = int（8 字节），2 = float（8 字节）
   全标量字段的结构体按 8 字节槽存放，头和槽同一块内存：每实例 8 + 8n 字节 */
typedef struct { const char* name; int n; int packed; const char** fnames; const unsigned char* kinds; } lm_stdesc;
struct lm_st  { const lm_stdesc* d; };
#define LM_ST_SLOT(s, i) ((lm_slot*)((char*)(s) + sizeof(lm_st)) + (i))
/* 结构体数组：描述符只在数组头存一份，元素内联为 [desc 指针 + 8*n 标量槽]。
   1e6 个 {x,y} 只需触碰 24 字节/元素，且没有 1e6 次独立分配。 */
struct lm_sarr { const lm_stdesc* d; i64 len, cap, esz; char* data; };
#define LM_SARR_ESZ(s) ((size_t)(s)->esz)

enum { T_VOID=0, T_INT, T_FLOAT, T_BOOL, T_STR, T_ARR, T_MAP, T_ST, T_PTR, T_CHAN, T_FUTURE, T_SHARED, T_IARR, T_FARR, T_IMAP, T_SARR, T_BARR, T_FN };

static void lm_fatal(const char* msg) {
  fflush(stdout);
  fprintf(stderr, "lumen runtime error: %s\n", msg);
  exit(1);
}
/* 越界：与解释器文案保持一致（下标 k，长度 n） */
static void lm_fatal_idx(i64 i, i64 n) {
  char b[320];
  snprintf(b, sizeof b, "数组越界：下标 %lld，长度 %lld", (long long)i, (long long)n);
  lm_fatal(b);
}
/* 下标检查。默认被 -DLM_NO_BOUNDS 编译掉 —— 与 C 基准同一口径（C 也不查边界）。
   要诊断越界请用 `lumen build --safe`，那时这里的 do{}while 才真的存在。 */
#ifdef LM_NO_BOUNDS
#define LM_CHECK_IDX(i, n) ((void)0)
#else
#define LM_CHECK_IDX(i, n) do { \
    if (LM_UNLIKELY((unsigned long long)(i) >= (unsigned long long)(n))) lm_fatal_idx((i), (n)); \
  } while (0)
#endif
static void lm_fatal_i(const char* msg, i64 x) {
  char b[320];
  snprintf(b, sizeof b, "%s %lld", msg, x);
  lm_fatal(b);
}

static inline lm_val Vvoid(void) { lm_val v; memset(&v,0,sizeof v); v.t=T_VOID; return v; }
static inline lm_val Vint(i64 i) { lm_val v; memset(&v,0,sizeof v); v.t=T_INT; v.u.i=i; return v; }
static inline lm_val Vfloat(double f) { lm_val v; memset(&v,0,sizeof v); v.t=T_FLOAT; v.u.f=f; return v; }
static inline lm_val Vbool(int b) { lm_val v; memset(&v,0,sizeof v); v.t=T_BOOL; v.u.b=b?1:0; return v; }
static lm_val Vptr(void* p) { lm_val v; memset(&v,0,sizeof v); v.t=T_PTR; v.u.p=p; return v; }
static lm_val Vstrn(const char* d, i64 n) {
  lm_val v; memset(&v,0,sizeof v); v.t=T_STR;
  v.u.s = (lm_str*)malloc(sizeof(lm_str));
  v.u.s->len = n;
  v.u.s->data = (char*)malloc((size_t)n + 1);
  if (n) memcpy(v.u.s->data, d, (size_t)n);
  v.u.s->data[n] = 0;
  return v;
}
static lm_val Vstr(const char* c) { return Vstrn(c, (i64)strlen(c)); }

static inline int lm_truthy(lm_val v) {
  if (v.t != T_BOOL) lm_fatal("条件必须是 bool");
  return v.u.b;
}
static inline double lm_numf(lm_val v) {
  if (v.t == T_INT) return (double)v.u.i;
  if (v.t == T_FLOAT) return v.u.f;
  lm_fatal("期望数值");
  return 0;
}
static inline i64 lm_numi(lm_val v) {
  if (v.t == T_INT) return v.u.i;
  if (v.t == T_FLOAT) return (i64)v.u.f;
  lm_fatal("期望整数");
  return 0;
}
/* typed slots 用：原生 i64 除法/取模，保留除零报错语义 */
static inline i64 lm_idiv(i64 a, i64 b) {
  if (b == 0) lm_fatal("整数除以零");
  return a / b;
}
static inline i64 lm_imod(i64 a, i64 b) {
  if (b == 0) lm_fatal("整数取模零");
  return a % b;
}


/* ---------- FFI ----------
 * 做法：每个 extern 在生成的 C 里有一个包装函数，用声明里的签名构造
 * 函数指针，再从 lib 里 dlsym 拿地址。全程只走 int64_t / double / int /
 * const char* 四种 ABI 类型，不出现 void* 强转调用的未定义行为。
 */
#ifndef _WIN32
typedef struct lm_sym { struct lm_sym* next; char* lib; char* name; void* p; } lm_sym;
static lm_sym* lm_symtab = NULL;

static void* lm_ffi_open(const char* lib) {
  void* h = NULL;
  char buf[512];
  if (!lib || !*lib) {
    h = dlopen(NULL, RTLD_LAZY | RTLD_GLOBAL);
  } else {
    h = dlopen(lib, RTLD_LAZY | RTLD_GLOBAL);
    if (!h) { snprintf(buf, sizeof buf, "lib%s.so", lib); h = dlopen(buf, RTLD_LAZY | RTLD_GLOBAL); }
    if (!h) { snprintf(buf, sizeof buf, "lib%s.so.6", lib); h = dlopen(buf, RTLD_LAZY | RTLD_GLOBAL); }
    if (!h) { snprintf(buf, sizeof buf, "%s.so", lib); h = dlopen(buf, RTLD_LAZY | RTLD_GLOBAL); }
  }
  if (!h) {
    char m[768];
    snprintf(m, sizeof m, "无法加载外部库 \"%s\"：%s", lib && *lib ? lib : "", dlerror());
    lm_fatal(m);
  }
  return h;
}

static void* lm_ffi_sym(const char* lib, const char* name) {
  const char* l = (lib && *lib) ? lib : "";
  lm_sym* s = lm_symtab;
  while (s) {
    if (s->p && strcmp(s->name, name) == 0 && strcmp(s->lib, l) == 0) return s->p;
    s = s->next;
  }
  void* h = lm_ffi_open(l);
  void* p = dlsym(h, name);
  if (!p) {
    char m[768];
    snprintf(m, sizeof m, "外部符号 \"%s\" 在 %s 中不存在", name, *l ? l : "当前进程");
    lm_fatal(m);
  }
  lm_sym* e = (lm_sym*)malloc(sizeof(lm_sym));
  e->lib = (char*)malloc(strlen(l) + 1); strcpy(e->lib, l);
  e->name = (char*)malloc(strlen(name) + 1); strcpy(e->name, name);
  e->p = p; e->next = lm_symtab; lm_symtab = e;
  return p;
}
#else
static void* lm_ffi_sym(const char* lib, const char* name) {
  (void)lib; (void)name;
  lm_fatal("FFI 目前只在 POSIX 上实现");
  return NULL;
}
#endif

static i64 lm_ffi_i(lm_val v) { if (v.t != T_INT) lm_fatal("FFI 实参期望 int"); return v.u.i; }
/* int32 形参：截断到 32 位，与 C 的 int 原型对齐 */
static int32_t lm_ffi_i32(lm_val v) {
  if (v.t != T_INT) lm_fatal("FFI 实参期望 int");
  return (int32_t)v.u.i;
}
/* float 形参允许 int 实参（与语言内部的 int→float 隐式拓宽保持一致） */
static double lm_ffi_f(lm_val v) {
  if (v.t == T_FLOAT) return v.u.f;
  if (v.t == T_INT) return (double)v.u.i;
  lm_fatal("FFI 实参期望 float");
  return 0;
}
static int lm_ffi_b(lm_val v) { if (v.t != T_BOOL) lm_fatal("FFI 实参期望 bool"); return v.u.b; }
static const char* lm_ffi_s(lm_val v) { if (v.t != T_STR) lm_fatal("FFI 实参期望 string"); return v.u.s->data; }
static lm_val lm_ffi_rs(const char* s) { return Vstr(s ? s : ""); }

/* ---------- 字符串构造 ---------- */
typedef struct { char* d; i64 len, cap; } lm_sb;
static void sb_init(lm_sb* b) { b->cap = 32; b->len = 0; b->d = (char*)malloc(32); }
static void sb_need(lm_sb* b, i64 extra) {
  if (b->len + extra + 1 <= b->cap) return;
  while (b->len + extra + 1 > b->cap) b->cap *= 2;
  b->d = (char*)realloc(b->d, (size_t)b->cap);
}
static void sb_addn(lm_sb* b, const char* s, i64 n) {
  sb_need(b, n);
  memcpy(b->d + b->len, s, (size_t)n);
  b->len += n;
}
static void sb_adds(lm_sb* b, const char* s) { sb_addn(b, s, (i64)strlen(s)); }
static lm_val sb_take(lm_sb* b) { lm_val v = Vstrn(b->d, b->len); free(b->d); return v; }

static lm_val lm_to_string(lm_val v);
static void sb_val(lm_sb* b, lm_val v) {
  char buf[64];
  switch (v.t) {
    case T_VOID: break;
    case T_INT: snprintf(buf, sizeof buf, "%lld", v.u.i); sb_adds(b, buf); break;
    case T_FLOAT: snprintf(buf, sizeof buf, "%.14g", v.u.f); sb_adds(b, buf); break;
    case T_BOOL: sb_adds(b, v.u.b ? "true" : "false"); break;
    case T_STR: sb_addn(b, v.u.s->data, v.u.s->len); break;
    case T_PTR: snprintf(buf, sizeof buf, "0x%llx", (unsigned long long)(uintptr_t)v.u.p); sb_adds(b, buf); break;
    case T_ARR: {
      sb_adds(b, "[");
      for (i64 i = 0; i < v.u.a->len; i++) { if (i) sb_adds(b, ", "); sb_val(b, v.u.a->items[i]); }
      sb_adds(b, "]");
      break;
    }
    case T_IARR: {
      sb_adds(b, "[");
      for (i64 i = 0; i < v.u.ia->len; i++) { if (i) sb_adds(b, ", "); snprintf(buf, sizeof buf, "%lld", (long long)v.u.ia->d[i]); sb_adds(b, buf); }
      sb_adds(b, "]");
      break;
    }
    case T_FARR: {
      sb_adds(b, "[");
      for (i64 i = 0; i < v.u.fa->len; i++) { if (i) sb_adds(b, ", "); snprintf(buf, sizeof buf, "%.14g", v.u.fa->d[i]); sb_adds(b, buf); }
      sb_adds(b, "]");
      break;
    }
    case T_BARR: {
      sb_adds(b, "[");
      for (i64 i = 0; i < v.u.ba->len; i++) {
        if (i) sb_adds(b, ", ");
        sb_adds(b, v.u.ba->d[i] ? "true" : "false");
      }
      sb_adds(b, "]");
      break;
    }
    case T_SARR: {
      sb_adds(b, "[");
      for (i64 i = 0; i < v.u.sa->len; i++) {
        if (i) sb_adds(b, ", ");
        lm_slot* e = lm_sarr_slot(v.u.sa, i);
        sb_adds(b, v.u.sa->d->name);
        sb_adds(b, " { ");
        for (int j = 0; j < v.u.sa->d->n; j++) {
          if (j) sb_adds(b, ", ");
          sb_adds(b, v.u.sa->d->fnames[j]);
          sb_adds(b, " = ");
          if (v.u.sa->d->kinds[j] == 2) { snprintf(buf, sizeof buf, "%.14g", e[j].f); sb_adds(b, buf); }
          else { snprintf(buf, sizeof buf, "%lld", (long long)e[j].i); sb_adds(b, buf); }
        }
        sb_adds(b, " }");
      }
      sb_adds(b, "]");
      break;
    }
    case T_IMAP: {
      sb_adds(b, "{");
      int first = 1;
      for (i64 i = 0; i < v.u.im->cap; i++) {
        if (!v.u.im->used[i]) continue;
        if (!first) sb_adds(b, ", ");
        first = 0;
        snprintf(buf, sizeof buf, "%lld = %lld", (long long)v.u.im->k[i], (long long)v.u.im->v[i]);
        sb_adds(b, buf);
      }
      sb_adds(b, "}");
      break;
    }
    case T_MAP: {
      sb_adds(b, "{");
      for (i64 i = 0; i < v.u.m->n; i++) {
        if (i) sb_adds(b, ", ");
        lm_val k = v.u.m->keys[i];
        if (k.t == T_STR) sb_addn(b, k.u.s->data, k.u.s->len);
        else sb_val(b, k);
        sb_adds(b, " = ");
        sb_val(b, v.u.m->vals[i]);
      }
      sb_adds(b, "}");
      break;
    }
    case T_ST: {
      sb_adds(b, v.u.st->d->name);
      sb_adds(b, " {");
      for (int i = 0; i < v.u.st->d->n; i++) {
        if (i) sb_adds(b, ", ");
        sb_adds(b, v.u.st->d->fnames[i]);
        sb_adds(b, " = ");
        sb_val(b, lm_st_slot_get(v.u.st, i));
      }
      sb_adds(b, "}");
      break;
    }
  }
}
static lm_val lm_to_string(lm_val v) {
  lm_sb b; sb_init(&b); sb_val(&b, v); return sb_take(&b);
}

/* ---------- 打印 ---------- */
static lm_val lm_print(i64 n, lm_val* a) {
  lm_sb b; sb_init(&b);
  for (i64 i = 0; i < n; i++) {
    if (i) sb_adds(&b, "\t");
    sb_val(&b, a[i]);
  }
  sb_adds(&b, "\n");
  fwrite(b.d, 1, (size_t)b.len, stdout);
  fflush(stdout);
  free(b.d);
  return Vvoid();
}

/* ---------- 算术 ---------- */
static inline lm_val lm_add(lm_val a, lm_val b) {
  if (a.t==T_INT && b.t==T_INT) return Vint(a.u.i + b.u.i);
  return Vfloat(lm_numf(a) + lm_numf(b));
}
static inline lm_val lm_sub(lm_val a, lm_val b) {
  if (a.t==T_INT && b.t==T_INT) return Vint(a.u.i - b.u.i);
  return Vfloat(lm_numf(a) - lm_numf(b));
}
static inline lm_val lm_mul(lm_val a, lm_val b) {
  if (a.t==T_INT && b.t==T_INT) return Vint(a.u.i * b.u.i);
  return Vfloat(lm_numf(a) * lm_numf(b));
}
static inline lm_val lm_div(lm_val a, lm_val b) {
  if (a.t==T_INT && b.t==T_INT) {
    if (b.u.i == 0) lm_fatal("整数除以零");
    return Vint(a.u.i / b.u.i);
  }
  return Vfloat(lm_numf(a) / lm_numf(b));
}
static inline lm_val lm_mod(lm_val a, lm_val b) {
  if (a.t==T_INT && b.t==T_INT) {
    if (b.u.i == 0) lm_fatal("整数取模零");
    return Vint(a.u.i % b.u.i);
  }
  return Vfloat(fmod(lm_numf(a), lm_numf(b)));
}
static inline lm_val lm_neg(lm_val a) {
  if (a.t==T_INT) return Vint(-a.u.i);
  return Vfloat(-lm_numf(a));
}
static lm_val lm_not(lm_val a) { return Vbool(!lm_truthy(a)); }

/* ---------- 比较 ---------- */
static int lm_eqv(lm_val a, lm_val b) {
  if ((a.t==T_INT||a.t==T_FLOAT) && (b.t==T_INT||b.t==T_FLOAT)) {
    if (a.t==T_INT && b.t==T_INT) return a.u.i == b.u.i;
    return lm_numf(a) == lm_numf(b);
  }
  if (a.t != b.t) return 0;
  switch (a.t) {
    case T_VOID: return 1;
    case T_BOOL: return a.u.b == b.u.b;
    case T_STR: return a.u.s->len == b.u.s->len && memcmp(a.u.s->data, b.u.s->data, (size_t)a.u.s->len) == 0;
    case T_PTR: return a.u.p == b.u.p;
    case T_ARR: return a.u.a == b.u.a;
    case T_MAP: return a.u.m == b.u.m;
    case T_IARR: return a.u.ia == b.u.ia;
    case T_FARR: return a.u.fa == b.u.fa;
    case T_IMAP: return a.u.im == b.u.im;
    case T_SARR: return a.u.sa == b.u.sa;
    case T_BARR: return a.u.ba == b.u.ba;
    case T_ST: {
      if (a.u.st == b.u.st) return 1;
      if (a.u.st->d->n != b.u.st->d->n) return 0;
      for (int i = 0; i < a.u.st->d->n; i++)
        if (!lm_eqv(lm_st_slot_get(a.u.st, i), lm_st_slot_get(b.u.st, i))) return 0;
      return 1;
    }
    default: return 0;
  }
}
static inline lm_val lm_eq(lm_val a, lm_val b) { return Vbool(lm_eqv(a,b)); }
static lm_val lm_ne(lm_val a, lm_val b) { return Vbool(!lm_eqv(a,b)); }

static int lm_cmp(lm_val a, lm_val b) {
  if (a.t==T_STR && b.t==T_STR) {
    i64 n = a.u.s->len < b.u.s->len ? a.u.s->len : b.u.s->len;
    int c = memcmp(a.u.s->data, b.u.s->data, (size_t)n);
    if (c) return c < 0 ? -1 : 1;
    if (a.u.s->len == b.u.s->len) return 0;
    return a.u.s->len < b.u.s->len ? -1 : 1;
  }
  double x = lm_numf(a), y = lm_numf(b);
  if (x < y) return -1;
  if (x > y) return 1;
  return 0;
}
static inline lm_val lm_lt(lm_val a, lm_val b) { return Vbool(lm_cmp(a,b) < 0); }
static inline lm_val lm_le(lm_val a, lm_val b) { return Vbool(lm_cmp(a,b) <= 0); }
static inline lm_val lm_gt(lm_val a, lm_val b) { return Vbool(lm_cmp(a,b) > 0); }
static inline lm_val lm_ge(lm_val a, lm_val b) { return Vbool(lm_cmp(a,b) >= 0); }

static lm_val lm_cat(lm_val a, lm_val b) {
  lm_sb s; sb_init(&s);
  sb_val(&s, a);
  sb_val(&s, b);
  return sb_take(&s);
}

/* ---------- 数组 ---------- */
static lm_arr* lm_arr_new(i64 cap) {
  lm_arr* a = (lm_arr*)malloc(sizeof(lm_arr));
  a->len = 0;
  a->cap = cap > 0 ? cap : 4;
  a->items = (lm_val*)malloc(sizeof(lm_val) * (size_t)a->cap);
  return a;
}
static lm_val lm_Varr(lm_arr* a) {
  lm_val v; memset(&v,0,sizeof v); v.t=T_ARR; v.u.a=a; return v;
}
static void lm_arr_push(lm_arr* a, lm_val v) {
  if (a->len == a->cap) {
    a->cap *= 2;
    a->items = (lm_val*)realloc(a->items, sizeof(lm_val) * (size_t)a->cap);
  }
  a->items[a->len++] = v;
}
/* ---------- 原生元素数组（int[] / float[]） ---------- */
static inline lm_iarr* lm_iarr_new(i64 cap) {
  lm_iarr* a = (lm_iarr*)malloc(sizeof(lm_iarr));
  a->len = 0;
  a->cap = cap > 0 ? cap : 1024;
  a->d = (i64*)lm_buf_new(sizeof(i64) * (size_t)a->cap);
  return a;
}
static inline lm_val lm_Viarr(lm_iarr* a) {
  lm_val v; memset(&v,0,sizeof v); v.t=T_IARR; v.u.ia=a; return v;
}
static inline void lm_iarr_push(lm_iarr* a, i64 v) {
  if (a->len == a->cap) {
    size_t ob = sizeof(i64) * (size_t)a->cap;
    a->cap *= 4;
    a->d = (i64*)lm_buf_grow(a->d, ob, sizeof(i64) * (size_t)a->cap);
  }
  a->d[a->len++] = v;
}
static inline i64 lm_iarr_get(const lm_iarr* a, i64 i) {
  LM_CHECK_IDX(i, a->len);
  return a->d[i];
}
static inline void lm_iarr_set(lm_iarr* a, i64 i, i64 v) {
  LM_CHECK_IDX(i, a->len);
  a->d[i] = v;
}
/* 循环内加速版：把数组头的 len 与数据指针先提到局部再访问。
   直接读 a->len / a->d 时数组头在堆上，gcc 无法证明循环不变，会拒绝向量化；
   换成传值后 matmul 内层 6.0 ms → 1.35 ms。语义与上面完全等价。 */
static inline i64 lm_iarr_getf(i64 len, const i64* d, i64 i) {
  LM_CHECK_IDX(i, len);
  return d[i];
}
static inline void lm_iarr_setf(i64 len, i64* d, i64 i, i64 v) {
  LM_CHECK_IDX(i, len);
  d[i] = v;
}
static inline i64 lm_iarr_len(lm_iarr* a) { return a->len; }
/* 一次预留 extra 个槽：批量 push 用，避免逐次倍增带来的重复缺页与拷贝 */
static inline void lm_iarr_reserve(lm_iarr* a, i64 extra) {
  if (extra <= 0) return;
  i64 need = a->len + extra;
  if (need <= a->cap) return;
  i64 nc = a->cap ? a->cap : 1024;
  while (nc < need) nc *= 4;
  size_t ob = sizeof(i64) * (size_t)a->cap;
  a->d = (i64*)lm_buf_grow(a->d, ob, sizeof(i64) * (size_t)nc);
  a->cap = nc;
}

static inline lm_farr* lm_farr_new(i64 cap) {
  lm_farr* a = (lm_farr*)malloc(sizeof(lm_farr));
  a->len = 0;
  a->cap = cap > 0 ? cap : 1024;
  a->d = (double*)lm_buf_new(sizeof(double) * (size_t)a->cap);
  return a;
}
static inline lm_val lm_Vfarr(lm_farr* a) {
  lm_val v; memset(&v,0,sizeof v); v.t=T_FARR; v.u.fa=a; return v;
}
static inline void lm_farr_push(lm_farr* a, double v) {
  if (a->len == a->cap) {
    size_t ob = sizeof(double) * (size_t)a->cap;
    a->cap *= 4;
    a->d = (double*)lm_buf_grow(a->d, ob, sizeof(double) * (size_t)a->cap);
  }
  a->d[a->len++] = v;
}
static inline double lm_farr_get(const lm_farr* a, i64 i) {
  LM_CHECK_IDX(i, a->len);
  return a->d[i];
}
static inline void lm_farr_set(lm_farr* a, i64 i, double v) {
  LM_CHECK_IDX(i, a->len);
  a->d[i] = v;
}
static inline double lm_farr_getf(i64 len, const double* d, i64 i) {
  LM_CHECK_IDX(i, len);
  return d[i];
}
static inline void lm_farr_setf(i64 len, double* d, i64 i, double v) {
  LM_CHECK_IDX(i, len);
  d[i] = v;
}
static inline i64 lm_farr_len(lm_farr* a) { return a->len; }
static inline void lm_farr_reserve(lm_farr* a, i64 extra) {
  if (extra <= 0) return;
  i64 need = a->len + extra;
  if (need <= a->cap) return;
  i64 nc = a->cap ? a->cap : 1024;
  while (nc < need) nc *= 4;
  size_t ob = sizeof(double) * (size_t)a->cap;
  a->d = (double*)lm_buf_grow(a->d, ob, sizeof(double) * (size_t)nc);
  a->cap = nc;
}

static lm_val lm_push(lm_val a, lm_val v) {
  if (a.t == T_IARR) { lm_iarr_push(a.u.ia, lm_numi(v)); return Vvoid(); }
  if (a.t == T_FARR) { lm_farr_push(a.u.fa, lm_numf(v)); return Vvoid(); }
  if (a.t == T_BARR) {
    int b = v.t == T_BOOL ? v.u.b : (v.t == T_INT ? (v.u.i != 0) : 0);
    lm_barr_push(a.u.ba, b);
    return Vvoid();
  }
  if (a.t != T_ARR) lm_fatal("push 的第一个参数必须是数组");
  lm_arr_push(a.u.a, v);
  return Vvoid();
}

/* ---------- 映射（开放寻址哈希索引 + 稠密键值数组） ---------- */
static inline unsigned long long lm_ihash(i64 k) {
  unsigned long long x = (unsigned long long)k;
  x ^= x >> 33; x *= 0xff51afd7ed558ccdULL; x ^= x >> 33;
  return x;
}
static unsigned long long lm_hash(lm_val v) {
  if (v.t == T_INT) return lm_ihash(v.u.i);
  if (v.t == T_FLOAT) {
    double d = v.u.f;
    unsigned long long x; memcpy(&x, &d, sizeof x);
    x ^= x >> 33; x *= 0xff51afd7ed558ccdULL; x ^= x >> 33;
    return x;
  }
  if (v.t == T_STR) {
    unsigned long long h = 1469598103934665603ULL;
    for (i64 i = 0; i < v.u.s->len; i++) {
      h ^= (unsigned long long)(unsigned char)v.u.s->data[i];
      h *= 1099511628211ULL;
    }
    return h;
  }
  return (unsigned long long)(uintptr_t)v.u.p;
}
static lm_map* lm_map_new(lm_val zero) {
  lm_map* m = (lm_map*)malloc(sizeof(lm_map));
  m->n = 0;
  m->cap = 8;
  m->keys = (lm_val*)malloc(sizeof(lm_val) * (size_t)m->cap);
  m->vals = (lm_val*)malloc(sizeof(lm_val) * (size_t)m->cap);
  m->zero = zero;
  m->idx = NULL;
  m->icap = 0;
  return m;
}
static lm_val lm_Vmap(lm_map* m) {
  lm_val v; memset(&v,0,sizeof v); v.t=T_MAP; v.u.m=m; return v;
}
static void lm_map_rehash(lm_map* m) {
  i64 ncap = m->icap ? m->icap * 2 : 64;
  free(m->idx);
  m->idx = (i64*)malloc(sizeof(i64) * (size_t)ncap);
  memset(m->idx, 0, sizeof(i64) * (size_t)ncap);
  m->icap = ncap;
  for (i64 i = 0; i < m->n; i++) {
    unsigned long long mask = (unsigned long long)(ncap - 1);
    unsigned long long h = lm_hash(m->keys[i]) & mask;
    while (m->idx[h]) h = (h + 1) & mask;
    m->idx[h] = i + 1;
  }
}
static i64 lm_map_find(lm_map* m, lm_val k) {
  if (m->n == 0) return -1;
  unsigned long long mask = (unsigned long long)(m->icap - 1);
  unsigned long long h = lm_hash(k) & mask;
  while (m->idx[h]) {
    i64 i = m->idx[h] - 1;
    if (lm_eqv(m->keys[i], k)) return i;
    h = (h + 1) & mask;
  }
  return -1;
}
static lm_val lm_map_get(lm_map* m, lm_val k) {
  i64 i = lm_map_find(m, k);
  return i < 0 ? m->zero : m->vals[i];
}
static void lm_map_set(lm_map* m, lm_val k, lm_val v) {
  i64 i = lm_map_find(m, k);
  if (i >= 0) { m->vals[i] = v; return; }
  if (m->n == m->cap) {
    m->cap *= 2;
    m->keys = (lm_val*)realloc(m->keys, sizeof(lm_val) * (size_t)m->cap);
    m->vals = (lm_val*)realloc(m->vals, sizeof(lm_val) * (size_t)m->cap);
  }
  m->keys[m->n] = k;
  m->vals[m->n] = v;
  m->n++;
  if (m->n * 2 >= m->icap) { lm_map_rehash(m); return; }
  unsigned long long mask = (unsigned long long)(m->icap - 1);
  unsigned long long h = lm_hash(k) & mask;
  while (m->idx[h]) h = (h + 1) & mask;
  m->idx[h] = m->n;
}
/* map[int,int] 原生读写：绕过 lm_val 装箱 */
static inline i64 lm_map_geti(lm_map* m, i64 k) {
  if (m->n == 0) return 0;
  unsigned long long mask = (unsigned long long)(m->icap - 1);
  unsigned long long h = lm_ihash(k) & mask;
  while (m->idx[h]) {
    i64 i = m->idx[h] - 1;
    lm_val kv = m->keys[i];
    if (kv.t == T_INT && kv.u.i == k) return m->vals[i].t == T_INT ? m->vals[i].u.i : 0;
    h = (h + 1) & mask;
  }
  return 0;
}
/* 命中键就在原生路径上改写；只有新键才落到通用插入（预热阶段一次性开销） */
static inline void lm_map_seti(lm_map* m, i64 k, i64 v) {
  if (m->icap == 0 || m->idx == NULL) { lm_map_set(m, Vint(k), Vint(v)); return; }
  unsigned long long mask = (unsigned long long)(m->icap - 1);
  unsigned long long h = lm_ihash(k) & mask;
  while (m->idx[h]) {
    i64 i = m->idx[h] - 1;
    lm_val kv = m->keys[i];
    if (kv.t == T_INT && kv.u.i == k) { m->vals[i] = Vint(v); return; }
    h = (h + 1) & mask;
  }
  lm_map_set(m, Vint(k), Vint(v));
}
static lm_val lm_map_len(lm_val v) { return Vint(v.u.m->n); }

/* ---------- map[int,int] 专用表 ---------- */
static inline unsigned long long lm_ihash_f(i64 k) {
  unsigned long long h = (unsigned long long)k * 0x9E3779B97F4A7C15ULL;
  return h ^ (h >> 29);
}
/* 表容量远小于 2^32，用 32 位掩码做探测，省掉一轮 64 位运算 */
static inline unsigned lm_ihash_i(i64 k) {
  unsigned long long h = (unsigned long long)k * 0x9E3779B97F4A7C15ULL;
  h ^= h >> 29;
  return (unsigned)(h ^ (h >> 32));
}
static void lm_imap_put_raw(lm_imap* m, i64 k, i64 v) {
  unsigned long long mask = (unsigned long long)(m->cap - 1);
  unsigned long long h = lm_ihash_f(k) & mask;
  while (m->used[h]) {
    if (m->k[h] == k) { m->v[h] = v; return; }
    h = (h + 1) & mask;
  }
  m->used[h] = 1;
  m->k[h] = k;
  m->v[h] = v;
  m->n++;
}
static void lm_imap_grow(lm_imap* m) {
  i64 oc = m->cap;
  i64* ok = m->k; i64* ov = m->v; unsigned char* ou = m->used;
  m->cap = oc ? oc * 2 : 16;
  m->n = 0;
  m->k = (i64*)malloc(sizeof(i64) * (size_t)m->cap);
  m->v = (i64*)malloc(sizeof(i64) * (size_t)m->cap);
  m->used = (unsigned char*)calloc((size_t)m->cap, 1);
  if (!m->k || !m->v || !m->used) lm_fatal("内存不足");
  for (i64 i = 0; i < oc; i++) if (ou[i]) lm_imap_put_raw(m, ok[i], ov[i]);
  free(ok); free(ov); free(ou);
}
static inline void lm_imap_set(lm_imap* m, i64 k, i64 v) {
  if (m->cap == 0 || m->n * 2 >= m->cap) lm_imap_grow(m);
  lm_imap_put_raw(m, k, v);
}
static inline i64 lm_imap_get(lm_imap* m, i64 k) {
  if (m->cap == 0) return 0;
  unsigned long long mask = (unsigned long long)(m->cap - 1);
  unsigned long long h = lm_ihash_f(k) & mask;
  while (m->used[h]) {
    if (m->k[h] == k) return m->v[h];
    h = (h + 1) & mask;
  }
  return 0;
}
static inline i64 lm_imap_len(lm_imap* m) { return m->n; }
/* m[k] = m[k] + d 合并成一次探测：省掉「先查再写」的第二趟哈希与探测 */
static inline i64 lm_imap_incr(lm_imap* m, i64 k, i64 d) {
  if (m->cap == 0 || m->n * 2 >= m->cap) lm_imap_grow(m);
  unsigned long long mask = (unsigned long long)(m->cap - 1);
  unsigned long long h = lm_ihash_f(k) & mask;
  while (m->used[h]) {
    if (m->k[h] == k) { m->v[h] += d; return m->v[h]; }
    h = (h + 1) & mask;
  }
  m->used[h] = 1; m->k[h] = k; m->v[h] = d; m->n++;
  return d;
}
static inline lm_imap* lm_imap_new(void) {
  lm_imap* m = (lm_imap*)malloc(sizeof(lm_imap));
  m->n = 0; m->cap = 0; m->k = NULL; m->v = NULL; m->used = NULL;
  return m;
}
static inline lm_val lm_Vimap(lm_imap* m) {
  lm_val v; memset(&v,0,sizeof v); v.t=T_IMAP; v.u.im=m; return v;
}

/* ---------- 结构体 ---------- */
/* 结构体从不单独 free（值语义只靠深拷贝，没有回收），用 64KB 块 bump 分配省掉 malloc */
static char* lm_st_pool = NULL;
static size_t lm_st_room = 0;
static inline void* lm_st_alloc(size_t need) {
  need = (need + 7) & ~(size_t)7;  /* 8 字节对齐即可：槽位是 i64/double */
  if (need > lm_st_room) {
    size_t blk = need > (1u << 20) ? need : (1u << 20);
    lm_st_pool = (char*)malloc(blk);
    if (!lm_st_pool) lm_fatal("内存不足");
    lm_st_room = blk;
  }
  void* p = lm_st_pool;
  lm_st_pool += need;
  lm_st_room -= need;
  return p;
}
static inline lm_st* lm_st_new(const lm_stdesc* d) {
  /* 单块分配：结构体头与字段槽同一块，减少一半分配次数 */
  int n = d->n > 0 ? d->n : 1;
  size_t esz = d->packed ? sizeof(lm_slot) : sizeof(lm_val);
  lm_st* s = (lm_st*)lm_st_alloc(sizeof(lm_st) + esz * (size_t)n);
  s->d = d;
  /* 不清零：字面量会写满所有字段，深拷贝也逐字段覆盖 */
  return s;
}
static inline lm_val lm_stv(lm_st* s) {
  lm_val v; memset(&v,0,sizeof v); v.t=T_ST; v.u.st=s; return v;
}
/* ---- 结构体数组：元素内联（只放标量槽），描述符只存数组头一份 ---- */
static inline lm_sarr* lm_sarr_new(const lm_stdesc* d) {
  lm_sarr* s = (lm_sarr*)malloc(sizeof(lm_sarr));
  if (!s) lm_fatal("内存不足");
  s->d = d; s->len = 0; s->cap = 0; s->data = NULL;
  s->esz = 8 * (i64)(d->n > 0 ? d->n : 1);
  return s;
}
static void lm_sarr_grow(lm_sarr* s) {
  i64 oc = s->cap;
  i64 nc = oc ? oc * 4 : 4096;
  s->data = (char*)lm_buf_grow(s->data, (size_t)oc * LM_SARR_ESZ(s), (size_t)nc * LM_SARR_ESZ(s));
  s->cap = nc;
}
static inline lm_slot* lm_sarr_slot(lm_sarr* s, i64 i) {
  LM_CHECK_IDX(i, s->len);
  return (lm_slot*)(s->data + (size_t)i * LM_SARR_ESZ(s));
}
/* 兼容：把某个元素打包成一个独立结构体值（仅用于把元素当值传出去的场合） */
static inline lm_st* lm_sarr_at(lm_sarr* s, i64 i) {
  lm_slot* e = lm_sarr_slot(s, i);
  int n = s->d->n > 0 ? s->d->n : 1;
  lm_st* t = (lm_st*)lm_st_alloc(sizeof(lm_st) + sizeof(lm_slot) * (size_t)n);
  t->d = s->d;
  for (int j = 0; j < n; j++) LM_ST_SLOT(t, j)[0] = e[j];
  return t;
}
/* 在数组尾部就位构造：返回可写槽位，字段直接写进去 */
static inline lm_slot* lm_sarr_push_slot(lm_sarr* s) {
  if (s->len >= s->cap) lm_sarr_grow(s);
  lm_slot* e = (lm_slot*)(s->data + (size_t)s->len * LM_SARR_ESZ(s));
  s->len++;
  return e;
}
static void lm_sarr_push(lm_sarr* s, lm_st* v) {
  if (s->len >= s->cap) lm_sarr_grow(s);
  lm_slot* e = (lm_slot*)(s->data + (size_t)s->len * LM_SARR_ESZ(s));
  for (int j = 0; j < s->d->n; j++) e[j] = *LM_ST_SLOT(v, j);
  s->len++;
}
static inline void lm_sarr_set(lm_sarr* s, i64 i, lm_st* v) {
  lm_slot* e = lm_sarr_slot(s, i);
  for (int j = 0; j < s->d->n; j++) e[j] = *LM_ST_SLOT(v, j);
}
static inline i64 lm_sarr_len(lm_sarr* s) { return s->len; }
static inline lm_val lm_Vsarr(lm_sarr* s) {
  lm_val v; memset(&v,0,sizeof v); v.t=T_SARR; v.u.sa=s; return v;
}
/* ---- bool 数组：1 字节/格 ---- */
static inline lm_barr* lm_barr_new(i64 cap) {
  lm_barr* a = (lm_barr*)malloc(sizeof(lm_barr));
  if (!a) lm_fatal("内存不足");
  a->len = 0; a->cap = cap > 0 ? cap : 0;
  a->d = a->cap ? (unsigned char*)lm_buf_new((size_t)a->cap) : NULL;
  return a;
}
static void lm_barr_grow(lm_barr* a) {
  i64 oc = a->cap;
  i64 nc = oc ? oc * 4 : 1024;
  a->d = (unsigned char*)lm_buf_grow(a->d, (size_t)oc, (size_t)nc);
  a->cap = nc;
}
static inline void lm_barr_push(lm_barr* a, int v) {
  if (a->len >= a->cap) lm_barr_grow(a);
  a->d[a->len++] = (unsigned char)(v ? 1 : 0);
}
static inline int lm_barr_get(lm_barr* a, i64 i) {
  LM_CHECK_IDX(i, a->len);
  return (int)a->d[i];
}
static inline void lm_barr_set(lm_barr* a, i64 i, int v) {
  LM_CHECK_IDX(i, a->len);
  a->d[i] = (unsigned char)(v ? 1 : 0);
}
static inline i64 lm_barr_getf(i64 len, const unsigned char* d, i64 i) {
  LM_CHECK_IDX(i, len);
  return (i64)d[i];
}
static inline void lm_barr_setf(i64 len, unsigned char* d, i64 i, i64 v) {
  LM_CHECK_IDX(i, len);
  d[i] = (unsigned char)(v ? 1 : 0);
}
static inline i64 lm_barr_len(lm_barr* a) { return a->len; }
static inline void lm_barr_reserve(lm_barr* a, i64 extra) {
  if (extra <= 0) return;
  i64 need = a->len + extra;
  if (need <= a->cap) return;
  i64 nc = a->cap ? a->cap : 1024;
  while (nc < need) nc *= 4;
  a->d = (unsigned char*)lm_buf_grow(a->d, (size_t)a->cap, (size_t)nc);
  a->cap = nc;
}
static inline lm_val lm_Vbarr(lm_barr* a) {
  lm_val v; memset(&v,0,sizeof v); v.t=T_BARR; v.u.ba=a; return v;
}
/* ---------- 表示归一化 ----------
   int[]/float[]/bool[] 在运行时有两种物理表示：
     T_IARR/T_FARR/T_BARR —— 紧凑元素（8/8/1 字节），带类型标注的路径走这条；
     T_ARR                 —— 每个元素 16 字节 lm_val，推断不出元素类型的数组字面量走这条。
   两者在 union 里共用一片内存，len 字段布局相同，所以长度读出来是对的；
   但 d 的步长不同，按紧凑表示直读 T_ARR 会读到 tag/payload 交错的数据。
   因此在「外部值进入本地原生数组变量」的每个边界（形参入口、local 初始化）归一化一次。 */
static lm_val lm_iarr_from_val(lm_val v) {
  if (v.t != T_ARR) return v;
  i64 n = v.u.a->len;
  lm_iarr* a = lm_iarr_new(n);
  for (i64 i = 0; i < n; i++) lm_iarr_push(a, lm_numi(v.u.a->items[i]));
  return lm_Viarr(a);
}
static lm_val lm_farr_from_val(lm_val v) {
  if (v.t != T_ARR) return v;
  i64 n = v.u.a->len;
  lm_farr* a = lm_farr_new(n);
  for (i64 i = 0; i < n; i++) lm_farr_push(a, lm_numf(v.u.a->items[i]));
  return lm_Vfarr(a);
}
static lm_val lm_barr_from_val(lm_val v) {
  if (v.t != T_ARR) return v;
  i64 n = v.u.a->len;
  lm_barr* a = lm_barr_new(n);
  for (i64 i = 0; i < n; i++) {
    lm_val e = v.u.a->items[i];
    lm_barr_push(a, e.t == T_BOOL ? e.u.b : (e.t == T_INT ? (e.u.i != 0) : 0));
  }
  return lm_Vbarr(a);
}
static int lm_st_find(lm_st* s, const char* fn) {
  /* 先比首字节：绝大多数查不中的字段名一次比较就能排除 */
  for (int i = 0; i < s->d->n; i++) {
    const char* a = s->d->fnames[i];
    if (a[0] == fn[0] && strcmp(a, fn) == 0) return i;
  }
  return -1;
}
/* 按字段槽存放的取值/存值 */
static inline lm_val lm_st_slot_get(lm_st* s, int i) {
  if (!s->d->packed) return ((lm_val*)((char*)s + sizeof(lm_st)))[i];
  unsigned char k = s->d->kinds[i];
  lm_slot sl = *LM_ST_SLOT(s, i);
  if (k == 1) return Vint(sl.i);
  if (k == 2) return Vfloat(sl.f);
  return Vvoid();
}
static inline void lm_st_slot_set(lm_st* s, int i, lm_val x) {
  if (!s->d->packed) { ((lm_val*)((char*)s + sizeof(lm_st)))[i] = x; return; }
  unsigned char k = s->d->kinds[i];
  lm_slot* sl = LM_ST_SLOT(s, i);
  if (k == 1) sl->i = lm_numi(x);
  else if (k == 2) sl->f = lm_numf(x);
}
/* 字段类型在编译期已知时：直接取/存原生值，省掉装箱与 kind 判断 */
static inline i64 lm_st_geti_i(lm_val v, i64 i) {
  lm_st* s = v.u.st;
  if (s->d->packed) return LM_ST_SLOT(s, i)->i;
  return lm_numi(((lm_val*)((char*)s + sizeof(lm_st)))[i]);
}
static inline double lm_st_geti_f(lm_val v, i64 i) {
  lm_st* s = v.u.st;
  if (s->d->packed) return LM_ST_SLOT(s, i)->f;
  return lm_numf(((lm_val*)((char*)s + sizeof(lm_st)))[i]);
}
static inline void lm_st_seti_i(lm_val v, i64 i, i64 x) {
  lm_st* s = v.u.st;
  if (s->d->packed) { LM_ST_SLOT(s, i)->i = x; return; }
  ((lm_val*)((char*)s + sizeof(lm_st)))[i] = Vint(x);
}
static inline void lm_st_seti_f(lm_val v, i64 i, double x) {
  lm_st* s = v.u.st;
  if (s->d->packed) { LM_ST_SLOT(s, i)->f = x; return; }
  ((lm_val*)((char*)s + sizeof(lm_st)))[i] = Vfloat(x);
}
/* 编译期已知字段序时按索引直取，省掉字符串比较 */
static inline lm_val lm_st_geti(lm_val v, i64 i) { return lm_st_slot_get(v.u.st, (int)i); }
static inline lm_val lm_st_seti(lm_val v, i64 i, lm_val x) { lm_st_slot_set(v.u.st, (int)i, x); return x; }
static lm_val lm_st_get(lm_val v, const char* fn) {
  if (v.t != T_ST) lm_fatal("对非结构体取字段");
  int i = lm_st_find(v.u.st, fn);
  if (i < 0) { char b[256]; snprintf(b,sizeof b,"结构体 %s 没有字段 %s", v.u.st->d->name, fn); lm_fatal(b); }
  return lm_st_slot_get(v.u.st, i);
}
static lm_val lm_st_set(lm_val v, const char* fn, lm_val x) {
  if (v.t != T_ST) lm_fatal("对非结构体写字段");
  int i = lm_st_find(v.u.st, fn);
  if (i < 0) { char b[256]; snprintf(b,sizeof b,"结构体 %s 没有字段 %s", v.u.st->d->name, fn); lm_fatal(b); }
  lm_st_slot_set(v.u.st, i, x);
  return x;
}

/* ---------- 闭包：统一的间接调用约定 ----------
   所有闭包体都编成 `lm_val f(void* ep, i64 argc, lm_val* a)`：
   ep 指向创建时的 env（捕获变量的快照），参数打包成数组。
   这样"闭包"就是一个普通 lm_val，能存变量、进数组、作为参数/返回值传递。 */
typedef lm_val (*lm_fnp)(void* ep, i64 argc, lm_val* a);
typedef struct { lm_fnp fp; void* ep; } lm_fnobj;
static inline lm_val lm_mkfn(lm_fnp fp, void* ep) {
  lm_fnobj* o = (lm_fnobj*)malloc(sizeof(lm_fnobj));
  if (!o) lm_buf_oom();
  o->fp = fp;
  o->ep = ep;
  lm_val v; memset(&v, 0, sizeof v); v.t = T_FN; v.u.p = o; return v;
}
static inline lm_val lm_call_fn(lm_val f, i64 argc, lm_val* a) {
  if (f.t != T_FN) lm_fatal("调用了一个不是函数的值");
  lm_fnobj* o = (lm_fnobj*)f.u.p;
  return o->fp(o->ep, argc, a);
}

/* ---------- 深拷贝（结构体值语义；数组/映射只拷句柄） ---------- */
static inline lm_val lm_clone(lm_val v) {
  /* 标量没有堆对象，直接返回（热路径上能省掉一次分支与拷贝） */
  if (v.t == T_INT || v.t == T_FLOAT || v.t == T_BOOL || v.t == T_VOID || v.t == T_PTR) return v;
  if (v.t != T_ST) return v;
  lm_st* s = v.u.st;
  lm_st* n = lm_st_new(s->d);
  for (int i = 0; i < s->d->n; i++) lm_st_slot_set(n, i, lm_clone(lm_st_slot_get(s, i)));
  return lm_stv(n);
}

/* ---------- 长度 / 下标 ---------- */
static lm_val lm_len(lm_val v) {
  switch (v.t) {
    case T_STR: return Vint(v.u.s->len);
    case T_ARR: return Vint(v.u.a->len);
    case T_IARR: return Vint(v.u.ia->len);
    case T_FARR: return Vint(v.u.fa->len);
    case T_IMAP: return Vint(v.u.im->n);
    case T_SARR: return Vint(v.u.sa->len);
    case T_BARR: return Vint(v.u.ba->len);
    case T_MAP: return Vint(v.u.m->n);
    default: lm_fatal("长度只能用 string/数组/映射");
  }
  return Vvoid();
}
static lm_val lm_idx_get(lm_val c, lm_val i) {
  if (c.t == T_STR) {
    i64 k = lm_numi(i);
    if (k < 0 || k >= c.u.s->len) lm_fatal_i("字符串越界，下标", k);
    return Vint((unsigned char)c.u.s->data[k]);
  }
  if (c.t == T_ARR) {
    i64 k = lm_numi(i);
    LM_CHECK_IDX(k, c.u.a->len);
    return c.u.a->items[k];
  }
  if (c.t == T_IARR) {
    i64 k = lm_numi(i);
    LM_CHECK_IDX(k, c.u.ia->len);
    return Vint(c.u.ia->d[k]);
  }
  if (c.t == T_FARR) {
    i64 k = lm_numi(i);
    LM_CHECK_IDX(k, c.u.fa->len);
    return Vfloat(c.u.fa->d[k]);
  }
  if (c.t == T_BARR) {
    i64 k = lm_numi(i);
    LM_CHECK_IDX(k, c.u.ba->len);
    return Vbool(c.u.ba->d[k]);
  }
  if (c.t == T_IMAP) return Vint(lm_imap_get(c.u.im, lm_numi(i)));
  if (c.t == T_MAP) return lm_map_get(c.u.m, i);
  lm_fatal("只能对 string/数组/映射取下标");
  return Vvoid();
}
static lm_val lm_idx_set(lm_val c, lm_val i, lm_val x) {
  if (c.t == T_IARR) {
    i64 k = lm_numi(i);
    LM_CHECK_IDX(k, c.u.ia->len);
    c.u.ia->d[k] = lm_numi(x);
    return x;
  }
  if (c.t == T_FARR) {
    i64 k = lm_numi(i);
    LM_CHECK_IDX(k, c.u.fa->len);
    c.u.fa->d[k] = lm_numf(x);
    return x;
  }
  if (c.t == T_BARR) {
    i64 k = lm_numi(i);
    LM_CHECK_IDX(k, c.u.ba->len);
    c.u.ba->d[k] = (unsigned char)(x.t == T_BOOL ? x.u.b : (x.t == T_INT ? (x.u.i != 0) : 0));
    return x;
  }
  if (c.t == T_IMAP) { lm_imap_set(c.u.im, lm_numi(i), lm_numi(x)); return Vint(lm_numi(x)); }
  if (c.t == T_ARR) {
    i64 k = lm_numi(i);
    LM_CHECK_IDX(k, c.u.a->len);
    c.u.a->items[k] = x;
    return x;
  }
  if (c.t == T_MAP) { lm_map_set(c.u.m, i, x); return x; }
  lm_fatal("该类型不支持下标赋值");
  return Vvoid();
}

/* typed slots 用：已知元素类型的数组按原生标量读写 */
static inline i64 lm_geti(lm_val c, i64 k) {
  if (c.t == T_IARR) return lm_iarr_get(c.u.ia, k);
  if (c.t == T_BARR) return (i64)lm_barr_get(c.u.ba, k);
  if (c.t == T_FARR) return (i64)lm_farr_get(c.u.fa, k);
  if (c.t == T_ARR) {
    LM_CHECK_IDX(k, c.u.a->len);
    lm_val v = c.u.a->items[k];
    if (v.t == T_INT) return v.u.i;
    if (v.t == T_FLOAT) return (i64)v.u.f;
    lm_fatal("期望整数");
  }
  return lm_numi(lm_idx_get(c, Vint(k)));
}
static inline double lm_getf(lm_val c, i64 k) {
  if (c.t == T_ARR) {
    LM_CHECK_IDX(k, c.u.a->len);
    return lm_numf(c.u.a->items[k]);
  }
  return lm_numf(lm_idx_get(c, Vint(k)));
}
static inline void lm_seti(lm_val c, i64 k, i64 x) {
  if (c.t == T_BARR) { lm_barr_set(c.u.ba, k, (int)x); return; }
  if (c.t != T_ARR) { lm_idx_set(c, Vint(k), Vint(x)); return; }
  LM_CHECK_IDX(k, c.u.a->len);
  c.u.a->items[k] = Vint(x);
}
static inline void lm_setf(lm_val c, i64 k, double x) {
  if (c.t != T_ARR) { lm_idx_set(c, Vint(k), Vfloat(x)); return; }
  LM_CHECK_IDX(k, c.u.a->len);
  c.u.a->items[k] = Vfloat(x);
}


/* ---------- 内建 ---------- */
static lm_val lm_len_bi(lm_val v) { return lm_len(v); }

static lm_val lm_substr(lm_val s, lm_val a, lm_val b) {
  if (s.t != T_STR) lm_fatal("substr 第一个参数必须是 string");
  i64 lo = lm_numi(a), hi = lm_numi(b);
  if (lo < 0) lo = 0;
  if (hi > s.u.s->len) hi = s.u.s->len;
  if (lo >= hi) return Vstrn("", 0);
  return Vstrn(s.u.s->data + lo, hi - lo);
}
static lm_val lm_find(lm_val h, lm_val n) {
  if (h.t != T_STR || n.t != T_STR) lm_fatal("find 需要两个 string");
  if (n.u.s->len == 0) return Vint(0);
  for (i64 i = 0; i + n.u.s->len <= h.u.s->len; i++) {
    if (memcmp(h.u.s->data + i, n.u.s->data, (size_t)n.u.s->len) == 0) return Vint(i);
  }
  return Vint(-1);
}
static lm_val lm_char_at(lm_val s, lm_val i) {
  if (s.t != T_STR) lm_fatal("char_at 第一个参数必须是 string");
  i64 k = lm_numi(i);
  if (k < 0 || k >= s.u.s->len) lm_fatal_i("char_at 越界，下标", k);
  return Vint((unsigned char)s.u.s->data[k]);
}
static lm_val lm_ord(lm_val s) {
  if (s.t != T_STR) lm_fatal("ord 需要 string");
  if (s.u.s->len == 0) lm_fatal("ord(\"\") 非法");
  return Vint((unsigned char)s.u.s->data[0]);
}
static lm_val lm_chr(lm_val i) {
  char c = (char)(lm_numi(i) & 0xff);
  return Vstrn(&c, 1);
}
static lm_val lm_parse_int(lm_val s) {
  if (s.t != T_STR) lm_fatal("parse_int 需要 string");
  char buf[64];
  i64 n = s.u.s->len < 63 ? s.u.s->len : 63;
  memcpy(buf, s.u.s->data, (size_t)n);
  buf[n] = 0;
  return Vint(strtoll(buf, NULL, 10));
}
static lm_val lm_parse_float(lm_val s) {
  char buf[64];
  if (s.t != T_STR) lm_fatal("parse_float 需要 string");
  i64 n = s.u.s->len < 63 ? s.u.s->len : 63;
  memcpy(buf, s.u.s->data, (size_t)n);
  buf[n] = 0;
  return Vfloat(strtod(buf, NULL));
}
static lm_val lm_error(lm_val s) {
  lm_val t = lm_to_string(s);
  fflush(stdout);
  fprintf(stderr, "lumen runtime error: %.*s\n", (int)t.u.s->len, t.u.s->data);
  exit(1);
  return Vvoid();
}

/* ---------- 可恢复错误：一个字符串槽 ----------
   error() 是"立即死"，这三个是"记下来继续走"。
   槽必须是全局唯一的：多编译单元时 set_error 在一个 .o 里写、last_error 在另一个
   .o 里读，如果槽是 static 就各写各的，语义就断了。所以这里故意用非 static 定义，
   由 split_rt() 切成头里的 extern 声明 + rt.c 里的唯一实例。 */
static char lm_errbuf[256];
/* 上次非致命 I/O 失败的原因码（与错误槽配套，口径见 docs/std.md §2.7）：
   0 无错误；2 ENOENT 不存在；13 EACCES 权限不足；21 EISDIR 是目录；1 其他失败。
   非 static 全局沿用 lm_errbuf 的 split 口径：头里 extern，rt.c 里唯一实例。 */
static int lm_io_err_code;
static inline int lm_fs_classify(int errn) {
  switch (errn) {
    case ENOENT: return 2;
    case EACCES: return 13;
    case EISDIR: return 21;
    case 0: return 0;
    default: return 1;
  }
}
static inline lm_val lm_set_error(lm_val s) {
  lm_val t = lm_to_string(s);
  size_t n = t.u.s->len < 255 ? (size_t)t.u.s->len : 255;
  memcpy(lm_errbuf, t.u.s->data, n);
  lm_errbuf[n] = 0;
  return Vvoid();
}
static inline lm_val lm_last_error(void) { return Vstr(lm_errbuf); }
static inline lm_val lm_clear_error(void) { lm_errbuf[0] = 0; lm_io_err_code = 0; return Vvoid(); }
static inline lm_val lm_has_error(void) { return Vint(lm_errbuf[0] != 0); }
static inline lm_val lm_io_error_code(void) { return Vint(lm_io_err_code); }

static char* read_entire(const char* path, i64* outlen) {
  struct stat st;
  if (stat(path, &st) != 0) return NULL;
  if (S_ISDIR(st.st_mode)) { errno = EISDIR; return NULL; }
  FILE* f = fopen(path, "rb");
  if (!f) return NULL;
  long sz = (long)st.st_size;
  if (sz < 0) { fclose(f); return NULL; }
  char* buf = (char*)malloc((size_t)sz + 1);
  if (!buf) { fclose(f); return NULL; }
  size_t got = fread(buf, 1, (size_t)sz, f);
  fclose(f);
  buf[got] = 0;
  *outlen = (i64)got;
  return buf;
}
static lm_val lm_read_file(lm_val p) {
  lm_val ps = lm_to_string(p);
  char* path = (char*)malloc((size_t)ps.u.s->len + 1);
  memcpy(path, ps.u.s->data, (size_t)ps.u.s->len);
  path[ps.u.s->len] = 0;
  i64 n = 0;
  char* d = read_entire(path, &n);
  if (!d) { char b[512]; snprintf(b,sizeof b,"read_file 失败: %s", path); free(path); lm_fatal(b); }
  lm_val v = Vstrn(d, n);
  free(d); free(path);
  return v;
}
static lm_val lm_write_file(lm_val p, lm_val d) {
  lm_val ps = lm_to_string(p);
  char* path = (char*)malloc((size_t)ps.u.s->len + 1);
  memcpy(path, ps.u.s->data, (size_t)ps.u.s->len);
  path[ps.u.s->len] = 0;
  lm_val ds = lm_to_string(d);
  FILE* f = fopen(path, "wb");
  if (!f) { char b[512]; snprintf(b,sizeof b,"write_file 失败: %s", path); free(path); lm_fatal(b); }
  fwrite(ds.u.s->data, 1, (size_t)ds.u.s->len, f);
  fclose(f);
  free(path);
  return Vvoid();
}

/* 非致命文件内建：失败不退出，把 "tag: path: 原因" 写进错误槽。 */
static inline void lm_fs_set_error(const char* tag, const char* path, int errn) {
  char b[512];
  snprintf(b, sizeof b, "%s: %s: %s", tag, path, strerror(errn));
  lm_set_error(Vstrn(b, (i64)strlen(b)));
  lm_io_err_code = lm_fs_classify(errn);
}
static inline lm_val lm_read_file_ok(lm_val p) {
  lm_val ps = lm_to_string(p);
  char* path = (char*)malloc((size_t)ps.u.s->len + 1);
  memcpy(path, ps.u.s->data, (size_t)ps.u.s->len);
  path[ps.u.s->len] = 0;
  errno = 0;
  i64 n = 0;
  char* d = read_entire(path, &n);
  if (!d) {
    lm_fs_set_error("read_file_ok", path, errno);
    free(path);
    return Vstrn("", 0);
  }
  lm_io_err_code = 0;
  lm_val v = Vstrn(d, n);
  free(d); free(path);
  return v;
}
static inline lm_val lm_write_file_ok(lm_val p, lm_val d) {
  lm_val ps = lm_to_string(p);
  char* path = (char*)malloc((size_t)ps.u.s->len + 1);
  memcpy(path, ps.u.s->data, (size_t)ps.u.s->len);
  path[ps.u.s->len] = 0;
  lm_val ds = lm_to_string(d);
  errno = 0;
  FILE* f = fopen(path, "wb");
  if (!f) {
    lm_fs_set_error("write_file_ok", path, errno);
    free(path);
    return Vbool(0);
  }
  fwrite(ds.u.s->data, 1, (size_t)ds.u.s->len, f);
  fclose(f);
  lm_io_err_code = 0;
  free(path);
  return Vbool(1);
}
static inline lm_val lm_file_exists(lm_val p) {
  lm_val ps = lm_to_string(p);
  char* path = (char*)malloc((size_t)ps.u.s->len + 1);
  memcpy(path, ps.u.s->data, (size_t)ps.u.s->len);
  path[ps.u.s->len] = 0;
  struct stat st;
  int ok = stat(path, &st) == 0;
  free(path);
  return Vbool(ok);
}
static lm_val lm_run(lm_val c) {
  lm_val cs = lm_to_string(c);
  char* cmd = (char*)malloc((size_t)cs.u.s->len + 1);
  memcpy(cmd, cs.u.s->data, (size_t)cs.u.s->len);
  cmd[cs.u.s->len] = 0;
  int rc = system(cmd);
  free(cmd);
#ifdef _WIN32
  return Vint(rc);
#else
  if (rc == -1) return Vint(-1);
  return Vint((rc >> 8) & 0xff);
#endif
}
static lm_val lm_exec(lm_val c) {
  lm_val cs = lm_to_string(c);
  char* cmd = (char*)malloc((size_t)cs.u.s->len + 1);
  memcpy(cmd, cs.u.s->data, (size_t)cs.u.s->len);
  cmd[cs.u.s->len] = 0;
  FILE* p = popen(cmd, "r");
  free(cmd);
  if (!p) lm_fatal("exec 失败");
  lm_sb b; sb_init(&b);
  char tmp[4096];
  size_t got;
  while ((got = fread(tmp, 1, sizeof tmp, p)) > 0) sb_addn(&b, tmp, (i64)got);
  pclose(p);
  return sb_take(&b);
}

static int lm_argc = 0;
static char** lm_argv = NULL;
static void lm_set_args(int n, char** v) { lm_argc = n; lm_argv = v; }
static lm_val lm_get_args(void) {
  lm_arr* a = lm_arr_new(lm_argc > 0 ? lm_argc : 1);
  for (int i = 0; i < lm_argc; i++) lm_arr_push(a, Vstr(lm_argv[i]));
  return lm_Varr(a);
}
static lm_val lm_env(lm_val k) {
  lm_val ks = lm_to_string(k);
  char* key = (char*)malloc((size_t)ks.u.s->len + 1);
  memcpy(key, ks.u.s->data, (size_t)ks.u.s->len);
  key[ks.u.s->len] = 0;
  char* val = getenv(key);
  free(key);
  return val ? Vstr(val) : Vstrn("", 0);
}
static lm_val lm_exit(lm_val c) {
  fflush(stdout);
  exit((int)(lm_numi(c) & 0xff));
  return Vvoid();
}
static lm_val lm_cpu_count(void) {
#ifdef _WIN32
  SYSTEM_INFO si; GetSystemInfo(&si);
  return Vint((i64)si.dwNumberOfProcessors);
#else
  long n = sysconf(_SC_NPROCESSORS_ONLN);
  return Vint(n > 0 ? (i64)n : 1);
#endif
}
static lm_val lm_time_ms(void) {
#ifdef _WIN32
  FILETIME ft;
  GetSystemTimeAsFileTime(&ft);
  i64 ft100 = (i64)ft.dwHighDateTime << 32 | (i64)ft.dwLowDateTime;
  /* FILETIME 自 1601-01-01 起以 100 ns 为单位；Unix 纪元偏移 11644473600 秒 */
  i64 epoch100 = (i64)11644473600 * 10000000LL;
  return Vint((ft100 - epoch100) / 10000);
#else
  struct timespec ts;
  clock_gettime(CLOCK_REALTIME, &ts);
  return Vint((i64)ts.tv_sec * 1000 + (i64)ts.tv_nsec / 1000000);
#endif
}

/* ---------- 并发原语（pthread） ---------- */

typedef struct lm_chan {
  pthread_mutex_t m;
  pthread_cond_t not_empty, not_full;
  lm_val* buf; i64 alloc; i64 head; i64 len; i64 cap; int closed; lm_val zero;
} lm_chan;

typedef struct lm_future {
  pthread_t th; int joined; lm_val v;
} lm_future;

typedef struct lm_shared {
  pthread_mutex_t m; lm_val v;
} lm_shared;

static lm_val lm_chan_new(i64 cap, lm_val zero) {
  lm_chan* c = (lm_chan*)calloc(1, sizeof(lm_chan));
  pthread_mutex_init(&c->m, NULL);
  pthread_cond_init(&c->not_empty, NULL);
  pthread_cond_init(&c->not_full, NULL);
  c->cap = cap; c->zero = zero; c->closed = 0;
  if (cap > 0) { c->alloc = cap; c->buf = (lm_val*)calloc((size_t)cap, sizeof(lm_val)); }
  else { c->alloc = 0; c->buf = NULL; }
  lm_val v; memset(&v, 0, sizeof v); v.t = T_CHAN; v.u.p = c; return v;
}

/* 无界通道扩容时把环形顺序拉直，避免取模 */
static void lm_chan_grow(lm_chan* c, i64 need) {
  i64 na = c->alloc == 0 ? 8 : c->alloc;
  while (na < need) na *= 2;
  lm_val* nb = (lm_val*)calloc((size_t)na, sizeof(lm_val));
  for (i64 i = 0; i < c->len; i++) nb[i] = c->buf[(c->head + i) % c->alloc];
  free(c->buf);
  c->buf = nb; c->alloc = na; c->head = 0;
}

static lm_val lm_chan_send(lm_val ch, lm_val v) {
  if (ch.t != T_CHAN) lm_fatal("send 需要 chan");
  lm_chan* c = (lm_chan*)ch.u.p;
  pthread_mutex_lock(&c->m);
  if (c->closed) { pthread_mutex_unlock(&c->m); lm_fatal("向已关闭的 chan 发送"); }
  if (c->cap > 0) {
    /* 有界：满了等空位。注意关闭时要能醒过来 */
    while (c->len >= c->cap) pthread_cond_wait(&c->not_full, &c->m);
    if (c->closed) { pthread_mutex_unlock(&c->m); lm_fatal("向已关闭的 chan 发送"); }
    if (c->len >= c->alloc) lm_chan_grow(c, c->len + 1);
  } else if (c->len >= c->alloc) {
    lm_chan_grow(c, c->len + 1);
  }
  c->buf[(c->head + c->len) % c->alloc] = lm_clone(v);
  c->len++;
  pthread_cond_signal(&c->not_empty);
  pthread_mutex_unlock(&c->m);
  return Vvoid();
}

static lm_val lm_chan_recv(lm_val ch) {
  if (ch.t != T_CHAN) lm_fatal("recv 需要 chan");
  lm_chan* c = (lm_chan*)ch.u.p;
  pthread_mutex_lock(&c->m);
  while (c->len == 0 && !c->closed) pthread_cond_wait(&c->not_empty, &c->m);
  lm_val v;
  if (c->len == 0) { v = c->zero; }
  else {
    v = c->buf[c->head];
    c->head = (c->head + 1) % c->alloc;
    c->len--;
    pthread_cond_signal(&c->not_full);
  }
  pthread_mutex_unlock(&c->m);
  return v;
}

static lm_val lm_chan_close(lm_val ch) {
  if (ch.t != T_CHAN) lm_fatal("close 需要 chan");
  lm_chan* c = (lm_chan*)ch.u.p;
  pthread_mutex_lock(&c->m);
  c->closed = 1;
  pthread_cond_broadcast(&c->not_empty);
  pthread_cond_broadcast(&c->not_full);
  pthread_mutex_unlock(&c->m);
  return Vvoid();
}

static lm_val lm_chan_is_closed(lm_val ch) {
  if (ch.t != T_CHAN) lm_fatal("is_closed 需要 chan");
  lm_chan* c = (lm_chan*)ch.u.p;
  pthread_mutex_lock(&c->m);
  int r = c->closed;
  pthread_mutex_unlock(&c->m);
  return Vbool(r);
}

static lm_val lm_chan_len(lm_val ch) {
  if (ch.t != T_CHAN) lm_fatal("len 需要 chan");
  lm_chan* c = (lm_chan*)ch.u.p;
  pthread_mutex_lock(&c->m);
  i64 n = c->len;
  pthread_mutex_unlock(&c->m);
  return Vint(n);
}

/* spawn：实参在调用线程深拷贝进堆，再交给新线程，避免复合字面量过期 */
typedef struct lm_job {
  lm_val (*fn)(lm_val*);
  i64 n;
  lm_val* a;
  struct lm_future* fut;
} lm_job;

static void* lm_job_main(void* p) {
  lm_job* j = (lm_job*)p;
  lm_val r = j->fn(j->a);
  j->fut->v = r;
  return NULL;
}

static lm_val lm_spawn(lm_val (*fn)(lm_val*), i64 n, lm_val* a) {
  lm_future* f = (lm_future*)calloc(1, sizeof(lm_future));
  f->joined = 0; f->v = Vvoid();
  lm_job* j = (lm_job*)calloc(1, sizeof(lm_job));
  j->fn = fn; j->n = n; j->fut = f;
  j->a = (lm_val*)calloc((size_t)(n > 0 ? n : 1), sizeof(lm_val));
  for (i64 i = 0; i < n; i++) j->a[i] = lm_clone(a[i]);
  if (pthread_create(&f->th, NULL, lm_job_main, j) != 0) lm_fatal("spawn 创建线程失败");
  lm_val v; memset(&v, 0, sizeof v); v.t = T_FUTURE; v.u.p = f; return v;
}

static lm_val lm_future_get(lm_val fv) {
  if (fv.t != T_FUTURE) lm_fatal("get 需要 future");
  lm_future* f = (lm_future*)fv.u.p;
  if (!f->joined) {
    pthread_join(f->th, NULL);
    f->joined = 1;
  }
  return f->v;
}


static lm_val lm_shared_new(lm_val v) {
  lm_shared* s = (lm_shared*)calloc(1, sizeof(lm_shared));
  pthread_mutex_init(&s->m, NULL);
  s->v = v;
  lm_val r; memset(&r, 0, sizeof r); r.t = T_SHARED; r.u.p = s; return r;
}
static lm_val lm_shared_load(lm_val sv) {
  if (sv.t != T_SHARED) lm_fatal("load 需要 shared");
  lm_shared* s = (lm_shared*)sv.u.p;
  pthread_mutex_lock(&s->m);
  lm_val v = s->v;
  pthread_mutex_unlock(&s->m);
  return v;
}
static lm_val lm_shared_store(lm_val sv, lm_val v) {
  if (sv.t != T_SHARED) lm_fatal("store 需要 shared");
  lm_shared* s = (lm_shared*)sv.u.p;
  pthread_mutex_lock(&s->m);
  s->v = v;
  pthread_mutex_unlock(&s->m);
  return Vvoid();
}
static lm_val lm_shared_fetch_add(lm_val sv, lm_val d) {
  if (sv.t != T_SHARED) lm_fatal("fetch_add 需要 shared");
  lm_shared* s = (lm_shared*)sv.u.p;
  pthread_mutex_lock(&s->m);
  if (s->v.t != T_INT) { pthread_mutex_unlock(&s->m); lm_fatal("fetch_add 仅支持 shared[int]"); }
  i64 old = s->v.u.i;
  s->v = Vint(old + lm_numi(d));
  pthread_mutex_unlock(&s->m);
  return Vint(old);
}
static lm_val lm_shared_cas(lm_val sv, lm_val o, lm_val n) {
  if (sv.t != T_SHARED) lm_fatal("compare_exchange 需要 shared");
  lm_shared* s = (lm_shared*)sv.u.p;
  pthread_mutex_lock(&s->m);
  int same = 0;
  if (s->v.t == T_INT && o.t == T_INT) same = (s->v.u.i == o.u.i);
  else if (s->v.t == T_BOOL && o.t == T_BOOL) same = (s->v.u.b == o.u.b);
  if (same) s->v = n;
  pthread_mutex_unlock(&s->m);
  return Vbool(same);
}


/* ---------- parfor：按核心数把区间切块，每块一个线程 ---------- */

typedef struct { i64 lo, hi, step, tid, nth; } lm_pf_hdr;

static i64 lm_parfor_threads(void) {
  const char* e = getenv("LUMEN_THREADS");
  if (e && *e) {
    i64 v = atoll(e);
    if (v > 0) return v;
  }
  return lm_numi(lm_cpu_count());
}

/* fn 的签名与 pthread 启动例程一致（void* (*)(void*)），可直接当线程函数用 */
static lm_val lm_parfor(void* (*fn)(void*), void* ctx, i64 ctx_size, i64 nthreads) {
  lm_pf_hdr* h = (lm_pf_hdr*)ctx;
  if (h->step == 0) lm_fatal("parfor 的步长不能为 0");
  i64 span = (h->hi - h->lo) / h->step + 1;
  if (span <= 0) return Vvoid();
  if (nthreads < 1) nthreads = 1;
  if (nthreads > span) nthreads = span;

  char** cps = (char**)calloc((size_t)nthreads, sizeof(char*));
  pthread_t* th = (pthread_t*)calloc((size_t)nthreads, sizeof(pthread_t));
  /* 每个线程拿一份独立的上下文副本，tid/nth 各自不同 —— 默认隔离 */
  for (i64 k = 0; k < nthreads; k++) {
    char* c = (char*)malloc((size_t)ctx_size);
    memcpy(c, ctx, (size_t)ctx_size);
    ((lm_pf_hdr*)c)->tid = k;
    ((lm_pf_hdr*)c)->nth = nthreads;
    cps[k] = c;
  }
  (void)fn(cps[0]);
  for (i64 k = 1; k < nthreads; k++) {
    if (pthread_create(&th[k], NULL, fn, cps[k]) != 0) lm_fatal("parfor 创建线程失败");
  }
  for (i64 k = 1; k < nthreads; k++) pthread_join(th[k], NULL);
  for (i64 k = 0; k < nthreads; k++) free(cps[k]);
  free(cps);
  free(th);
  return Vvoid();
}

/* ---------- end lumen runtime ---------- */
"##;
// ======================================================================
// RT 拆分：把运行时切成「头文件」与「瘦 .o」两半，供多编译单元使用。
//
// 为什么要拆：单文件编译时 RT 全文内联进产物，一个 TU 一份，没问题；
// 一旦每个模块各产一个 .o，RT 就会在每个 .o 里重复定义，链接期必然
// multiple definition。
//
// 拆法上有过一次实测（见 docs/ROADMAP.md P2）：
//   A 方案「重 .o + 瘦头」——非 inline 的 static 函数搬到 rt.c 里做成外部
//     链接，头文件只留原型。结果 matmul 慢 90%：`lm_farr_getf/setf` 这类
//     热点在双循环里被调用，跨 TU 后编译器无法内联。
//   B 方案「胖头 + 瘦 .o」——所有函数都作为 static inline 留在头文件（每个
//     TU 各复制一份，static 因此不冲突），rt.c 只放全局变量的定义。实测
//     fib 1.001×、arr 0.982×、matmul 0.973×（对单 TU），性能无损。
//
// 这里实现的是 B 方案。代价是每个模块多解析约 1600 行头文件、目标文件变大；
// 换来的是热点内联和零链接冲突。
// ======================================================================

/// 拆分结果。
pub struct RtSplit {
    /// 头文件全文：宏、类型、全部 `static inline` 函数、全局变量的 extern 声明。
    pub header: String,
    /// 瘦实现单元：只 include 头文件并定义全局变量。
    pub body: String,
}

/// 判断一行是否是函数定义的首行（排除 if/while/return 这类控制语句）。
fn is_func_head(s: &str) -> bool {
    let s = s.trim();
    if s.is_empty() || s.starts_with('#') || s.starts_with("/*") || s.starts_with('*') {
        return false;
    }
    let Some(paren) = s.find('(') else { return false };
    let head = &s[..paren];
    // 至少要有"类型 + 名字"两段
    let parts: Vec<&str> = head.split_whitespace().collect();
    if parts.len() < 2 {
        return false;
    }
    matches!(
        parts[0],
        "if" | "while" | "for" | "return" | "else" | "switch" | "do" | "sizeof" | "case"
    ) == false
}

/// 把 `RT` 切成头文件与瘦实现。
pub fn split_rt() -> RtSplit {
    let lines: Vec<&str> = RT.lines().collect();
    let mut header: Vec<String> = vec![
        "/* lumen runtime header —— 由 rt.rs 自动切分，请勿手改 */".into(),
        "#ifndef LUMEN_RT_H".into(),
        "#define LUMEN_RT_H".into(),
    ];
    let mut body: Vec<String> = vec![
        "#include \"lm_rt.h\"".into(),
    ];

    let mut i = 0usize;
    while i < lines.len() {
        let s = lines[i].trim();
        // 段首标记注释
        if s.starts_with("/* ---------- lumen runtime") || s.starts_with("/* ---------- end lumen runtime") {
            i += 1;
            continue;
        }
        if s.is_empty() {
            i += 1;
            continue;
        }
        // 块注释
        if s.starts_with("/*") {
            let mut j = i;
            while j < lines.len() && !lines[j].contains("*/") {
                j += 1;
            }
            i = j + 1;
            continue;
        }
        // 预处理块（含 #if 的整段：把里面的函数也改成 static inline）
        if s.starts_with('#') {
            let mut j = i;
            if s.starts_with("#if") {
                let mut depth = 0i32;
                while j < lines.len() {
                    let t = lines[j].trim();
                    if t.starts_with("#if") {
                        depth += 1;
                    } else if t.starts_with("#endif") {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    j += 1;
                }
            } else {
                while j < lines.len() && lines[j].trim_end().ends_with('\\') {
                    j += 1;
                }
            }
            for k in i..=j.min(lines.len() - 1) {
                let line = lines[k];
                if is_func_head(line) && !line.contains(';') {
                    // `static void* lm_ffi_open(...) {` → 加 inline
                    if line.trim_start().starts_with("static ") && !line.contains("static inline") {
                        let trimmed = line.trim_start().replacen("static ", "static inline ", 1);
                        header.push(trimmed);
                        continue;
                    }
                }
                header.push(line.to_string());
            }
            header.push(String::new());
            i = j + 1;
            continue;
        }
        // 类型定义（typedef / struct / enum）
        if s.starts_with("typedef") || s.starts_with("struct ") || s.starts_with("enum") {
            let mut j = i;
            let mut depth = 0i32;
            while j < lines.len() {
                depth += lines[j].matches('{').count() as i32;
                depth -= lines[j].matches('}').count() as i32;
                if depth <= 0 && lines[j].contains(';') {
                    break;
                }
                j += 1;
            }
            for k in i..=j.min(lines.len() - 1) {
                header.push(lines[k].to_string());
            }
            header.push(String::new());
            i = j + 1;
            continue;
        }
        // 函数定义：配平花括号
        if is_func_head(s) {
            let mut j = i;
            while j < lines.len() && !lines[j].contains('{') {
                j += 1;
            }
            let mut depth = 0i32;
            while j < lines.len() {
                depth += lines[j].matches('{').count() as i32;
                depth -= lines[j].matches('}').count() as i32;
                if depth <= 0 {
                    break;
                }
                j += 1;
            }
            for k in i..=j.min(lines.len() - 1) {
                let mut line = lines[k].to_string();
                if k == i && line.trim_start().starts_with("static ") && !line.contains("static inline") {
                    line = line.trim_start().replacen("static ", "static inline ", 1);
                }
                header.push(line);
            }
            header.push(String::new());
            i = j + 1;
            continue;
        }
        // 全局变量：头里给 extern，实现里给定义
        if s.starts_with("static ") {
            let mut j = i;
            while j < lines.len() && !lines[j].trim_end().ends_with(';') {
                j += 1;
            }
            let text = lines[i..=j.min(lines.len() - 1)].join("\n");
            let text = text.trim_start().replacen("static ", "", 1);
            let decl = match text.split('=').next() {
                Some(d) => d.trim().trim_end_matches(';').trim().to_string(),
                None => text.clone(),
            };
            header.push(format!("extern {};", decl));
            body.push(text);
            i = j + 1;
            continue;
        }
        // 其余（不该出现）：原样放头
        header.push(lines[i].to_string());
        i += 1;
    }

    header.push(String::new());
    header.push("#endif".into());
    RtSplit {
        header: header.join("\n"),
        body: body.join("\n"),
    }
}
