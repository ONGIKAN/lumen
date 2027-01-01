//! wasm32-unknown-unknown 桩：替代原生目标下的 `jit.rs` / `jit_rt.rs`。
//!
//! 浏览器里不编机器码（cranelift 在 wasm 目标没有 codegen backend），解释档一条管线
//! 都不走 JIT；这里只给出与原生侧同名同形的空壳，保证 lib 编译 / 链接干净通过。
//! 同时补齐 wasm 目标缺失的少量 libc 符号（`clock`），避免链接期 undefined symbol。

/// 机器码入口桩（字段与原生 `jit::Entry` 同形，只是指针恒为空）。
#[derive(Clone, Copy)]
pub struct Entry {
    pub ptr: *const u8,
    pub nparams: usize,
    pub ret_void: bool,
    pub ret_float: bool,
    pub ret_bool: bool,
}

pub struct Jit;

impl Jit {
    /// wasm 下没有任何已编译函数，恒返回 None，解释器随之回退到树遍历执行。
    pub fn get(&self, _name: &str) -> Option<Entry> {
        None
    }
    pub fn len(&self) -> usize {
        0
    }
    pub fn is_empty(&self) -> bool {
        true
    }
}

/// 对应原生 `jit::build`：wasm 下不生成机器码，恒为 None。
pub fn build(_p: &crate::ast::Program) -> Option<Jit> {
    None
}

/// 对应原生 `jit_rt::env_stats_report`：wasm 不产出 env 生命周期统计。
pub fn env_stats_report() {}

/// libc `clock()` 桩：`interp.rs` 的 `clock` 原语按 `extern "C"` 声明引用它；
/// wasm 目标没有 libc，必须在这里给出真定义，否则 rust-lld 报 undefined symbol。
/// 返回 0（CPU 时间计数不可用），与「time 类原语在浏览器内不可用」的口径一致。
#[no_mangle]
pub extern "C" fn clock() -> std::os::raw::c_long {
    0
}
