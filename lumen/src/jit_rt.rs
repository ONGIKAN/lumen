//! JIT 侧的容器运行时。
//!
//! JIT 生成的机器码**直接**按这里的 `repr(C)` 布局读写数组/映射（不经过任何
//! 解释器数据结构），思路和编译版 `rt.c` 的 `lm_iarr` / `lm_imap` 一致：
//! 头里放 `len`/`cap`/`d`，索引访问内联成三五条指令，只有扩容与哈希这类
//! 有分支的操作才回调到这里。
//!
//! 所有函数都是 `extern "C"`，由 `jit.rs::build` 注册进 `JITModule`。

use std::alloc::{alloc, dealloc, Layout};
use std::sync::atomic::{AtomicU64, Ordering};

/// env 缓冲区生命周期统计（S3c2 / S24）。
///
/// 口径：`alloc` = env 创建次数，`free` = 证明可释放后归还的次数，`live` = 当前
/// 仍存活的 env 数（alloc - free 的实时游标），`bytes` = 累计分配的 env 字节数。
/// 进程正常退出时（`lumen run` 主流程返回后）由 `env_stats_report()` 向 stderr 打印
/// 一行 `env: alloc=N free=M live=L bytes=A`。
///
/// 性能纪律：开关只在 env 创建 / 释放这两个点读取一次；关闭时不进入主要表达式
/// 求值热路径，也不新增任何运行期指令。
static ENV_ALLOC: AtomicU64 = AtomicU64::new(0);
static ENV_FREE: AtomicU64 = AtomicU64::new(0);
static ENV_LIVE: AtomicU64 = AtomicU64::new(0);
static ENV_BYTES: AtomicU64 = AtomicU64::new(0);

/// env 头部：指针前 16 字节存放负载长度。分配器把负载起始地址交给闭包
/// 隐藏首参，释放时回退 16 字节还原布局；避免用全局槽位记长度导致连续分配互相覆盖。
#[repr(C)]
struct JEnv {
    len: i64,
    _pad: i64,
}

/// 进程级开关：`LUMEN_JIT_ENV_STATS=1` 时退出打印统计行。默认关闭。
fn env_stats_on() -> bool {
    std::env::var("LUMEN_JIT_ENV_STATS").ok().as_deref() == Some("1")
}

/// 进程退出前调用：开关开启时向 stderr 打印一行 env 统计；关闭时不产生任何输出。
pub fn env_stats_report() {
    if !env_stats_on() {
        return;
    }
    let alloc = ENV_ALLOC.load(Ordering::Relaxed);
    let free = ENV_FREE.load(Ordering::Relaxed);
    let live = ENV_LIVE.load(Ordering::Relaxed);
    let bytes = ENV_BYTES.load(Ordering::Relaxed);
    eprintln!("env: alloc={} free={} live={} bytes={}", alloc, free, live, bytes);
}

const ENV_HDR: usize = 16;

/// 释放 env 缓冲区（仅在调用点能证明该 env 不再被使用时调用）。
/// 双簿记：归还计数 + 按头部记录的长度还原布局。
extern "C" fn jit_env_free(payload: *mut u8) {
    if payload.is_null() {
        return;
    }
    let header = payload.wrapping_sub(ENV_HDR) as *mut JEnv;
    let len = unsafe { (*header).len };
    let layout = Layout::from_size_align(ENV_HDR + len.max(1) as usize, 16).expect("env layout");
    unsafe {
        dealloc(header as *mut u8, layout);
    }
    ENV_FREE.fetch_add(1, Ordering::Relaxed);
    ENV_LIVE.fetch_sub(1, Ordering::Relaxed);
}

/// 带标量捕获闭包的 env 缓冲区：`nslots` 个 8 字节槽，按声明顺序存放捕获值
/// （int/bool 存位模式，float 存 f64 位模式）。由合成闭包函数的隐藏首参带入。
/// 回收策略见 `docs/closure-env-lifetime.md`：IIFE 调用后即时归还；绑定后按名
/// 调用且未逃出当前词法块的闭包，在块边界归还；逃逸形状仍保守不释放。
extern "C" fn jit_env_new(nslots: i64) -> *mut u8 {
    let slots = nslots.max(1);
    let n = (slots as usize) * 8;
    let layout = Layout::from_size_align(ENV_HDR + n, 16).expect("env layout");
    let p = unsafe {
        let p = alloc(layout);
        if p.is_null() {
            oom();
        }
        std::ptr::write_bytes(p, 0, ENV_HDR + n);
        // 头部在指针前 16 字节；负载从 ENV_HDR 偏移开始。
        let h = p as *mut JEnv;
        (*h).len = n as i64;
        p.add(ENV_HDR)
    };
    ENV_ALLOC.fetch_add(1, Ordering::Relaxed);
    ENV_LIVE.fetch_add(1, Ordering::Relaxed);
    ENV_BYTES.fetch_add(n as u64, Ordering::Relaxed);
    p
}

/// 数组头。`d` 指向 `cap * esz` 字节的缓冲；`esz` 只用 8（int/float）和 1（bool）。
#[repr(C)]
pub struct JArr {
    pub len: i64,
    pub cap: i64,
    pub d: *mut u8,
    pub esz: i64,
}

/// `map[int,int]` 的开放寻址表。空槽用 `keys[i] == i64::MIN` 标记。
#[repr(C)]
pub struct JMap {
    pub len: i64,
    pub cap: i64,
    pub mask: i64,
    pub keys: *mut i64,
    pub vals: *mut i64,
}

const MAP_EMPTY: i64 = i64::MIN;

fn layout(n: usize, esz: usize) -> Layout {
    Layout::from_size_align(n.max(1) * esz, 16).expect("layout")
}

extern "C" fn jit_arr_new(esz: i64) -> *mut JArr {
    let esz = if esz <= 0 { 8 } else { esz };
    Box::into_raw(Box::new(JArr {
        len: 0,
        cap: 0,
        d: std::ptr::null_mut(),
        esz,
    }))
}

/// 扩容到 `need`（四倍增长，与编译版一致：少碰新页）
unsafe fn grow(a: &mut JArr, need: i64) {
    let mut nc = if a.cap == 0 { 1024 } else { a.cap * 4 };
    if nc < need {
        nc = need;
    }
    let esz = a.esz as usize;
    let nb = alloc(layout(nc as usize, esz));
    if nb.is_null() {
        oom();
    }
    if a.len > 0 && !a.d.is_null() {
        std::ptr::copy_nonoverlapping(a.d, nb, a.len as usize * esz);
        dealloc(a.d, layout(a.cap as usize, esz));
    }
    a.d = nb;
    a.cap = nc;
}

extern "C" fn jit_arr_push8(p: *mut JArr, bits: i64) {
    unsafe {
        let a = &mut *p;
        if a.len >= a.cap {
            grow(a, a.len + 1);
        }
        (a.d as *mut i64).add(a.len as usize).write(bits);
        a.len += 1;
    }
}

extern "C" fn jit_arr_push1(p: *mut JArr, v: i64) {
    unsafe {
        let a = &mut *p;
        if a.len >= a.cap {
            grow(a, a.len + 1);
        }
        *a.d.add(a.len as usize) = if v != 0 { 1 } else { 0 };
        a.len += 1;
    }
}

/// 结构体数组：确保容量后返回第 `len` 个元素的地址，并把 len 加一。
/// 调用方随后按字段偏移逐格写。
extern "C" fn jit_arr_alloc1(p: *mut JArr) -> *mut u8 {
    unsafe {
        let a = &mut *p;
        if a.len >= a.cap {
            grow(a, a.len + 1);
        }
        let addr = a.d.add(a.len as usize * a.esz as usize);
        a.len += 1;
        addr
    }
}

/// 致命出口统一格式化：与解释档 `RtError::Display` 同口径。
///
/// 位置不可知（`file` 为空指针或 `line <= 0`）时优雅降级，只打原文案，
/// 绝不出现 `[:0]` / `[main.lm:0]` 这类后缀。`file` 是 `CString::into_raw`
/// 产出的 NUL 结尾串指针。
pub fn fatal_msg(msg: &str, line: i64, file: *const u8) -> ! {
    let loc = if !file.is_null() && line > 0 {
        let f = unsafe { std::ffi::CStr::from_ptr(file as *const std::ffi::c_char) }
            .to_string_lossy()
            .into_owned();
        Some((f, line))
    } else {
        None
    };
    match loc {
        Some((f, l)) => eprintln!("lumen runtime error: {msg}  [{f}:{l}]"),
        None => eprintln!("lumen runtime error: {msg}"),
    }
    std::process::exit(1);
}

extern "C" fn jit_oob(idx: i64, len: i64, line: i64, file: *const u8) {
    // 文案对齐另两档：`数组越界：下标 {idx}，长度 {len}`；位置由 `fatal_msg` 补全。
    fatal_msg(&format!("数组越界：下标 {idx}，长度 {len}"), line, file);
}

fn oom() -> ! {
    eprintln!("lumen runtime error: 内存不足");
    std::process::exit(1);
}

// ---------- map[int,int] ----------

extern "C" fn jit_map_new() -> *mut JMap {
    Box::into_raw(Box::new(JMap {
        len: 0,
        cap: 0,
        mask: 0,
        keys: std::ptr::null_mut(),
        vals: std::ptr::null_mut(),
    }))
}

#[inline]
fn hash(k: i64) -> u64 {
    let mut x = k as u64;
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51afd7ed558ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ceb9fe1a85ec53);
    x ^= x >> 33;
    x
}

unsafe fn map_grow(m: &mut JMap) {
    let oc = m.cap as usize;
    let nc: usize = if oc == 0 { 1024 } else { oc * 2 };
    let nk = alloc(layout(nc, 8)) as *mut i64;
    let nv = alloc(layout(nc, 8)) as *mut i64;
    if nk.is_null() || nv.is_null() {
        oom();
    }
    for i in 0..nc {
        *nk.add(i) = MAP_EMPTY;
        *nv.add(i) = 0;
    }
    if oc > 0 {
        for i in 0..oc {
            let k = *m.keys.add(i);
            if k != MAP_EMPTY {
                let mut j = (hash(k) as usize) & (nc - 1);
                while *nk.add(j) != MAP_EMPTY {
                    j = (j + 1) & (nc - 1);
                }
                *nk.add(j) = k;
                *nv.add(j) = *m.vals.add(i);
            }
        }
        dealloc(m.keys as *mut u8, layout(oc, 8));
        dealloc(m.vals as *mut u8, layout(oc, 8));
    }
    m.keys = nk;
    m.vals = nv;
    m.cap = nc as i64;
    m.mask = (nc - 1) as i64;
}

extern "C" fn jit_map_get(p: *mut JMap, k: i64) -> i64 {
    unsafe {
        let m = &mut *p;
        if m.cap == 0 {
            return 0;
        }
        let mask = m.mask as usize;
        let mut i = (hash(k) as usize) & mask;
        loop {
            let kk = *m.keys.add(i);
            if kk == k {
                return *m.vals.add(i);
            }
            if kk == MAP_EMPTY {
                return 0;
            }
            i = (i + 1) & mask;
        }
    }
}

extern "C" fn jit_map_set(p: *mut JMap, k: i64, v: i64) {
    unsafe {
        let m = &mut *p;
        if (m.len + 1) * 2 >= m.cap {
            map_grow(m);
        }
        let mask = m.mask as usize;
        let mut i = (hash(k) as usize) & mask;
        loop {
            let kk = *m.keys.add(i);
            if kk == k {
                *m.vals.add(i) = v;
                return;
            }
            if kk == MAP_EMPTY {
                *m.keys.add(i) = k;
                *m.vals.add(i) = v;
                m.len += 1;
                return;
            }
            i = (i + 1) & mask;
        }
    }
}

/// `m[k] = m[k] + d`：一次探测完成读改写，返回新值
extern "C" fn jit_map_incr(p: *mut JMap, k: i64, d: i64) -> i64 {
    unsafe {
        let m = &mut *p;
        if (m.len + 1) * 2 >= m.cap {
            map_grow(m);
        }
        let mask = m.mask as usize;
        let mut i = (hash(k) as usize) & mask;
        loop {
            let kk = *m.keys.add(i);
            if kk == k {
                let nv = *m.vals.add(i) + d;
                *m.vals.add(i) = nv;
                return nv;
            }
            if kk == MAP_EMPTY {
                *m.keys.add(i) = k;
                *m.vals.add(i) = d;
                m.len += 1;
                return d;
            }
            i = (i + 1) & mask;
        }
    }
}

// ---------- print（多参） ----------

fn out(s: &str) {
    use std::io::Write;
    let mut o = std::io::stdout();
    let _ = o.write_all(s.as_bytes());
    let _ = o.flush();
}

extern "C" fn jit_print_i_sep(v: i64) {
    out(&format!("{}", v));
}

extern "C" fn jit_print_f_sep(v: f64) {
    out(&format!("{}", crate::value::fmt_float(v)));
}

extern "C" fn jit_print_b_sep(v: i64) {
    out(if v != 0 { "true" } else { "false" });
}

extern "C" fn jit_tab() {
    out("\t");
}

extern "C" fn jit_nl() {
    out("\n");
}

/// IIFE 合成函数查不到时的响亮中止。
///
/// 正常情况下走不到这里：`jit.rs::Scan::exp` 的 IIFE 分支在 `clo_map` 里查不到合成函数
/// 时直接判该函数不可 JIT（`closure_ok(None) == false`），整只退回解释。这条路径是
/// **防御性兜底**：宁可让进程带着明确错误退出，也绝不允许把一次调用静默编译成常量 0。
extern "C" fn jit_iife_unmapped() {
    eprintln!("lumen runtime error: 内部错误——立即调用闭包的合成函数未注册（JIT 不变量被破坏）");
    std::process::exit(1);
}

/// 注册表：`jit.rs::build` 遍历这里注册符号名与地址
pub const SYMS: &[(&str, *const u8)] = &[
    ("lumen_jit_env_new", jit_env_new as *const u8),
    ("lumen_jit_env_free", jit_env_free as *const u8),
    ("lumen_jit_iife_unmapped", jit_iife_unmapped as *const u8),
    ("lumen_jit_arr_new", jit_arr_new as *const u8),
    ("lumen_jit_arr_push8", jit_arr_push8 as *const u8),
    ("lumen_jit_arr_push1", jit_arr_push1 as *const u8),
    ("lumen_jit_oob", jit_oob as *const u8),
    ("lumen_jit_arr_alloc1", jit_arr_alloc1 as *const u8),
    ("lumen_jit_map_new", jit_map_new as *const u8),
    ("lumen_jit_map_get", jit_map_get as *const u8),
    ("lumen_jit_map_set", jit_map_set as *const u8),
    ("lumen_jit_map_incr", jit_map_incr as *const u8),
    ("lumen_jit_pi", jit_print_i_sep as *const u8),
    ("lumen_jit_pf", jit_print_f_sep as *const u8),
    ("lumen_jit_pb", jit_print_b_sep as *const u8),
    ("lumen_jit_nl", jit_nl as *const u8),
    ("lumen_jit_tab", jit_tab as *const u8),
];