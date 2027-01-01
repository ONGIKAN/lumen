//! 浏览器（wasm32-unknown-unknown）侧入口：裸 C ABI，不引入 wasm-bindgen / wasm-pack。
//!
//! 管线逐条对齐 `lumen/src/main.rs` 的 `run` 分支：
//! 解析 → `check_spawn_targets` 窄检查 → 单态化 →（有实例时）实例层类型检查 →
//! `interp::run_capture` 解释执行。错误文案与退出码与 CLI 口径一致，文件名固定
//! `main.lm`。结果以 JSON 一次返还：`{"stdout":"...","stderr":"...","exit":N}`。

use std::cell::RefCell;
use std::collections::HashMap;

/// 浏览器侧固定显示的源文件名（CLI 下这里是入口文件路径）。
const FILE: &str = "main.lm";

thread_local! {
    /// 最近一次 `lumen_run` 的 JSON 结果字节；由 `lumen_result_ptr` 取走。
    static RESULT: RefCell<Vec<u8>> = RefCell::new(Vec::new());
}

fn json_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o
}

/// 与 main.rs 顶层 `friendly_errs` 同口径：把报错里的内部 mangle 名
/// （如 `add1__string`）换回用户可见写法（`add1<string>`）。
fn friendly_errs(
    errs: Vec<crate::checker::CkError>,
    friendly: &HashMap<String, String>,
) -> Vec<crate::checker::CkError> {
    let mut names: Vec<(&String, &String)> = friendly.iter().collect();
    names.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    errs.into_iter()
        .map(|mut e| {
            for (mangled, disp) in &names {
                if e.msg.contains(mangled.as_str()) {
                    e.msg = e.msg.replace(mangled.as_str(), disp.as_str());
                }
            }
            e
        })
        .collect()
}

/// 裸字符串解析出来的 AST 没有分段信息（loader 才填 segments）；这里补一条
/// `main.lm` 段，使运行时错误位置后缀能带上文件名（`[main.lm:行]`）。
fn label_segment(mut prog: crate::Program) -> crate::Program {
    let funcs: Vec<String> = prog
        .items
        .iter()
        .filter_map(|i| match i {
            crate::ast::Item::Func(f) => Some(f.name.clone()),
            _ => None,
        })
        .collect();
    let structs: Vec<String> = prog
        .items
        .iter()
        .filter_map(|i| match i {
            crate::ast::Item::Struct(s) => Some(s.name.clone()),
            _ => None,
        })
        .collect();
    prog.segments = vec![crate::ast::Segment {
        file: FILE.to_string(),
        funcs,
        structs,
        is_entry: true,
        source: String::new(),
    }];
    prog
}

/// 跑一段源码，返回 `(stdout, stderr, exit_code)`。
/// 步骤与文案逐条对齐 main.rs 的解释执行兜底路径。
pub fn run_source(src: &str) -> (String, String, i32) {
    // 1. 解析
    let prog = match crate::parse_program(src) {
        Ok(p) => label_segment(p),
        Err(e) => {
            let stderr = format!(
                "{FILE}:{}:{}: error[{}]: {}\n",
                e.pos.line, e.pos.col, e.code, e.msg
            );
            return (String::new(), stderr, 1);
        }
    };

    // 2. spawn 目标窄检查（解释档 / JIT 档也执行前拦下，与 check/build 同一条 E3013）
    let spawn_errs = crate::checker::check_spawn_targets(&prog);
    if !spawn_errs.is_empty() {
        let mut s = String::new();
        for e in &spawn_errs {
            s.push_str(&format!("{FILE}: {}\n", e));
        }
        s.push_str(&format!(
            "{FILE}: {} 个类型错误，编译中止（LUMEN_NO_CHECK=1 可跳过）\n",
            spawn_errs.len()
        ));
        return (String::new(), s, 1);
    }

    // 3. 单态化
    let (mono, n_inst, friendly) = match crate::mono::monomorphize_with_map(&prog) {
        Ok(x) => x,
        Err(errs) => {
            let mut s = String::new();
            for e in &errs {
                s.push_str(&format!("{FILE}: {}\n", e));
            }
            s.push_str(&format!("{FILE}: {} 个泛型实例化错误\n", errs.len()));
            return (String::new(), s, 1);
        }
    };

    // 4. 有泛型实例时，实例层类型检查（与 main.rs `mono.1 > 0` 分支一致）
    if n_inst > 0 {
        let errs = friendly_errs(crate::checker::check(&mono), &friendly);
        if !errs.is_empty() {
            let mut s = String::new();
            for e in &errs {
                s.push_str(&format!("{FILE}: {}\n", e));
            }
            s.push_str(&format!("{FILE}: {} 个类型错误（泛型实例化后）\n", errs.len()));
            return (String::new(), s, 1);
        }
    }

    // 5. 解释执行（捕获 stdout）；panic 兜底口径同 main.rs
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        crate::interp::run_capture(&mono, Vec::new())
    }));
    match res {
        Ok(Ok((code, out))) => (out, String::new(), code),
        Ok(Err(e)) => (String::new(), format!("{}\n", e), 1),
        Err(_) => (
            String::new(),
            "lumen runtime error: 内部错误（执行引擎 panic）\n".to_string(),
            70,
        ),
    }
}

/// 分配一块源码缓冲；JS 侧 `lumen_run` 用完后必须调 `lumen_dealloc` 归还。
#[no_mangle]
pub extern "C" fn lumen_alloc(len: usize) -> *mut u8 {
    let mut v: Vec<u8> = Vec::with_capacity(len);
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// 归还 `lumen_alloc` 分出的缓冲（容量与长度同值，与分配口径一致）。
#[no_mangle]
pub extern "C" fn lumen_dealloc(ptr: *mut u8, len: usize) {
    if ptr.is_null() {
        return;
    }
    unsafe {
        let v = Vec::<u8>::from_raw_parts(ptr, len, len);
        drop(v);
    }
}

/// 执行一段源码；返回 JSON 结果字节长度，指针由 `lumen_result_ptr` 取。
#[no_mangle]
pub extern "C" fn lumen_run(ptr: *const u8, len: usize) -> usize {
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    let src = String::from_utf8_lossy(bytes).into_owned();
    let (out, err, code) = run_source(&src);
    let json = format!(
        "{{\"stdout\":\"{}\",\"stderr\":\"{}\",\"exit\":{}}}",
        json_escape(&out),
        json_escape(&err),
        code
    );
    RESULT.with(|r| {
        let mut r = r.borrow_mut();
        r.clear();
        r.extend_from_slice(json.as_bytes());
        r.len()
    })
}

/// 取最近一次 `lumen_run` 的 JSON 结果字节指针。
#[no_mangle]
pub extern "C" fn lumen_result_ptr() -> *const u8 {
    RESULT.with(|r| r.borrow().as_ptr())
}

/// 版本号字符串指针（长度由 `lumen_version_len` 给出）。
#[no_mangle]
pub extern "C" fn lumen_version_ptr() -> *const u8 {
    crate::VERSION.as_ptr()
}

#[no_mangle]
pub extern "C" fn lumen_version_len() -> usize {
    crate::VERSION.len()
}
