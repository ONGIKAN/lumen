/* 由 lumen build 生成 —— 请勿手改 */
/* ---------- lumen runtime (generated, do not edit) ---------- */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <math.h>
#include <pthread.h>

#ifdef _WIN32
#include <windows.h>
#else
#include <unistd.h>
#include <dlfcn.h>
#endif

typedef long long i64;

typedef struct lm_val lm_val;
typedef struct lm_str lm_str;
typedef struct lm_arr lm_arr;
typedef struct lm_iarr lm_iarr;
typedef struct lm_farr lm_farr;
typedef struct lm_map lm_map;
typedef struct lm_st  lm_st;

struct lm_val {
  int t;
  union { i64 i; double f; int b; lm_str* s; lm_arr* a; lm_map* m; lm_st* st; void* p;
          lm_iarr* ia; lm_farr* fa; } u;
};
struct lm_str { i64 len; char* data; };
struct lm_arr { i64 len, cap; lm_val* items; };
/* 原生元素数组：元素 8 字节，不装箱 */
struct lm_iarr { i64 len, cap; i64* d; };
struct lm_farr { i64 len, cap; double* d; };
struct lm_map { i64 n, cap; lm_val* keys; lm_val* vals; lm_val zero; i64* idx; i64 icap; };
struct lm_st  { const char* name; int n; const char** fnames; lm_val* f; };

enum { T_VOID=0, T_INT, T_FLOAT, T_BOOL, T_STR, T_ARR, T_MAP, T_ST, T_PTR, T_CHAN, T_FUTURE, T_SHARED, T_IARR, T_FARR };

static void lm_fatal(const char* msg) {
  fflush(stdout);
  fprintf(stderr, "lumen runtime error: %s\n", msg);
  exit(1);
}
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
      sb_adds(b, v.u.st->name);
      sb_adds(b, " {");
      for (int i = 0; i < v.u.st->n; i++) {
        if (i) sb_adds(b, ", ");
        sb_adds(b, v.u.st->fnames[i]);
        sb_adds(b, " = ");
        sb_val(b, v.u.st->f[i]);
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
    case T_ST: {
      if (a.u.st == b.u.st) return 1;
      if (a.u.st->n != b.u.st->n) return 0;
      for (int i = 0; i < a.u.st->n; i++) if (!lm_eqv(a.u.st->f[i], b.u.st->f[i])) return 0;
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
  a->cap = cap > 0 ? cap : 8;
  a->d = (i64*)malloc(sizeof(i64) * (size_t)a->cap);
  return a;
}
static inline lm_val lm_Viarr(lm_iarr* a) {
  lm_val v; memset(&v,0,sizeof v); v.t=T_IARR; v.u.ia=a; return v;
}
static inline void lm_iarr_push(lm_iarr* a, i64 v) {
  if (a->len == a->cap) {
    a->cap *= 2;
    a->d = (i64*)realloc(a->d, sizeof(i64) * (size_t)a->cap);
  }
  a->d[a->len++] = v;
}
static inline i64 lm_iarr_get(lm_iarr* a, i64 i) {
  if ((unsigned long long)i >= (unsigned long long)a->len) lm_fatal_i("数组越界，下标", i);
  return a->d[i];
}
static inline void lm_iarr_set(lm_iarr* a, i64 i, i64 v) {
  if ((unsigned long long)i >= (unsigned long long)a->len) lm_fatal_i("数组越界，下标", i);
  a->d[i] = v;
}
static inline i64 lm_iarr_len(lm_iarr* a) { return a->len; }

static inline lm_farr* lm_farr_new(i64 cap) {
  lm_farr* a = (lm_farr*)malloc(sizeof(lm_farr));
  a->len = 0;
  a->cap = cap > 0 ? cap : 8;
  a->d = (double*)malloc(sizeof(double) * (size_t)a->cap);
  return a;
}
static inline lm_val lm_Vfarr(lm_farr* a) {
  lm_val v; memset(&v,0,sizeof v); v.t=T_FARR; v.u.fa=a; return v;
}
static inline void lm_farr_push(lm_farr* a, double v) {
  if (a->len == a->cap) {
    a->cap *= 2;
    a->d = (double*)realloc(a->d, sizeof(double) * (size_t)a->cap);
  }
  a->d[a->len++] = v;
}
static inline double lm_farr_get(lm_farr* a, i64 i) {
  if ((unsigned long long)i >= (unsigned long long)a->len) lm_fatal_i("数组越界，下标", i);
  return a->d[i];
}
static inline void lm_farr_set(lm_farr* a, i64 i, double v) {
  if ((unsigned long long)i >= (unsigned long long)a->len) lm_fatal_i("数组越界，下标", i);
  a->d[i] = v;
}
static inline i64 lm_farr_len(lm_farr* a) { return a->len; }

static lm_val lm_push(lm_val a, lm_val v) {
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
static i64 lm_map_geti(lm_map* m, i64 k) {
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
static void lm_map_seti(lm_map* m, i64 k, i64 v) {
  lm_map_set(m, Vint(k), Vint(v));
}
static lm_val lm_map_len(lm_val v) { return Vint(v.u.m->n); }

/* ---------- 结构体 ---------- */
static lm_st* lm_st_new(const char* name, int n, const char** fnames) {
  /* 单块分配：结构体头与字段数组同一 malloc，减少一半分配次数 */
  lm_st* s = (lm_st*)malloc(sizeof(lm_st) + sizeof(lm_val) * (size_t)(n > 0 ? n : 1));
  s->name = name;
  s->n = n;
  s->fnames = fnames;
  s->f = (lm_val*)(s + 1);
  for (int i = 0; i < n; i++) s->f[i] = Vvoid();
  return s;
}
static lm_val lm_stv(lm_st* s) {
  lm_val v; memset(&v,0,sizeof v); v.t=T_ST; v.u.st=s; return v;
}
static int lm_st_find(lm_st* s, const char* fn) {
  for (int i = 0; i < s->n; i++) if (strcmp(s->fnames[i], fn) == 0) return i;
  return -1;
}
static lm_val lm_st_get(lm_val v, const char* fn) {
  if (v.t != T_ST) lm_fatal("对非结构体取字段");
  int i = lm_st_find(v.u.st, fn);
  if (i < 0) { char b[256]; snprintf(b,sizeof b,"结构体 %s 没有字段 %s", v.u.st->name, fn); lm_fatal(b); }
  return v.u.st->f[i];
}
static lm_val lm_st_set(lm_val v, const char* fn, lm_val x) {
  if (v.t != T_ST) lm_fatal("对非结构体写字段");
  int i = lm_st_find(v.u.st, fn);
  if (i < 0) { char b[256]; snprintf(b,sizeof b,"结构体 %s 没有字段 %s", v.u.st->name, fn); lm_fatal(b); }
  v.u.st->f[i] = x;
  return x;
}

/* ---------- 深拷贝（结构体值语义；数组/映射只拷句柄） ---------- */
static inline lm_val lm_clone(lm_val v) {
  /* 标量没有堆对象，直接返回（热路径上能省掉一次分支与拷贝） */
  if (v.t == T_INT || v.t == T_FLOAT || v.t == T_BOOL || v.t == T_VOID || v.t == T_PTR) return v;
  if (v.t != T_ST) return v;
  lm_st* s = v.u.st;
  lm_st* n = lm_st_new(s->name, s->n, s->fnames);
  for (int i = 0; i < s->n; i++) n->f[i] = lm_clone(s->f[i]);
  return lm_stv(n);
}

/* ---------- 长度 / 下标 ---------- */
static lm_val lm_len(lm_val v) {
  switch (v.t) {
    case T_STR: return Vint(v.u.s->len);
    case T_ARR: return Vint(v.u.a->len);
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
    if (k < 0 || k >= c.u.a->len) lm_fatal_i("数组越界，下标", k);
    return c.u.a->items[k];
  }
  if (c.t == T_MAP) return lm_map_get(c.u.m, i);
  lm_fatal("只能对 string/数组/映射取下标");
  return Vvoid();
}
static lm_val lm_idx_set(lm_val c, lm_val i, lm_val x) {
  if (c.t == T_ARR) {
    i64 k = lm_numi(i);
    if (k < 0 || k >= c.u.a->len) lm_fatal_i("数组越界，下标", k);
    c.u.a->items[k] = x;
    return x;
  }
  if (c.t == T_MAP) { lm_map_set(c.u.m, i, x); return x; }
  lm_fatal("该类型不支持下标赋值");
  return Vvoid();
}

/* typed slots 用：已知元素类型的数组按原生标量读写 */
static inline i64 lm_geti(lm_val c, i64 k) {
  if (c.t == T_ARR) {
    if (k < 0 || k >= c.u.a->len) lm_fatal_i("数组越界，下标", k);
    lm_val v = c.u.a->items[k];
    if (v.t == T_INT) return v.u.i;
    if (v.t == T_FLOAT) return (i64)v.u.f;
    lm_fatal("期望整数");
  }
  return lm_numi(lm_idx_get(c, Vint(k)));
}
static inline double lm_getf(lm_val c, i64 k) {
  if (c.t == T_ARR) {
    if (k < 0 || k >= c.u.a->len) lm_fatal_i("数组越界，下标", k);
    return lm_numf(c.u.a->items[k]);
  }
  return lm_numf(lm_idx_get(c, Vint(k)));
}
static inline void lm_seti(lm_val c, i64 k, i64 x) {
  if (c.t != T_ARR) { lm_idx_set(c, Vint(k), Vint(x)); return; }
  if (k < 0 || k >= c.u.a->len) lm_fatal_i("数组越界，下标", k);
  c.u.a->items[k] = Vint(x);
}
static inline void lm_setf(lm_val c, i64 k, double x) {
  if (c.t != T_ARR) { lm_idx_set(c, Vint(k), Vfloat(x)); return; }
  if (k < 0 || k >= c.u.a->len) lm_fatal_i("数组越界，下标", k);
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

static char* read_entire(const char* path, i64* outlen) {
  FILE* f = fopen(path, "rb");
  if (!f) return NULL;
  fseek(f, 0, SEEK_END);
  long sz = ftell(f);
  if (sz < 0) sz = 0;
  fseek(f, 0, SEEK_SET);
  char* buf = (char*)malloc((size_t)sz + 1);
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

/* fn 的签名与 pthread 启动例程一致，可直接当线程函数用 */
static lm_val lm_parfor(void (*fn)(void*), void* ctx, i64 ctx_size, i64 nthreads) {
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
  fn(cps[0]);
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


static lm_val lm_fn_main(lm_val* a);

  static lm_val lm_fn_main(lm_val* a) {
    i64 v1_n = 2000000LL;
    lm_val t1;
    t1 = lm_Viarr(lm_iarr_new(0));
    lm_val v2_a = lm_clone(t1);
    i64 v3_i = 0LL;
    for (;;) {
      if (!(((v3_i) < (v1_n)))) break;
      lm_val t2;
      t2 = (lm_iarr_push((v2_a).u.ia, lm_imod((v3_i), (97LL))), Vvoid());
      (void)t2;
      v3_i = ((v3_i) + (1LL));
    }
    i64 v4_s = 0LL;
    v3_i = 0LL;
    for (;;) {
      if (!(((v3_i) < (v1_n)))) break;
      v4_s = ((v4_s) + (lm_iarr_get((v2_a).u.ia, v3_i)));
      v3_i = ((v3_i) + (1LL));
    }
    lm_val t3;
    t3 = lm_print(1, (lm_val[]){ Vint(v4_s) });
    (void)t3;
    return lm_clone(Vint(0LL));
    return Vvoid();
  }
int main(int argc, char** argv) {
  lm_set_args(argc > 0 ? argc - 1 : 0, argv + 1);
  lm_val r = lm_fn_main(NULL);
  fflush(stdout);
  i64 code = (r.t == T_INT) ? r.u.i : 0;
  return (int)(code & 0xff);
}
