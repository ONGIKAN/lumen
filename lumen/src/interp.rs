//! 树遍历解释器（DESIGN §13.2）。
//!
//! 这一版实现单线程的全部语义：int/float/bool/string/数组/映射/结构体/控制流/
//! 顶层函数与递归/全部内建函数。并发原语（spawn/chan/future/shared）保留语法与
//! 类型位置，运行时暂以明确错误提示，待 M5 接入。

use crate::ast::*;
use crate::value::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

#[derive(Debug)]
pub struct RtError {
    pub msg: String,
    /// 非空表示 `?` 短路：携带按当前函数返回类型构造的零值，调用方应提前返回它
    pub short: Option<Value>,
    /// 出错语句的 (源文件 basename, 行号)；None 表示位置未设置（优雅降级，不带后缀）
    pub loc: Option<(String, u32)>,
}

impl fmt::Display for RtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.loc {
            Some((file, line)) => write!(f, "lumen runtime error: {}  [{}:{}]", self.msg, file, line),
            None => write!(f, "lumen runtime error: {}", self.msg),
        }
    }
}

pub type RResult<T> = Result<T, RtError>;

fn val_kind(v: &Value) -> &'static str {
    match v {
        Value::Void => "void",
        Value::Int(_) => "int",
        Value::Float(_) => "float",
        Value::Bool(_) => "bool",
        Value::Str(_) => "string",
        Value::Arr(_) => "数组",
        Value::Map(_) => "map",
        Value::Struct(_) => "结构体",
        Value::Ptr(_) => "指针",
        Value::Func(_) => "闭包",
        Value::Closure(_) => "闭包",
        Value::Chan(_) => "chan",
        Value::Future(_) => "future",
        Value::Shared(_) => "shared",
    }
}

macro_rules! rterr {
    ($($arg:tt)*) => { return Err(RtError { msg: format!($($arg)*), short: None, loc: None }) };
}

/// 取 `io::Error` 的原因文案，去掉 Rust Display 自带的 ` (os error N)` 尾缀，
/// 与 C 侧 `strerror(errno)` 逐字节对齐（非致命文件内建的错误槽文案三档一致）。
fn fs_io_reason(e: &std::io::Error) -> String {
    let msg = e.to_string();
    if let Some(os) = e.raw_os_error() {
        let suffix = format!(" (os error {})", os);
        if let Some(rest) = msg.strip_suffix(&suffix) {
            return rest.to_string();
        }
    }
    msg
}

/// 把 `io::Error` 分类成与 C 侧 `lm_fs_classify` 同一组原因码：
/// 2 ENOENT 不存在 / 13 EACCES 权限不足 / 21 EISDIR 是目录 / 1 其他失败。
/// 解释档与 C 后端（fast / legacy）必须返回同一组码。
fn classify_io_errno(e: &std::io::Error) -> i64 {
    match e.raw_os_error() {
        Some(2) => 2,
        Some(13) => 13,
        Some(21) => 21,
        Some(_) => 1,
        None => 1,
    }
}

/// wasm32 侧能力分类：把依赖宿主操作系统的内建原语归到 fs / net / gui / time / process
/// 五个不可用桶；返回 None 表示纯语言内原语，浏览器内照常执行。
///
/// `process` 桶是必须的：`run`/`exec`/`sys_pid`/`sys_setenv`/`exit` 在 wasm32 上会 panic
/// 成 `unreachable` 陷阱（整次运行直接断开、无文案），`env`/`sys_cwd`/`sys_hostname`/`cpu_count`
/// 则静默返回空串或 1——两者都违背「不许静默、不许无提示失败」，故统一改走明确报错。
#[cfg(target_arch = "wasm32")]
fn wasm_capability_bucket(name: &str) -> Option<&'static str> {
    if name.starts_with("net_") {
        return Some("net");
    }
    if name.starts_with("gui_") {
        return Some("gui");
    }
    match name {
        "time_ms" | "sys_sleep_ms" | "sys_mono_ms" | "sys_timefmt" | "clock" => Some("time"),
        "read_file"
        | "write_file"
        | "read_file_ok"
        | "append_file_ok"
        | "write_file_ok"
        | "file_exists"
        | "sys_mkdir"
        | "sys_remove"
        | "sys_rename"
        | "sys_list"
        | "sys_is_dir"
        | "sys_size"
        | "sys_mtime_ms" => Some("fs"),
        "run" | "exec" | "env" | "sys_setenv" | "sys_cwd" | "sys_hostname" | "sys_pid"
        | "cpu_count" | "exit" => Some("process"),
        _ => None,
    }
}

enum Flow {
    Normal,
    Break,
    Continue,
    Return(Value),
}

struct Scope {
    vars: HashMap<String, Value>,
}

pub struct Interp<'a> {
    prog: &'a Program,
    funcs: HashMap<String, &'a FuncDef>,
    externs: HashMap<String, &'a ExternDef>,
    structs: StructTable,
    scope: Vec<Scope>,
    /// 内建函数拿命令行参数
    args: Vec<String>,
    /// 可恢复错误的槽（set_error / last_error / clear_error / has_error）
    errbuf: String,
    /// 上次非致命 I/O 失败的原因码（0 无错误 / 2 不存在 / 13 权限不足 / 21 是目录 / 1 其他）
    io_err_code: i64,
    /// 当前函数的返回类型：`?` 短路时按它构造零值
    ret_ty: Type,
    depth: usize,
    /// 当前出错语句的源文件 basename（None = 位置不可知，降级不带后缀）
    cur_file: Option<String>,
    /// 当前语句行号（0 = 未设置）
    cur_line: u32,
    /// 函数名 → 源文件 basename（来自 Program.segments）
    func_files: HashMap<String, String>,
    out: Rc<RefCell<Vec<u8>>>,
    /// true 时输出进 captured 而不是 stdout（供测试做黄金对比）
    buf_mode: bool,
    captured: Vec<u8>,
    /// 解释执行的热函数会被编成机器码；None 表示本程序没有可编译函数
    jit: Option<crate::jit::Jit>,
    /// JIT 调用失败后退回解释执行的函数名
    jit_skip: std::collections::HashSet<String>,
}

pub fn run_program(prog: &Program, args: Vec<String>) -> RResult<i32> {
    // 流式模式：print 直接写 stdout
    let mut it = Interp::new(prog, args);
    let main = match it.funcs.get("main") {
        Some(f) => *f,
        None => rterr!("找不到入口函数 main"),
    };
    let v = it.call_func(main, Vec::new())?;
    it.flush_out();
    // S3c2：env 生命周期统计（开关关闭时不产生输出、不进热路径）。
    crate::jit_rt::env_stats_report();
    let code = match v {
        Value::Int(i) => (i & 0xff) as i32,
        _ => 0,
    };
    Ok(code)
}

/// 捕获全部 stdout 的执行入口（测试用）
pub fn run_capture(prog: &Program, args: Vec<String>) -> RResult<(i32, String)> {
    let mut it = Interp::new(prog, args);
    it.buf_mode = true;
    it.jit = None;
    let main = match it.funcs.get("main") {
        Some(f) => *f,
        None => rterr!("找不到入口函数 main"),
    };
    let v = it.call_func(main, Vec::new())?;
    it.flush_out();
    let code = match v {
        Value::Int(i) => (i & 0xff) as i32,
        _ => 0,
    };
    let text = String::from_utf8_lossy(&it.captured).to_string();
    Ok((code, text))
}

impl<'a> Interp<'a> {
    pub fn new(prog: &'a Program, args: Vec<String>) -> Self {
        let mut funcs = HashMap::new();
        let mut externs = HashMap::new();
        let mut structs = StructTable::default();
        for item in &prog.items {
            match item {
                Item::Func(f) => {
                    funcs.insert(f.name.clone(), f);
                }
                Item::Extern(e) => {
                    externs.insert(e.name.clone(), e);
                }
                Item::Struct(s) => {
                    let names: Vec<String> = s.fields.iter().map(|f| f.name.clone()).collect();
                    let tys: Vec<(String, Type)> =
                        s.fields.iter().map(|f| (f.name.clone(), f.ty.clone())).collect();
                    structs.names.insert(s.name.clone(), names);
                    structs.types.insert(s.name.clone(), tys);
                }
            }
        }
        let mut func_files: HashMap<String, String> = HashMap::new();
        for seg in &prog.segments {
            let base = std::path::Path::new(&seg.file)
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| seg.file.clone());
            for f in &seg.funcs {
                func_files.insert(f.clone(), base.clone());
            }
        }
        Interp {
            prog,
            funcs,
            externs,
            structs,
            scope: vec![Scope {
                vars: HashMap::new(),
            }],
            args,
            errbuf: String::new(),
            io_err_code: 0,
            ret_ty: Type::Void,
            depth: 0,
            cur_file: None,
            cur_line: 0,
            func_files,
            jit: crate::jit::build(prog),
            jit_skip: std::collections::HashSet::new(),
            out: Rc::new(RefCell::new(Vec::new())),
            buf_mode: false,
            captured: Vec::new(),
        }
    }

    fn cur_loc(&self) -> Option<(String, u32)> {
        self.cur_file
            .clone()
            .filter(|_| self.cur_line > 0)
            .map(|f| (f, self.cur_line))
    }

    fn flush_out(&mut self) {
        let buf = self.out.borrow_mut().drain(..).collect::<Vec<u8>>();
        if !buf.is_empty() && self.buf_mode {
            self.captured.extend_from_slice(&buf);
            return;
        }
        if !buf.is_empty() {
            use std::io::Write;
            let _ = std::io::stdout().write_all(&buf);
            let _ = std::io::stdout().flush();
        }
    }

    fn declare(&mut self, name: &str, v: Value) {
        self.scope.last_mut().unwrap().vars.insert(name.to_string(), v);
    }

    fn lookup(&self, name: &str) -> Option<Value> {
        for s in self.scope.iter().rev() {
            if let Some(v) = s.vars.get(name) {
                return Some(v.clone());
            }
        }
        self.funcs.get(name).map(|_| Value::Func(name.to_string()))
    }

    fn assign_var(&mut self, name: &str, v: Value) {
        for s in self.scope.iter_mut().rev() {
            if let Some(slot) = s.vars.get_mut(name) {
                *slot = v;
                return;
            }
        }
        self.scope.last_mut().unwrap().vars.insert(name.to_string(), v);
    }

    // ---------- 函数调用 ----------

    fn call_func(&mut self, f: &'a FuncDef, args: Vec<Value>) -> RResult<Value> {
        if self.depth > 2000 {
            rterr!("调用栈过深（递归超过 2000 层）");
        }
        if args.len() != f.params.len() {
            rterr!(
                "函数 {} 期望 {} 个参数，实际 {}",
                f.name,
                f.params.len(),
                args.len()
            );
        }
        // JIT：标量函数第一次被调用就走机器码，参数/返回值在这里装箱拆箱
        if let Some(j) = &self.jit {
            if !self.jit_skip.contains(&f.name) {
                if let Some(e) = j.get(&f.name) {
                    if e.nparams == args.len() {
                        let mut ia = [0i64; 4];
                        let mut ok = true;
                        for (i, a) in args.iter().enumerate() {
                            match a {
                                Value::Int(n) => ia[i] = *n,
                                Value::Bool(b) => ia[i] = *b as i64,
                                Value::Float(f) => ia[i] = f.to_bits() as i64,
                                _ => {
                                    ok = false;
                                    break;
                                }
                            }
                        }
                        if ok {
                            let p = e.ptr;
                            let r = unsafe {
                                let fp: extern "C" fn(i64, i64, i64, i64) -> i64 =
                                    std::mem::transmute(p);
                                fp(ia[0], ia[1], ia[2], ia[3])
                            };
                            return Ok(if e.ret_void {
                                Value::Void
                            } else if e.ret_float {
                                Value::Float(f64::from_bits(r as u64))
                            } else if e.ret_bool {
                                Value::Bool(r != 0)
                            } else {
                                Value::Int(r)
                            });
                        }
                    }
                }
            }
        }
        let saved_file = self.cur_file.clone();
        self.cur_file = self.func_files.get(&f.name).cloned();
        self.depth += 1;
        self.scope.push(Scope {
            vars: HashMap::new(),
        });
        for (p, a) in f.params.iter().zip(args) {
            // 结构体按值传参
            let v = if matches!(a, Value::Struct(_)) {
                a.deep_copy()
            } else {
                a
            };
            self.declare(&p.name, v);
        }
        let saved_ret = self.ret_ty.clone();
        self.ret_ty = f.ret.clone();
        let flow = self.exec_block(&f.body);
        self.ret_ty = saved_ret;
        self.scope.pop();
        self.depth -= 1;
        self.cur_file = saved_file;
        match flow {
            Ok(Flow::Return(v)) => {
                let v = if matches!(v, Value::Struct(_)) {
                    v.deep_copy()
                } else {
                    v
                };
                Ok(v)
            }
            Ok(_) => Ok(Value::Void),
            // `?` 短路：携带零值提前返回，错误槽保持原样不清空
            Err(e) => {
                if let Some(v) = e.short {
                    Ok(v)
                } else {
                    Err(e)
                }
            }
        }
    }

    /// 解释器侧的 extern：支持常用数学/字符串函数，其余明确拒绝。
    /// 之所以不假装支持一切：解释器没有 libffi，编造结果会破坏双模式一致性。
    fn call_extern(&mut self, e: &ExternDef, args: Vec<Value>) -> RResult<Value> {
        let need = e.params.len();
        if args.len() != need {
            return rterr!(
                "extern {} 需要 {} 个实参，实际 {} 个",
                e.name,
                need,
                args.len()
            );
        }
        let f = |i: usize| -> RResult<f64> {
            match &args[i] {
                Value::Int(n) => Ok(*n as f64),
                Value::Float(x) => Ok(*x),
                v => rterr!("extern {} 的第 {} 个实参期望数值，实际 {}", e.name, i + 1, val_kind(v)),
            }
        };
        // wasm（浏览器）侧：extern 里依赖宿主 OS 的原语同样不许静默。
        // 典型是 `clock()`——桩实现恒返回 0（宿主是毫秒级 tick），拿去做差值计时会得到
        // 「永远 0 秒」，比报错更危险；故与内建原语同走能力桶。
        #[cfg(target_arch = "wasm32")]
        if let Some(bucket) = wasm_capability_bucket(e.name.as_str()) {
            return Err(RtError {
                msg: format!(
                    "浏览器内不可用（{}）：extern {} 只能在本机 lumen run / build 下使用",
                    bucket, e.name
                ),
                short: None,
                loc: None,
            });
        }
        let n = e.name.as_str();
        // 一元数学函数
        let one: Option<fn(f64) -> f64> = match n {
            "sqrt" => Some(f64::sqrt),
            "sin" => Some(f64::sin),
            "cos" => Some(f64::cos),
            "tan" => Some(f64::tan),
            "asin" => Some(f64::asin),
            "acos" => Some(f64::acos),
            "atan" => Some(f64::atan),
            "exp" => Some(f64::exp),
            "log" => Some(f64::ln),
            "log10" => Some(f64::log10),
            "log2" => Some(f64::log2),
            "floor" => Some(f64::floor),
            "ceil" => Some(f64::ceil),
            "round" => Some(f64::round),
            "trunc" => Some(f64::trunc),
            "fabs" => Some(f64::abs),
            "cbrt" => Some(f64::cbrt),
            "sinh" => Some(f64::sinh),
            "cosh" => Some(f64::cosh),
            "tanh" => Some(f64::tanh),
            _ => None,
        };
        if let Some(g) = one {
            return Ok(Value::Float(g(f(0)?)));
        }
        // 二元数学函数
        let two: Option<fn(f64, f64) -> f64> = match n {
            "pow" => Some(f64::powf),
            "atan2" => Some(f64::atan2),
            "fmod" => Some(|a, b| a % b),
            "hypot" => Some(f64::hypot),
            _ => None,
        };
        if let Some(g) = two {
            return Ok(Value::Float(g(f(0)?, f(1)?)));
        }
        // 字符串
        match n {
            "strlen" => match &args[0] {
                Value::Str(s) => Ok(Value::Int(s.len() as i64)),
                v => rterr!("extern strlen 期望 string，实际 {}", val_kind(v)),
            },
            // 与 glibc 一致：返回首个不同字节的差（无符号比较），完全相等返回 0
            "strcmp" => {
                let a = match &args[0] {
                    Value::Str(s) => s.clone(),
                    v => rterr!("extern strcmp 期望 string，实际 {}", val_kind(v)),
                };
                let b = match &args[1] {
                    Value::Str(s) => s.clone(),
                    v => rterr!("extern strcmp 期望 string，实际 {}", val_kind(v)),
                };
                let mut i = 0;
                while i < a.len() && i < b.len() {
                    if a[i] != b[i] {
                        return Ok(Value::Int(a[i] as i64 - b[i] as i64));
                    }
                    i = i + 1
                };
                if a.len() == b.len() {
                    Ok(Value::Int(0))
                } else if a.len() < b.len() {
                    Ok(Value::Int(-(b[i] as i64)))
                } else {
                    Ok(Value::Int(a[i] as i64))
                }
            }
            "abs" => match &args[0] {
                Value::Int(n) => Ok(Value::Int(n.abs())),
                v => rterr!("extern abs 期望 int，实际 {}", val_kind(v)),
            },
            "clock" => {
                extern "C" {
                    fn clock() -> std::os::raw::c_long;
                }
                Ok(Value::Int(unsafe { clock() } as i64))
            },
            "strdup" => match &args[0] {
                Value::Str(s) => Ok(Value::str((**s).clone())),
                v => rterr!("extern strdup 期望 string，实际 {}", val_kind(v)),
            },
            _ => rterr!(
                "解释器不支持 extern 函数 {}；请用 lumen build 生成原生程序运行（原生后端走真实 dlsym）",
                e.name
            ),
        }
    }

    fn call_value(&mut self, callee: Value, args: Vec<Value>) -> RResult<Value> {
        match callee {
            Value::Closure(cv) => self.call_closure(cv, args),
            Value::Func(name) => {
                if let Some(f) = self.funcs.get(&name).copied() {
                    self.call_func(f, args)
                } else {
                    rterr!("未知函数 {}", name)
                }
            }
            Value::Void => rterr!("调用了一个空值"),
            other => rterr!("不可调用：{}", val_kind(&other)),
        }
    }

    /// 调用闭包：捕获变量与外层隔离，形参落在新作用域里
    fn call_closure(&mut self, cv: Rc<ClosureVal>, args: Vec<Value>) -> RResult<Value> {
        if args.len() != cv.params.len() {
            return rterr!(
                "闭包期望 {} 个参数，实际 {}",
                cv.params.len(),
                args.len()
            );
        }
        if self.depth > 2000 {
            rterr!("调用栈过深（递归超过 2000 层）");
        }
        self.depth += 1;
        self.scope.push(Scope {
            vars: HashMap::new(),
        });
        for (n, v) in &cv.caps {
            self.declare(n, v.clone());
        }
        for (p, a) in cv.params.iter().zip(args) {
            let v = if matches!(a, Value::Struct(_)) {
                a.deep_copy()
            } else {
                a
            };
            self.declare(&p.name, v);
        }
        let saved_ret = self.ret_ty.clone();
        self.ret_ty = cv.ret.clone();
        let flow = self.exec_block(&cv.body);
        self.ret_ty = saved_ret;
        self.scope.pop();
        self.depth -= 1;
        match flow {
            Ok(Flow::Return(v)) => {
                let v = if matches!(v, Value::Struct(_)) {
                    v.deep_copy()
                } else {
                    v
                };
                Ok(v)
            }
            Ok(_) => Ok(Value::Void),
            Err(e) => {
                if let Some(v) = e.short {
                    Ok(v)
                } else {
                    Err(e)
                }
            }
        }
    }

    // ---------- 语句 ----------

    fn exec_block(&mut self, b: &Block) -> RResult<Flow> {
        self.scope.push(Scope {
            vars: HashMap::new(),
        });
        let mut flow = Flow::Normal;
        for (s, pos) in b.stats.iter().zip(b.poss.iter()) {
            self.cur_line = pos.line;
            match self.exec_stat(s) {
                Ok(Flow::Normal) => {}
                Ok(f) => {
                    flow = f;
                    break;
                }
                Err(mut e) => {
                    if e.loc.is_none() {
                        e.loc = self.cur_loc();
                    }
                    self.scope.pop();
                    return Err(e);
                }
            }
        }
        self.scope.pop();
        Ok(flow)
    }

    fn exec_stat(&mut self, s: &Stat) -> RResult<Flow> {
        match s {
            Stat::Local { binds, init } => {
                if init.is_empty() {
                    for b in binds {
                        let v = match &b.ty {
                            Some(t) => Value::zero_of(t, &self.structs),
                            None => Value::Void,
                        };
                        self.declare(&b.name, v);
                    }
                } else {
                    if binds.len() != init.len() {
                        rterr!(
                            "声明 {} 个变量却给了 {} 个初值",
                            binds.len(),
                            init.len()
                        );
                    }
                    let mut vals = Vec::new();
                    for (b, e) in binds.iter().zip(init) {
                        vals.push(self.eval_exp(e, b.ty.as_ref())?);
                    }
                    for (b, v) in binds.iter().zip(vals) {
                        let v = if matches!(v, Value::Struct(_)) {
                            v.deep_copy()
                        } else {
                            v
                        };
                        self.declare(&b.name, v);
                    }
                }
                Ok(Flow::Normal)
            }
            Stat::Assign { target, value } => {
                let v = self.eval(value)?;
                let v = if matches!(v, Value::Struct(_)) {
                    v.deep_copy()
                } else {
                    v
                };
                self.store_lvalue(target, v)?;
                Ok(Flow::Normal)
            }
            Stat::Call(e) => {
                self.eval(e)?;
                Ok(Flow::Normal)
            }
            Stat::If { arms, els } => {
                for (cond, body) in arms {
                    let cv = self.eval(cond)?;
                    if self.truthy(&cv)? {
                        return self.exec_block(body);
                    }
                }
                if let Some(b) = els {
                    return self.exec_block(b);
                }
                Ok(Flow::Normal)
            }
            Stat::While { cond, body } => {
                loop {
                    let cv = self.eval(cond)?;
                    if !self.truthy(&cv)? {
                        break;
                    }
                    match self.exec_block(body)? {
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        _ => {}
                    }
                }
                Ok(Flow::Normal)
            }
            Stat::ForNum {
                var,
                lo,
                hi,
                step,
                body,
                parallel,
            } => {
                let lo = self.eval(lo)?.as_int()?;
                let hi = self.eval(hi)?.as_int()?;
                let st = match step {
                    Some(e) => self.eval(e)?.as_int()?,
                    None => 1,
                };
                if st == 0 {
                    rterr!("for 的步长不能为 0");
                }
                // parfor v1 在解释器里顺序执行（语义等价，仅少并行）
                let _ = parallel;
                let mut i = lo;
                while (st > 0 && i <= hi) || (st < 0 && i >= hi) {
                    self.scope.push(Scope {
                        vars: HashMap::new(),
                    });
                    self.declare(var, Value::Int(i));
                    let flow = self.exec_block(body);
                    self.scope.pop();
                    match flow? {
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        _ => {}
                    }
                    i += st;
                }
                Ok(Flow::Normal)
            }
            Stat::ForIn { vars, iter, body } => {
                let it = self.eval(iter)?;
                let pairs: Vec<Vec<Value>> = match &it {
                    Value::Arr(a) => a
                        .borrow()
                        .iter()
                        .enumerate()
                        .map(|(i, v)| {
                            if vars.len() == 1 {
                                vec![v.clone()]
                            } else {
                                vec![Value::Int(i as i64), v.clone()]
                            }
                        })
                        .collect(),
                    Value::Map(m) => {
                        let m = m.borrow();
                        m.order
                            .iter()
                            .map(|k| {
                                let v = m.map.get(k).cloned().unwrap_or(Value::Void);
                                if vars.len() == 1 {
                                    vec![v]
                                } else {
                                    vec![key_to_value(k), v]
                                }
                            })
                            .collect()
                    }
                    other => rterr!("for..in 不能遍历 {}", other),
                };
                for p in pairs {
                    self.scope.push(Scope {
                        vars: HashMap::new(),
                    });
                    for (n, v) in vars.iter().zip(p) {
                        self.declare(n, v);
                    }
                    let flow = self.exec_block(body);
                    self.scope.pop();
                    match flow? {
                        Flow::Break => break,
                        Flow::Return(v) => return Ok(Flow::Return(v)),
                        _ => {}
                    }
                }
                Ok(Flow::Normal)
            }
            Stat::Return(e) => {
                let v = match e {
                    Some(e) => self.eval(e)?,
                    None => Value::Void,
                };
                Ok(Flow::Return(v))
            }
            Stat::Break => Ok(Flow::Break),
            Stat::Continue => Ok(Flow::Continue),
        }
    }

    fn truthy(&self, v: &Value) -> RResult<bool> {
        match v {
            Value::Bool(b) => Ok(*b),
            other => rterr!("条件必须是 bool，实际 {}", other),
        }
    }

    // ---------- lvalue ----------

    /// 把路径求值成 (容器, 最后一跳)
    fn store_lvalue(&mut self, lv: &LValue, v: Value) -> RResult<()> {
        if lv.path.is_empty() {
            self.assign_var(&lv.base, v);
            return Ok(());
        }
        let base = match self.lookup(&lv.base) {
            Some(v) => v,
            None => rterr!("未定义变量 {}", lv.base),
        };
        self.store_path(&base, &lv.path, v)
    }

    fn store_path(&mut self, cur: &Value, path: &[PathSeg], v: Value) -> RResult<()> {
        let (head, rest) = path.split_first().unwrap();
        match head {
            PathSeg::Index(e) => {
                let idx = self.eval(e)?;
                let child = self.index_get(cur, &idx)?;
                if rest.is_empty() {
                    self.index_set(cur, &idx, v)
                } else {
                    self.store_path(&child, rest, v)
                }
            }
            PathSeg::Field(name) => {
                let child = self.field_get(cur, name)?;
                if rest.is_empty() {
                    self.field_set(cur, name, v)
                } else {
                    self.store_path(&child, rest, v)
                }
            }
        }
    }

    fn index_get(&mut self, cur: &Value, idx: &Value) -> RResult<Value> {
        match cur {
            Value::Arr(a) => {
                let i = idx.as_int()?;
                let a = a.borrow();
                if i < 0 || i as usize >= a.len() {
                    rterr!("数组越界：下标 {}，长度 {}", i, a.len());
                }
                Ok(a[i as usize].clone())
            }
            Value::Map(m) => {
                let k = value_to_key(idx)?;
                let m = m.borrow();
                Ok(m.get(&k).cloned().unwrap_or_else(|| m.zero.clone()))
            }
            Value::Str(s) => {
                let i = idx.as_int()?;
                if i < 0 || i as usize >= s.len() {
                    rterr!("字符串越界：下标 {}，长度 {}", i, s.len());
                }
                Ok(Value::Int(s[i as usize] as i64))
            }
            other => rterr!("不能对 {} 取下标", other),
        }
    }

    fn index_set(&mut self, cur: &Value, idx: &Value, v: Value) -> RResult<()> {
        match cur {
            Value::Arr(a) => {
                let i = idx.as_int()?;
                let mut a = a.borrow_mut();
                if i < 0 || i as usize >= a.len() {
                    rterr!("数组越界：下标 {}，长度 {}", i, a.len());
                }
                a[i as usize] = v;
                Ok(())
            }
            Value::Map(m) => {
                let k = value_to_key(idx)?;
                m.borrow_mut().set(k, v);
                Ok(())
            }
            other => rterr!("不能写入 {} 的下标", other),
        }
    }

    fn field_get(&mut self, cur: &Value, name: &str) -> RResult<Value> {
        match cur {
            Value::Struct(s) => match s.get(name) {
                Some(v) => Ok(v),
                None => rterr!("结构体 {} 没有字段 {}", s.name, name),
            },
            other => rterr!("不能对 {} 取字段 .{}", other, name),
        }
    }

    fn field_set(&mut self, cur: &Value, name: &str, v: Value) -> RResult<()> {
        match cur {
            Value::Struct(s) => {
                if !s.fields.iter().any(|f| f == name) {
                    rterr!("结构体 {} 没有字段 {}", s.name, name);
                }
                s.set(name, v);
                Ok(())
            }
            other => rterr!("不能写 {} 的字段 .{}", other, name),
        }
    }

    // ---------- 表达式 ----------

    /// 带期望类型求值（DESIGN §5.2 双向检查的最小实现）：
    /// 空字面量、int→float 提升、映射值零值都依赖它。
    fn eval_exp(&mut self, e: &Exp, want: Option<&Type>) -> RResult<Value> {
        match (e, want) {
            // 期望 float 时，整数字面量直接按 float 解释
            (Exp::Int(i), Some(Type::Float)) => Ok(Value::Float(*i as f64)),
            // 空数组：元素零值由期望类型给出
            (Exp::ArrayLit(items), Some(Type::Array(_))) if items.is_empty() => Ok(Value::arr()),
            (Exp::MapLit(entries), Some(Type::Map(_, v))) => {
                let zero = Value::zero_of(v, &self.structs);
                let mut mv = MapVal {
                    zero,
                    ..Default::default()
                };
                let vt: Option<&Type> = Some(v);
                for en in entries {
                    let k = match &en.key {
                        MapKey::Name(n) => Key::Str(n.clone().into_bytes()),
                        MapKey::Expr(ke) => {
                            let kv = self.eval(ke)?;
                            value_to_key(&kv)?
                        }
                    };
                    let v = self.eval_exp(&en.val, vt)?;
                    mv.set(k, v);
                }
                Ok(Value::Map(Rc::new(RefCell::new(mv))))
            }
            (Exp::StructLit(name, _, fields), _) => {
                let decl = match self.structs.get(name) {
                    Some(d) => d,
                    None => rterr!("未定义的结构体 {}", name),
                };
                let tys = self.structs.field_types(name).unwrap_or_default();
                let mut vals = vec![Value::Void; decl.len()];
                for (fname, fexp) in fields {
                    let i = match decl.iter().position(|f| f == fname) {
                        Some(i) => i,
                        None => rterr!("结构体 {} 没有字段 {}", name, fname),
                    };
                    let ft = tys.get(i).map(|(_, t)| t.clone());
                    vals[i] = self.eval_exp(fexp, ft.as_ref())?;
                }
                for i in 0..vals.len() {
                    if vals[i].is_void() {
                        if let Some((_, t)) = tys.get(i) {
                            vals[i] = Value::zero_of(t, &self.structs);
                        }
                    }
                }
                Ok(Value::Struct(Rc::new(StructVal {
                    name: name.clone(),
                    fields: decl,
                    vals: RefCell::new(vals),
                })))
            }
            _ => self.eval(e),
        }
    }

    fn eval(&mut self, e: &Exp) -> RResult<Value> {
        match e {
            Exp::Int(i) => Ok(Value::Int(*i)),
            Exp::Float(f) => Ok(Value::Float(*f)),
            Exp::Str(s) => Ok(Value::str(s.clone())),
            Exp::Bool(b) => Ok(Value::Bool(*b)),
            Exp::Name(n) => match self.lookup(n) {
                Some(v) => Ok(v),
                None => {
                    if is_builtin(n) {
                        Ok(Value::Func(format!("@{}", n)))
                    } else {
                        rterr!("未定义的名字 {}", n)
                    }
                }
            },
            Exp::Unary(op, x) => {
                let v = self.eval(x)?;
                match op {
                    UnOp::Not => Ok(Value::Bool(!self.truthy(&v)?)),
                    UnOp::Neg => match v {
                        Value::Int(i) => Ok(Value::Int(i.wrapping_neg())),
                        Value::Float(f) => Ok(Value::Float(-f)),
                        other => rterr!("不能对 {} 取负", other),
                    },
                    UnOp::Len => match &v {
                        Value::Str(s) => Ok(Value::Int(s.len() as i64)),
                        Value::Arr(a) => Ok(Value::Int(a.borrow().len() as i64)),
                        Value::Map(m) => Ok(Value::Int(m.borrow().order.len() as i64)),
                        other => rterr!("不能对 {} 取长度", other),
                    },
                }
            }
            Exp::Binary(op, a, b) => self.eval_binary(*op, a, b),
            Exp::Call(callee, args) => {
                // 方法调用：chan/future/shared 的成员
                if let Exp::Field(base, m) = &**callee {
                    if let Exp::Name(bn) = &**base {
                        if let Some(Value::Chan(_)) | Some(Value::Future(_)) | Some(Value::Shared(_)) =
                            self.lookup(bn)
                        {
                            let mut vs = Vec::new();
                            for a in args {
                                vs.push(self.eval(a)?);
                            }
                            let recv = self.lookup(bn).unwrap();
                            return self.call_method(recv, m, vs);
                        }
                    }
                }
                // 用户函数的实参按形参类型求值（支持 int→float 与空字面量）
                if let Exp::Name(n) = &**callee {
                    if let Some(f) = self.funcs.get(n).copied() {
                        let mut vs = Vec::new();
                        for (i, a) in args.iter().enumerate() {
                            let t = f.params.get(i).map(|p| p.ty.clone());
                            vs.push(self.eval_exp(a, t.as_ref())?);
                        }
                        return self.call_func(f, vs);
                    }
                }
                if let Exp::Name(n) = &**callee {
                    if let Some(Value::Closure(cv)) = self.lookup(n) {
                        let mut vs = Vec::new();
                        for (i, a) in args.iter().enumerate() {
                            let t = cv.params.get(i).map(|p| p.ty.clone());
                            vs.push(self.eval_exp(a, t.as_ref())?);
                        }
                        return self.call_closure(cv, vs);
                    }
                }
                // extern：解释器用内置表模拟，表外的一律明确报错
                if let Exp::Name(n) = &**callee {
                    let ed = match self.externs.get(n) {
                        Some(e) => *e,
                        None => {
                            // 内建：仅当没有同名用户定义（函数/闭包/外部声明）时才落到内建。
                            // 用户函数可遮蔽内建，两档口径一致。
                            if is_builtin(n) {
                                let mut vs = Vec::new();
                                for a in args {
                                    vs.push(self.eval(a)?);
                                }
                                return self.call_builtin(n, vs);
                            }
                            let c = self.eval(callee)?;
                            let mut vs = Vec::new();
                            for a in args {
                                vs.push(self.eval(a)?);
                            }
                            return self.call_value(c, vs);
                        }
                    };
                    let mut vs = Vec::new();
                    for (i, a) in args.iter().enumerate() {
                        let t = ed.params.get(i).map(|p| p.ty.clone());
                        vs.push(self.eval_exp(a, t.as_ref())?);
                    }
                    return self.call_extern(ed, vs);
                }
                let c = self.eval(callee)?;
                let mut vs = Vec::new();
                for a in args {
                    vs.push(self.eval(a)?);
                }
                self.call_value(c, vs)
            }
            Exp::Index(a, i) => {
                let av = self.eval(a)?;
                let iv = self.eval(i)?;
                self.index_get(&av, &iv)
            }
            Exp::Field(a, n) => {
                let av = self.eval(a)?;
                self.field_get(&av, n)
            }
            Exp::ArrayLit(items) => {
                let mut vs = Vec::new();
                for i in items {
                    vs.push(self.eval(i)?);
                }
                Ok(Value::Arr(Rc::new(RefCell::new(vs))))
            }
            Exp::MapLit(entries) => {
                let mut mv = MapVal::default();
                for en in entries {
                    let k = match &en.key {
                        MapKey::Name(n) => Key::Str(n.clone().into_bytes()),
                        MapKey::Expr(e) => {
                            let kv = self.eval(e)?;
                            value_to_key(&kv)?
                        }
                    };
                    let v = self.eval(&en.val)?;
                    mv.set(k, v);
                }
                Ok(Value::Map(Rc::new(RefCell::new(mv))))
            }
            Exp::StructLit(name, _, fields) => {
                let decl = match self.structs.get(name) {
                    Some(d) => d,
                    None => rterr!("未定义的结构体 {}", name),
                };
                let mut vals = vec![Value::Void; decl.len()];
                for (fname, fexp) in fields {
                    let i = match decl.iter().position(|f| f == fname) {
                        Some(i) => i,
                        None => rterr!("结构体 {} 没有字段 {}", name, fname),
                    };
                    vals[i] = self.eval(fexp)?;
                }
                // 未写出的字段补零值
                let tys = self.structs.field_types(name).unwrap_or_default();
                for i in 0..vals.len() {
                    if vals[i].is_void() {
                        if let Some((_, t)) = tys.get(i) {
                            vals[i] = Value::zero_of(t, &self.structs);
                        }
                    }
                }
                Ok(Value::Struct(Rc::new(StructVal {
                    name: name.clone(),
                    fields: decl,
                    vals: RefCell::new(vals),
                })))
            }
            Exp::Closure { params, ret, body } => {
                // 按值捕获：自由变量在创建这一刻快照（结构体深拷贝，数组/映射共享句柄）
                let mut caps: Vec<(String, Value)> = Vec::new();
                for n in crate::ast::free_vars(params, body) {
                    if let Some(v) = self.lookup(&n) {
                        caps.push((n, v));
                    }
                }
                Ok(Value::Closure(Rc::new(ClosureVal {
                    params: params.clone(),
                    ret: ret.clone(),
                    body: body.clone(),
                    caps,
                })))
            }
            Exp::Spawn(fname, args) => {
                // 解释器是单线程：spawn 立即在新作用域里跑到结束，结果存进 future。
                // 语义上与"已经 join 过"等价，凡是靠并发调度才成立的程序不适用于解释器。
                let mut vals = Vec::new();
                for a in args {
                    vals.push(self.eval_exp(a, None)?);
                }
                let found = self.prog.items.iter().find_map(|i| match i {
                    crate::ast::Item::Func(fd) if &fd.name == fname => Some(fd),
                    _ => None,
                });
                let f = match found {
                    Some(f) => f,
                    None => return rterr!("spawn 的目标函数 {} 不存在", fname),
                };
                let r = self.call_func(f, vals)?;
                Ok(Value::Future(Rc::new(FutureVal {
                    state: RefCell::new(Some(r)),
                })))
            }
            Exp::ChanCtor(ty, cap) => {
                let _ = self.eval_exp(cap, Some(&crate::ast::Type::Int))?;
                let z = Value::zero_of(ty, &self.structs);
                Ok(Value::Chan(Rc::new(ChanVal {
                    inner: RefCell::new(Vec::new()),
                    closed: std::cell::Cell::new(false),
                    zero: z,
                })))
            }
            Exp::SharedCtor(_, init) => {
                let v = self.eval_exp(init, None)?;
                Ok(Value::Shared(Rc::new(SharedVal {
                    v: RefCell::new(v),
                })))
            }
            Exp::Question(x, _) => {
                // 先求值内层（调用可能写错误槽）；槽里有值就按当前返回类型零值短路返回
                let v = self.eval(x)?;
                if !self.errbuf.is_empty() {
                    let z = Value::zero_of(&self.ret_ty, &self.structs);
                    return Err(RtError {
                        msg: String::new(),
                        loc: None,
                        short: Some(z),
                    });
                }
                Ok(v)
            }
        }
    }

    fn eval_binary(&mut self, op: BinOp, a: &Exp, b: &Exp) -> RResult<Value> {
        // 短路
        if matches!(op, BinOp::And) {
            let l = self.eval(a)?;
            if !self.truthy(&l)? {
                return Ok(Value::Bool(false));
            }
            let r = self.eval(b)?;
            return Ok(Value::Bool(self.truthy(&r)?));
        }
        if matches!(op, BinOp::Or) {
            let l = self.eval(a)?;
            if self.truthy(&l)? {
                return Ok(Value::Bool(true));
            }
            let r = self.eval(b)?;
            return Ok(Value::Bool(self.truthy(&r)?));
        }
        let l = self.eval(a)?;
        let r = self.eval(b)?;
        match op {
            BinOp::Cat => {
                let mut v = Vec::new();
                v.extend(val_bytes(&l));
                v.extend(val_bytes(&r));
                Ok(Value::str(v))
            }
            BinOp::Eq => Ok(Value::Bool(values_equal(&l, &r))),
            BinOp::Ne => Ok(Value::Bool(!values_equal(&l, &r))),
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => {
                arith(op, l, r)
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => compare(op, l, r),
            BinOp::And | BinOp::Or => unreachable!(),
        }
    }

    // ---------- 方法（并发原语占位）----------

    fn call_method(&mut self, recv: Value, name: &str, _args: Vec<Value>) -> RResult<Value> {
        let _ = &_args;
        match recv {
            Value::Future(f) => {
                if name != "get" {
                    return rterr!("future 只有 get()，没有 {}()", name);
                }
                let st = f.state.borrow_mut().take();
                match st {
                    Some(v) => Ok(v),
                    None => rterr!("future.get() 只能调用一次"),
                }
            }
            Value::Chan(c) => match name {
                "send" => {
                    if c.closed.get() {
                        return rterr!("向已关闭的 chan 发送");
                    }
                    // 解释器把通道当无界队列：不模拟背压
                    c.inner.borrow_mut().push(_args[0].clone());
                    Ok(Value::Void)
                }
                "recv" => {
                    let mut q = c.inner.borrow_mut();
                    if !q.is_empty() {
                        let v = q.remove(0);
                        Ok(v)
                    } else if c.closed.get() {
                        Ok(c.zero.clone())
                    } else {
                        rterr!("recv 会阻塞：解释器单线程，空通道无法等待")
                    }
                }
                "close" => {
                    c.closed.set(true);
                    Ok(Value::Void)
                }
                "is_closed" => Ok(Value::Bool(c.closed.get())),
                "len" => Ok(Value::Int(c.inner.borrow().len() as i64)),
                _ => rterr!("chan 没有方法 {}()", name),
            },
            Value::Shared(s) => match name {
                "load" => Ok(s.v.borrow().clone()),
                "store" => {
                    *s.v.borrow_mut() = _args[0].clone();
                    Ok(Value::Void)
                }
                "fetch_add" => {
                    let old = s.v.borrow().clone();
                    let d = match &_args[0] {
                        Value::Int(i) => *i,
                        other => rterr!("fetch_add 需要 int，实际 {}", val_kind(other)),
                    };
                    let cur = match &old {
                        Value::Int(i) => *i,
                        _ => rterr!("fetch_add 仅支持 shared[int]"),
                    };
                    *s.v.borrow_mut() = Value::Int(cur + d);
                    Ok(Value::Int(cur))
                }
                "compare_exchange" => {
                    let cur = s.v.borrow().clone();
                    let same = values_equal(&cur, &_args[0]);
                    if same {
                        *s.v.borrow_mut() = _args[1].clone();
                    }
                    Ok(Value::Bool(same))
                }
                _ => rterr!("shared 没有方法 {}()", name),
            },
            other => rterr!("{} 没有方法 {}", other, name),
        }
    }

    // ---------- 内建函数 ----------

    fn call_builtin(&mut self, name: &str, args: Vec<Value>) -> RResult<Value> {
        // wasm（浏览器）侧：fs / net / gui / time / process 类宿主能力一律不可用，
        // 明确报错，不静默返回空值 / 零值、也不落到 wasm 陷阱。仅在 wasm32 目标编译，
        // 原生路径零影响。
        #[cfg(target_arch = "wasm32")]
        if let Some(bucket) = wasm_capability_bucket(name) {
            let msg = if name == "exit" {
                "浏览器内不可用（process）：exit 无法在浏览器里终止解释器，请改用 return 返回退出码"
                    .to_string()
            } else {
                format!(
                    "浏览器内不可用（{}）：{} 只能在本机 lumen run 下使用",
                    bucket, name
                )
            };
            return Err(RtError {
                msg,
                short: None,
                loc: None,
            });
        }
        match name {
            "print" => {
                let mut buf = self.out.borrow_mut();
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        buf.push(b'\t');
                    }
                    buf.extend(prim_to_string(a).into_bytes());
                }
                buf.push(b'\n');
                drop(buf);
                self.flush_out();
                Ok(Value::Void)
            }
            "to_string" => {
                let a = arg(&args, 0)?;
                Ok(Value::str(prim_to_string(a).into_bytes()))
            }
            "len" => match arg(&args, 0)? {
                Value::Str(s) => Ok(Value::Int(s.len() as i64)),
                Value::Arr(a) => Ok(Value::Int(a.borrow().len() as i64)),
                Value::Map(m) => Ok(Value::Int(m.borrow().order.len() as i64)),
                other => rterr!("len 不支持 {}", other),
            },
            "push" => match arg(&args, 0)? {
                Value::Arr(a) => {
                    let v = arg(&args, 1)?.clone();
                    a.borrow_mut().push(v);
                    Ok(Value::Void)
                }
                other => rterr!("push 需要数组，实际 {}", val_kind(other)),
            },
            "substr" => {
                let s = match arg(&args, 0)? {
                    Value::Str(s) => (**s).clone(),
                    other => rterr!("substr 需要 string，实际 {}", val_kind(other)),
                };
                let i = arg(&args, 1)?.as_int()?;
                let j = arg(&args, 2)?.as_int()?;
                let lo = i.max(0) as usize;
                let hi = (j.max(0) as usize).min(s.len());
                if lo >= hi {
                    Ok(Value::str(Vec::new()))
                } else {
                    Ok(Value::str(s[lo..hi].to_vec()))
                }
            }
            "find" => {
                let hay = match arg(&args, 0)? {
                    Value::Str(s) => (**s).clone(),
                    other => rterr!("find 需要 string，实际 {}", val_kind(other)),
                };
                let needle = match arg(&args, 1)? {
                    Value::Str(s) => (**s).clone(),
                    other => rterr!("find 需要 string，实际 {}", val_kind(other)),
                };
                Ok(Value::Int(match find_sub(&hay, &needle) {
                    Some(i) => i as i64,
                    None => -1,
                }))
            }
            "char_at" => {
                let s = match arg(&args, 0)? {
                    Value::Str(s) => (**s).clone(),
                    other => rterr!("char_at 需要 string，实际 {}", val_kind(other)),
                };
                let i = arg(&args, 1)?.as_int()?;
                if i < 0 || i as usize >= s.len() {
                    rterr!("char_at 越界：下标 {}，长度 {}", i, s.len());
                }
                Ok(Value::Int(s[i as usize] as i64))
            }
            "ord" => {
                let s = match arg(&args, 0)? {
                    Value::Str(s) => (**s).clone(),
                    other => rterr!("ord 需要 string，实际 {}", val_kind(other)),
                };
                if s.is_empty() {
                    rterr!("ord(\"\") 非法：空字符串");
                }
                Ok(Value::Int(s[0] as i64))
            }
            "chr" => {
                let i = arg(&args, 0)?.as_int()?;
                Ok(Value::str(vec![(i & 0xff) as u8]))
            }
            "parse_int" => {
                let s = match arg(&args, 0)? {
                    Value::Str(s) => (**s).clone(),
                    other => rterr!("parse_int 需要 string，实际 {}", val_kind(other)),
                };
                let t = String::from_utf8_lossy(&s).trim().to_string();
                Ok(Value::Int(t.parse::<i64>().unwrap_or(0)))
            }
            "parse_float" => {
                let s = match arg(&args, 0)? {
                    Value::Str(s) => (**s).clone(),
                    other => rterr!("parse_float 需要 string，实际 {}", val_kind(other)),
                };
                let t = String::from_utf8_lossy(&s).trim().to_string();
                Ok(Value::Float(t.parse::<f64>().unwrap_or(0.0)))
            }
            "error" => {
                let s = prim_to_string(arg(&args, 0)?);
                rterr!("{}", s)
            }
            "read_file" => {
                let p = arg(&args, 0)?.as_bytes();
                let path = String::from_utf8_lossy(&p).to_string();
                match std::fs::read(&path) {
                    Ok(d) => Ok(Value::str(d)),
                    Err(e) => rterr!("read_file 失败 {}: {}", path, e),
                }
            }
            "write_file" => {
                let p = arg(&args, 0)?.as_bytes();
                let path = String::from_utf8_lossy(&p).to_string();
                let data = arg(&args, 1)?.as_bytes();
                match std::fs::write(&path, &data) {
                    Ok(_) => Ok(Value::Void),
                    Err(e) => rterr!("write_file 失败 {}: {}", path, e),
                }
            }
            "read_file_ok" => {
                let p = arg(&args, 0)?.as_bytes();
                let path = String::from_utf8_lossy(&p).to_string();
                match std::fs::read(&path) {
                    Ok(d) => {
                        self.io_err_code = 0;
                        Ok(Value::str(d))
                    }
                    Err(e) => {
                        self.errbuf = format!("read_file_ok: {path}: {}", fs_io_reason(&e));
                        self.io_err_code = classify_io_errno(&e);
                        Ok(Value::str(Vec::new()))
                    }
                }
            }
            "append_file_ok" => {
                let p = arg(&args, 0)?.as_bytes();
                let path = String::from_utf8_lossy(&p).to_string();
                let data = arg(&args, 1)?.as_bytes();
                use std::io::Write;
                match std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                    Ok(mut f) => match f.write_all(&data) {
                        Ok(_) => {
                            self.errbuf.clear();
                            self.io_err_code = 0;
                            Ok(Value::Bool(true))
                        }
                        Err(e) => {
                            self.errbuf = format!("append_file 写入失败: {}: {}", path, e);
                            self.io_err_code = 1;
                            Ok(Value::Bool(false))
                        }
                    },
                    Err(e) => {
                        self.errbuf = format!("append_file 打开失败: {}: {}", path, e);
                        self.io_err_code = 1;
                        Ok(Value::Bool(false))
                    }
                }
            }
            "write_file_ok" => {
                let p = arg(&args, 0)?.as_bytes();
                let path = String::from_utf8_lossy(&p).to_string();
                let data = arg(&args, 1)?.as_bytes();
                match std::fs::write(&path, &data) {
                    Ok(_) => {
                        self.io_err_code = 0;
                        Ok(Value::Bool(true))
                    }
                    Err(e) => {
                        self.errbuf = format!("write_file_ok: {path}: {}", fs_io_reason(&e));
                        self.io_err_code = classify_io_errno(&e);
                        Ok(Value::Bool(false))
                    }
                }
            }
            "file_exists" => {
                let p = arg(&args, 0)?.as_bytes();
                let path = String::from_utf8_lossy(&p).to_string();
                Ok(Value::Bool(std::fs::metadata(&path).is_ok()))
            }
            "run" => {
                let cmd = prim_to_string(arg(&args, 0)?);
                match std::process::Command::new("sh").arg("-c").arg(&cmd).status() {
                    Ok(st) => Ok(Value::Int(st.code().unwrap_or(-1) as i64)),
                    Err(e) => rterr!("run 失败: {}", e),
                }
            }
            "exec" => {
                let cmd = prim_to_string(arg(&args, 0)?);
                match std::process::Command::new("sh").arg("-c").arg(&cmd).output() {
                    Ok(o) => Ok(Value::str(o.stdout)),
                    Err(e) => rterr!("exec 失败: {}", e),
                }
            }
            "get_args" => {
                let vs: Vec<Value> = self.args.iter().map(|s| Value::str(s.as_bytes())).collect();
                Ok(Value::Arr(Rc::new(RefCell::new(vs))))
            }
            "env" => {
                let k = prim_to_string(arg(&args, 0)?);
                Ok(Value::str(std::env::var(k).unwrap_or_default().into_bytes()))
            }
            "exit" => {
                let c = arg(&args, 0)?.as_int()? as i32;
                self.flush_out();
                std::process::exit(c);
            }
            "set_error" => {
                self.errbuf = prim_to_string(arg(&args, 0)?);
                Ok(Value::Void)
            }
            "last_error" => Ok(Value::str(self.errbuf.as_bytes())),
            "clear_error" => {
                self.errbuf.clear();
                self.io_err_code = 0;
                Ok(Value::Void)
            }
            "has_error" => Ok(Value::Int(if self.errbuf.is_empty() { 0 } else { 1 })),
            "io_error_code" => Ok(Value::Int(self.io_err_code)),
            "cpu_count" => Ok(Value::Int(
                std::thread::available_parallelism()
                    .map(|n| n.get() as i64)
                    .unwrap_or(1),
            )),
            "time_ms" => {
                let since = match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
                    Ok(d) => d,
                    Err(e) => rterr!("time_ms 读取系统时间失败: {}", e),
                };
                Ok(Value::Int(since.as_millis() as i64))
            }
            // ===== 框架原语：GUI / 网络 / 系统 =====
            name if name.starts_with("gui_") => match name {
                "gui_open" => {
                    self.errbuf =
                        "解释档不支持 gui_open：图形原语只在 C 后端实装（lumen build / lumen run）"
                            .to_string();
                    Ok(Value::Int(-1))
                }
                "gui_text_width" => {
                    let n = arg(&args, 0)?.as_bytes().len() as i64;
                    let big = arg(&args, 1)?.as_int()? > 0;
                    Ok(Value::Int(n * if big { 10 } else { 6 }))
                }
                "gui_poll" | "gui_size" | "gui_should_close" => Ok(Value::Int(0)),
                _ => Ok(Value::Void),
            },
            name if name.starts_with("net_") => self.net_builtin(name, &args),
            name if name.starts_with("sys_") => self.sys_builtin(name, &args),
            _ => rterr!("未知内建函数 {}", name),
        }
    }
}

fn arg<'v>(args: &'v [Value], i: usize) -> RResult<&'v Value> {
    match args.get(i) {
        Some(v) => Ok(v),
        None => Err(RtError {
            msg: format!("内建函数缺少第 {} 个参数", i + 1),
            short: None,
            loc: None,
        }),
    }
}

pub fn is_builtin(n: &str) -> bool {
    // 判定名单来自 `builtins` 单一来源表；各内建的实现仍在 `call_builtin`。
    crate::builtins::is_builtin(n)
}

impl Value {
    pub fn as_int(&self) -> RResult<i64> {
        match self {
            Value::Int(i) => Ok(*i),
            Value::Float(f) => Ok(*f as i64),
            other => Err(RtError {
                msg: format!("期望 int，实际 {}", other),
                short: None,
                loc: None,
            }),
        }
    }
}

fn value_to_key(v: &Value) -> RResult<Key> {
    match v {
        Value::Int(i) => Ok(Key::Int(*i)),
        Value::Float(f) => Ok(Key::Float(f.to_bits())),
        Value::Bool(b) => Ok(Key::Bool(*b)),
        Value::Str(s) => Ok(Key::Str((**s).clone())),
        other => Err(RtError {
            msg: format!("不能作为映射键的类型：{}", other),
            short: None,
            loc: None,
        }),
    }
}

fn key_to_value(k: &Key) -> Value {
    match k {
        Key::Int(i) => Value::Int(*i),
        Key::Float(b) => Value::Float(f64::from_bits(*b)),
        Key::Bool(b) => Value::Bool(*b),
        Key::Str(s) => Value::str(s.clone()),
    }
}

fn prim_to_string(v: &Value) -> String {
    match v {
        Value::Void => String::new(),
        other => format!("{}", other),
    }
}

/// 拼接用的字节视图：字符串直接给原始字节，不做 UTF-8 校验。
/// `..` 在 C 后端是按长度 memcpy 的字节拼接，解释器必须同样按字节处理，
/// 否则 `chr(230)` 这类单字节会被替换成 U+FFFD（3 字节），逐字节重建中文时整串失真。
fn val_bytes(v: &Value) -> Vec<u8> {
    match v {
        Value::Void => Vec::new(),
        Value::Str(s) => (**s).clone(),
        other => format!("{}", other).into_bytes(),
    }
}

fn values_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Float(x), Value::Float(y)) => x == y,
        (Value::Int(x), Value::Float(y)) | (Value::Float(y), Value::Int(x)) => (*x as f64) == *y,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Ptr(x), Value::Ptr(y)) => x == y,
        (Value::Void, Value::Void) => true,
        (Value::Arr(x), Value::Arr(y)) => Rc::ptr_eq(x, y),
        (Value::Map(x), Value::Map(y)) => Rc::ptr_eq(x, y),
        (Value::Struct(x), Value::Struct(y)) => {
            x.name == y.name
                && x.vals.borrow().iter().zip(y.vals.borrow().iter()).all(|(a, b)| values_equal(a, b))
        }
        _ => false,
    }
}

fn arith(op: BinOp, l: Value, r: Value) -> RResult<Value> {
    use BinOp::*;
    match (&l, &r) {
        (Value::Int(a), Value::Int(b)) => {
            let (a, b) = (*a, *b);
            Ok(Value::Int(match op {
                Add => a.wrapping_add(b),
                Sub => a.wrapping_sub(b),
                Mul => a.wrapping_mul(b),
                Div => {
                    if b == 0 {
                        return Err(RtError {
                            msg: "整数除以零".into(),
                            short: None,
                            loc: None,
                        });
                    }
                    a.wrapping_div(b)
                }
                Mod => {
                    if b == 0 {
                        return Err(RtError {
                            msg: "整数取模零".into(),
                            short: None,
                            loc: None,
                        });
                    }
                    a.wrapping_rem(b)
                }
                _ => unreachable!(),
            }))
        }
        _ => {
            let a = num_as_f64(&l)?;
            let b = num_as_f64(&r)?;
            Ok(Value::Float(match op {
                Add => a + b,
                Sub => a - b,
                Mul => a * b,
                Div => a / b,
                Mod => a % b,
                _ => unreachable!(),
            }))
        }
    }
}

fn num_as_f64(v: &Value) -> RResult<f64> {
    match v {
        Value::Int(i) => Ok(*i as f64),
        Value::Float(f) => Ok(*f),
        other => Err(RtError {
            msg: format!("期望数值，实际 {}", other),
            short: None,
            loc: None,
        }),
    }
}

fn compare(op: BinOp, l: Value, r: Value) -> RResult<Value> {
    use BinOp::*;
    let ord = match (&l, &r) {
        (Value::Str(a), Value::Str(b)) => a.cmp(b),
        _ => {
            let a = num_as_f64(&l)?;
            let b = num_as_f64(&r)?;
            a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
        }
    };
    Ok(Value::Bool(match op {
        Lt => ord == std::cmp::Ordering::Less,
        Le => ord != std::cmp::Ordering::Greater,
        Gt => ord == std::cmp::Ordering::Greater,
        Ge => ord != std::cmp::Ordering::Less,
        _ => unreachable!(),
    }))
}

fn find_sub(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    if needle.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).find(|&i| &hay[i..i + needle.len()] == needle)
}


// ---------- 框架原语：解释档实装 ----------
//
// GUI 在解释档没有 X11 绑定（Rust 侧不引入显示依赖），gui_open 明确报错；
// 网络与系统原语用 std 实装，与 C 后端语义对齐：失败写错误槽、不 panic。

enum NetConn {
    L(std::net::TcpListener),
    S(std::net::TcpStream),
}

static NET_REG: std::sync::OnceLock<std::sync::Mutex<HashMap<i64, NetConn>>> =
    std::sync::OnceLock::new();
static NET_SEQ: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(1000);

fn net_reg() -> &'static std::sync::Mutex<HashMap<i64, NetConn>> {
    NET_REG.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

fn clone_conn(id: i64, want_listener: bool) -> Result<Option<NetConn>, String> {
    let g = match net_reg().lock() {
        Ok(g) => g,
        Err(e) => return Err(format!("net 注册表锁中毒：{}", e)),
    };
    let Some(c) = g.get(&id) else {
        return Ok(None);
    };
    match (want_listener, c) {
        (true, NetConn::L(l)) => l.try_clone().map(|x| Some(NetConn::L(x))).map_err(|e| e.to_string()),
        (false, NetConn::S(s)) => s.try_clone().map(|x| Some(NetConn::S(x))).map_err(|e| e.to_string()),
        _ => Ok(None),
    }
}

#[cfg(unix)]
#[repr(C)]
struct CTm {
    tm_sec: i32,
    tm_min: i32,
    tm_hour: i32,
    tm_mday: i32,
    tm_mon: i32,
    tm_year: i32,
    tm_wday: i32,
    tm_yday: i32,
    tm_isdst: i32,
    tm_gmtoff: i64,
    tm_zone: *const u8,
}

#[cfg(unix)]
extern "C" {
    fn localtime_r(t: *const i64, out: *mut CTm) -> *mut CTm;
    fn strftime(s: *mut u8, max: usize, fmt: *const u8, tm: *const CTm) -> usize;
}

impl<'a> Interp<'a> {
    fn fw_err(&mut self, msg: String) {
        self.errbuf = msg;
    }

    fn net_builtin(&mut self, name: &str, args: &[Value]) -> RResult<Value> {
        use std::io::{Read, Write};
        match name {
            "net_listen" => {
                let host = String::from_utf8_lossy(&arg(args, 0)?.as_bytes()).to_string();
                let port = arg(args, 1)?.as_int()?;
                let addr = if host.is_empty() {
                    format!("0.0.0.0:{}", port)
                } else {
                    format!("{}:{}", host, port)
                };
                match std::net::TcpListener::bind(&addr) {
                    Ok(l) => {
                        let id = NET_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        if let Ok(mut g) = net_reg().lock() {
                            g.insert(id, NetConn::L(l));
                        }
                        Ok(Value::Int(id))
                    }
                    Err(e) => {
                        self.fw_err(format!("net_listen 绑定 {} 失败：{}", addr, e));
                        Ok(Value::Int(-1))
                    }
                }
            }
            "net_connect" => {
                let host = String::from_utf8_lossy(&arg(args, 0)?.as_bytes()).to_string();
                let port = arg(args, 1)?.as_int()?;
                let addr = format!("{}:{}", host, port);
                match std::net::TcpStream::connect(&addr) {
                    Ok(s) => {
                        let id = NET_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        if let Ok(mut g) = net_reg().lock() {
                            g.insert(id, NetConn::S(s));
                        }
                        Ok(Value::Int(id))
                    }
                    Err(e) => {
                        self.fw_err(format!("net_connect 连接 {} 失败：{}", addr, e));
                        Ok(Value::Int(-1))
                    }
                }
            }
            "net_accept" => {
                let fd = arg(args, 0)?.as_int()?;
                let l = match clone_conn(fd, true) {
                    Ok(Some(NetConn::L(l))) => l,
                    Ok(_) => {
                        self.fw_err(format!("net_accept 的 fd {} 不是监听套接字", fd));
                        return Ok(Value::Int(-1));
                    }
                    Err(e) => {
                        self.fw_err(e);
                        return Ok(Value::Int(-1));
                    }
                };
                match l.accept() {
                    Ok((s, _)) => {
                        let id = NET_SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        if let Ok(mut g) = net_reg().lock() {
                            g.insert(id, NetConn::S(s));
                        }
                        Ok(Value::Int(id))
                    }
                    Err(e) => {
                        self.fw_err(format!("net_accept 失败：{}", e));
                        Ok(Value::Int(-1))
                    }
                }
            }
            "net_send" => {
                let fd = arg(args, 0)?.as_int()?;
                let data = arg(args, 1)?.as_bytes();
                let mut s = match clone_conn(fd, false) {
                    Ok(Some(NetConn::S(s))) => s,
                    Ok(_) => {
                        self.fw_err(format!("net_send 的 fd {} 不是套接字", fd));
                        return Ok(Value::Int(0));
                    }
                    Err(e) => {
                        self.fw_err(e);
                        return Ok(Value::Int(0));
                    }
                };
                match s.write_all(&data) {
                    Ok(_) => Ok(Value::Int(data.len() as i64)),
                    Err(e) => {
                        self.fw_err(format!("net_send 失败：{}", e));
                        Ok(Value::Int(0))
                    }
                }
            }
            "net_recv" => {
                let fd = arg(args, 0)?.as_int()?;
                let mut cap = arg(args, 1)?.as_int()?;
                if cap <= 0 {
                    cap = 4096;
                }
                if cap > 1 << 20 {
                    cap = 1 << 20;
                }
                let mut s = match clone_conn(fd, false) {
                    Ok(Some(NetConn::S(s))) => s,
                    Ok(_) => {
                        self.fw_err(format!("net_recv 的 fd {} 不是套接字", fd));
                        return Ok(Value::str(Vec::new()));
                    }
                    Err(e) => {
                        self.fw_err(e);
                        return Ok(Value::str(Vec::new()));
                    }
                };
                let mut buf = vec![0u8; cap as usize];
                match s.read(&mut buf) {
                    Ok(0) => {
                        self.errbuf.clear();
                        Ok(Value::str(Vec::new()))
                    }
                    Ok(n) => {
                        buf.truncate(n);
                        Ok(Value::str(buf))
                    }
                    Err(e) => {
                        self.fw_err(format!("net_recv 失败：{}", e));
                        Ok(Value::str(Vec::new()))
                    }
                }
            }
            "net_close" => {
                let fd = arg(args, 0)?.as_int()?;
                if let Ok(mut g) = net_reg().lock() {
                    g.remove(&fd);
                }
                Ok(Value::Void)
            }
            "net_timeout" => {
                let fd = arg(args, 0)?.as_int()?;
                let ms = arg(args, 1)?.as_int()?.max(0) as u64;
                let s = match clone_conn(fd, false) {
                    Ok(Some(NetConn::S(s))) => s,
                    _ => {
                        self.fw_err(format!("net_timeout 的 fd {} 不是套接字", fd));
                        return Ok(Value::Void);
                    }
                };
                let d = if ms == 0 {
                    None
                } else {
                    Some(std::time::Duration::from_millis(ms))
                };
                let _ = s.set_read_timeout(d);
                let _ = s.set_write_timeout(d);
                Ok(Value::Void)
            }
            "net_peer" => {
                let fd = arg(args, 0)?.as_int()?;
                match clone_conn(fd, false) {
                    Ok(Some(NetConn::S(s))) => match s.peer_addr() {
                        Ok(a) => Ok(Value::str(a.to_string().into_bytes())),
                        Err(_) => Ok(Value::str(Vec::new())),
                    },
                    _ => Ok(Value::str(Vec::new())),
                }
            }
            other => rterr!("未知网络原语 {}", other),
        }
    }

    fn sys_builtin(&mut self, name: &str, args: &[Value]) -> RResult<Value> {
        match name {
            "sys_mkdir" => {
                let p = String::from_utf8_lossy(&arg(args, 0)?.as_bytes()).to_string();
                let rec = arg(args, 1)?.as_int()? != 0;
                let r = if rec {
                    std::fs::create_dir_all(&p)
                } else {
                    std::fs::create_dir(&p)
                };
                match r {
                    Ok(_) => {
                        self.errbuf.clear();
                        Ok(Value::Bool(true))
                    }
                    Err(e) => {
                        self.fw_err(format!("mkdir {} 失败：{}", p, e));
                        Ok(Value::Bool(false))
                    }
                }
            }
            "sys_remove" => {
                let p = String::from_utf8_lossy(&arg(args, 0)?.as_bytes()).to_string();
                let meta = std::fs::symlink_metadata(&p);
                let r = match meta {
                    Ok(m) if m.is_dir() => std::fs::remove_dir(&p),
                    Ok(_) => std::fs::remove_file(&p),
                    Err(e) => Err(e),
                };
                match r {
                    Ok(_) => {
                        self.errbuf.clear();
                        Ok(Value::Bool(true))
                    }
                    Err(e) => {
                        self.fw_err(format!("remove {} 失败：{}", p, e));
                        Ok(Value::Bool(false))
                    }
                }
            }
            "sys_rename" => {
                let a = String::from_utf8_lossy(&arg(args, 0)?.as_bytes()).to_string();
                let b = String::from_utf8_lossy(&arg(args, 1)?.as_bytes()).to_string();
                match std::fs::rename(&a, &b) {
                    Ok(_) => {
                        self.errbuf.clear();
                        Ok(Value::Bool(true))
                    }
                    Err(e) => {
                        self.fw_err(format!("rename {} → {} 失败：{}", a, b, e));
                        Ok(Value::Bool(false))
                    }
                }
            }
            "sys_list" => {
                let p = String::from_utf8_lossy(&arg(args, 0)?.as_bytes()).to_string();
                let mut out = Vec::new();
                match std::fs::read_dir(&p) {
                    Ok(it) => {
                        for ent in it.flatten() {
                            let n = ent.file_name();
                            out.push(Value::str(n.to_string_lossy().as_bytes().to_vec()));
                        }
                        self.errbuf.clear();
                    }
                    Err(e) => self.fw_err(format!("list {} 失败：{}", p, e)),
                }
                Ok(Value::Arr(Rc::new(RefCell::new(out))))
            }
            "sys_is_dir" => {
                let p = String::from_utf8_lossy(&arg(args, 0)?.as_bytes()).to_string();
                Ok(Value::Bool(std::fs::metadata(&p).map(|m| m.is_dir()).unwrap_or(false)))
            }
            "sys_size" => {
                let p = String::from_utf8_lossy(&arg(args, 0)?.as_bytes()).to_string();
                Ok(Value::Int(
                    std::fs::metadata(&p).map(|m| m.len() as i64).unwrap_or(-1),
                ))
            }
            "sys_mtime_ms" => {
                let p = String::from_utf8_lossy(&arg(args, 0)?.as_bytes()).to_string();
                let v = std::fs::metadata(&p)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(-1);
                Ok(Value::Int(v))
            }
            "sys_cwd" => match std::env::current_dir() {
                Ok(p) => Ok(Value::str(p.to_string_lossy().as_bytes().to_vec())),
                Err(_) => Ok(Value::str(Vec::new())),
            },
            "sys_sleep_ms" => {
                let ms = arg(args, 0)?.as_int()?;
                if ms > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(ms as u64));
                }
                Ok(Value::Void)
            }
            "sys_mono_ms" => {
                static BASE: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
                let b = BASE.get_or_init(std::time::Instant::now);
                Ok(Value::Int(b.elapsed().as_millis() as i64))
            }
            "sys_pid" => Ok(Value::Int(std::process::id() as i64)),
            "sys_hostname" => {
                let h = std::fs::read_to_string("/etc/hostname")
                    .map(|s| s.trim().to_string())
                    .ok()
                    .filter(|s| !s.is_empty())
                    .or_else(|| std::env::var("HOSTNAME").ok())
                    .unwrap_or_default();
                Ok(Value::str(h.into_bytes()))
            }
            "sys_setenv" => {
                let k = String::from_utf8_lossy(&arg(args, 0)?.as_bytes()).to_string();
                let v = String::from_utf8_lossy(&arg(args, 1)?.as_bytes()).to_string();
                #[allow(deprecated)]
                std::env::set_var(&k, &v);
                Ok(Value::Bool(true))
            }
            "sys_timefmt" => {
                let fmt = arg(args, 0)?.as_bytes();
                let ms = arg(args, 1)?.as_int()?;
                #[cfg(unix)]
                {
                    let mut f = fmt.clone();
                    f.push(0);
                    let mut buf = vec![0u8; 512];
                    let t: i64 = ms.div_euclid(1000);
                    let mut tm: CTm = unsafe { std::mem::zeroed() };
                    let ok = unsafe { localtime_r(&t, &mut tm) };
                    if ok.is_null() {
                        return Ok(Value::str(Vec::new()));
                    }
                    let n = unsafe { strftime(buf.as_mut_ptr(), buf.len(), f.as_ptr(), &tm) };
                    buf.truncate(n);
                    Ok(Value::str(buf))
                }
                #[cfg(not(unix))]
                {
                    let _ = (fmt, ms);
                    Ok(Value::str(Vec::new()))
                }
            }
            other => rterr!("未知系统原语 {}", other),
        }
    }
}
