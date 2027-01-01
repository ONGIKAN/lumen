//! 静态类型检查（错误码 E3xxx）。
//!
//! 采用双向检查：注解、赋值目标、实参、return、数组/映射字面量元素都作为
//! 期望类型向下传播，所以 `local f: float = 2`、空 `[]`、`map[string,int]{}`
//! 这类需要上下文的写法才判得出来。
//!
//! 已知限制：AST 没有携带 token 位置，错误只能定位到「函数 + 语句描述」。
//! 加 span 需要改 AST 与整个解析器，留作后续。

use crate::ast::*;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub struct CkError {
    pub code: &'static str,
    pub msg: String,
    /// 语句级位置（表达式级的 token 位置 AST 里没有，这里给最近一条语句的行列）
    pub pos: Option<crate::token::Pos>,
}

impl std::fmt::Display for CkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.pos {
            Some(p) => write!(f, "{}:{}: error[{}]: {}", p.line, p.col, self.code, self.msg),
            None => write!(f, "error[{}]: {}", self.code, self.msg),
        }
    }
}

/// checker 认可的内建函数名单（供 LSP 补全展示 / 重命名拒绝清单）。
///
/// 名单由 [`crate::builtins`] 的单一来源表派生；是否为内建的判定、类型校验
/// 在 `Ck::check_builtin` 里，这里不参与类型检查。
pub fn builtin_names() -> &'static [&'static str] {
    crate::builtins::names()
}

type R<T> = Result<T, CkError>;

/// 该类型是否有语言级自然零值：`?` 短路提前返回时，必须能构造出这个零值。
/// 支持集与规格一致：int / float / bool / string / 数组；结构体、映射、
/// chan / future / shared / 指针 / fn 类型都没有自然零值。
fn has_natural_zero(t: &Type) -> bool {
    matches!(
        t,
        Type::Int | Type::Int32 | Type::Int64 | Type::Float | Type::Bool | Type::Str | Type::Array(_)
    )
}

/// 跨 FFI 边界受支持的 ABI 类型
fn ffi_ok(t: &Type) -> bool {
    matches!(
        t,
        Type::Int | Type::Int32 | Type::Int64 | Type::Float | Type::Bool | Type::Str | Type::Void
    )
}

/// int32/int64 只是边界宽度标注，在语言内部一律当 int 用
fn boundary_as_int(t: &Type) -> Type {
    match t {
        Type::Int32 | Type::Int64 => Type::Int,
        _ => t.clone(),
    }
}

/// 类型树里是否出现具名类型 `n`（用于判断类型参数是否出现在形参位置）。
fn type_has_name(t: &Type, n: &str) -> bool {
    match t {
        Type::Named(x) => x == n,
        Type::Array(x) | Type::Ptr(x) | Type::Chan(x) | Type::Future(x) | Type::Shared(x) => {
            type_has_name(x, n)
        }
        Type::Map(k, v) => type_has_name(k, n) || type_has_name(v, n),
        Type::Fn(ps, r) => ps.iter().any(|p| type_has_name(p, n)) || type_has_name(r, n),
        Type::Inst(_, args) => args.iter().any(|a| type_has_name(a, n)),
        _ => false,
    }
}

fn err<T>(code: &'static str, msg: impl Into<String>) -> R<T> {
    Err(CkError {
        code,
        msg: msg.into(),
        pos: None,
    })
}

pub(crate) fn ty_str(t: &Type) -> String {
    match t {
        Type::Int => "int".into(),
        Type::Int32 => "int32".into(),
        Type::Int64 => "int64".into(),
        Type::Float => "float".into(),
        Type::Bool => "bool".into(),
        Type::Str => "string".into(),
        Type::Void => "void".into(),
        Type::Ptr(x) => format!("*{}", ty_str(x)),
        Type::Array(x) => format!("{}[]", ty_str(x)),
        Type::Map(k, v) => format!("map[{},{}]", ty_str(k), ty_str(v)),
        Type::Chan(x) => format!("chan[{}]", ty_str(x)),
        Type::Future(x) => format!("future[{}]", ty_str(x)),
        Type::Shared(x) => format!("shared[{}]", ty_str(x)),
        Type::Fn(a, r) => format!(
            "fn({})->{}",
            a.iter().map(ty_str).collect::<Vec<_>>().join(","),
            ty_str(r)
        ),
        Type::Named(n) => n.clone(),
        Type::Inst(n, args) => format!("{}<{}>", n, args.iter().map(ty_str).collect::<Vec<_>>().join(",")),
    }
}

/// 尽力而为地把形参类型 `p`（可能含类型变量）与实参静态类型 `a` 对齐，收集 σ。
///
/// 与 `mono::match_typarams` 的分工：那边是**判定**（冲突就报 E3023），这边只是
/// **回填返回类型**用的近似推断——冲突 / 未知一律跳过，不报错。调用方拿到的 σ
/// 只用来替换泛型函数的返回类型，让 `local x = get(Box<int>{…}); x.value`
/// 这类下游写法能查到字段（否则会误报 E3006）。
fn unify_typaram_best_effort(
    p: &Type,
    a: &Type,
    tps: &[String],
    sigma: &mut HashMap<String, Type>,
) {
    match (p, a) {
        (Type::Named(n), got) if tps.contains(n) => {
            if matches!(got, Type::Void) {
                return;
            }
            if let Some(prev) = sigma.get(n) {
                if prev != got {
                    return; // 冲突交给 mono 判定，这里不覆盖
                }
            }
            sigma.insert(n.clone(), got.clone());
        }
        (Type::Array(x), Type::Array(y))
        | (Type::Ptr(x), Type::Ptr(y))
        | (Type::Chan(x), Type::Chan(y))
        | (Type::Future(x), Type::Future(y))
        | (Type::Shared(x), Type::Shared(y)) => unify_typaram_best_effort(x, y, tps, sigma),
        (Type::Map(k1, v1), Type::Map(k2, v2)) => {
            unify_typaram_best_effort(k1, k2, tps, sigma);
            unify_typaram_best_effort(v1, v2, tps, sigma);
        }
        (Type::Fn(ps1, r1), Type::Fn(ps2, r2)) => {
            for (x, y) in ps1.iter().zip(ps2.iter()) {
                unify_typaram_best_effort(x, y, tps, sigma);
            }
            unify_typaram_best_effort(r1, r2, tps, sigma);
        }
        (Type::Inst(p1, ps1), Type::Inst(p2, ps2)) if p1 == p2 => {
            for (x, y) in ps1.iter().zip(ps2.iter()) {
                unify_typaram_best_effort(x, y, tps, sigma);
            }
        }
        _ => {}
    }
}

/// 用期望类型 `want` 对齐泛型返回类型 `ret`，把仍缺的类型参数尽力回填进 σ。
/// 与 [`unify_typaram_best_effort`] 一样只做回填、不报错；结构对不上 / 期望是
/// void 时跳过，真正的推断失败仍由 mono 阶段判 E3023。
fn unify_expected_ret(
    ret: &Type,
    want: &Type,
    tps: &[String],
    sigma: &mut HashMap<String, Type>,
) {
    match ret {
        Type::Named(tp) if tps.contains(tp) => {
            if !sigma.contains_key(tp) && !matches!(want, Type::Void) {
                sigma.insert(tp.clone(), want.clone());
            }
        }
        Type::Inst(proto, args) => match want {
            Type::Inst(wproto, wargs) if wproto == proto => {
                for (a, b) in args.iter().zip(wargs.iter()) {
                    unify_expected_ret(a, b, tps, sigma);
                }
            }
            _ => {}
        },
        Type::Array(x) => match want {
            Type::Array(y) => unify_expected_ret(x, y, tps, sigma),
            _ => {}
        },
        Type::Map(k1, v1) => match want {
            Type::Map(k2, v2) => {
                unify_expected_ret(k1, k2, tps, sigma);
                unify_expected_ret(v1, v2, tps, sigma);
            }
            _ => {}
        },
        Type::Ptr(x) => match want {
            Type::Ptr(y) => unify_expected_ret(x, y, tps, sigma),
            _ => {}
        },
        Type::Chan(x) => match want {
            Type::Chan(y) => unify_expected_ret(x, y, tps, sigma),
            _ => {}
        },
        Type::Future(x) => match want {
            Type::Future(y) => unify_expected_ret(x, y, tps, sigma),
            _ => {}
        },
        Type::Shared(x) => match want {
            Type::Shared(y) => unify_expected_ret(x, y, tps, sigma),
            _ => {}
        },
        Type::Fn(ps1, r1) => match want {
            Type::Fn(ps2, r2) => {
                for (a, b) in ps1.iter().zip(ps2.iter()) {
                    unify_expected_ret(a, b, tps, sigma);
                }
                unify_expected_ret(r1, r2, tps, sigma);
            }
            _ => {}
        },
        _ => {}
    }
}

/// 扫描整个程序，收集所有出现过调用点的函数名（`Exp::Call(Name(n), …)`）。
/// 只用于区分「死原型」与「有调用点的原型」，不做类型判定。
fn collect_called_names(prog: &Program) -> HashSet<String> {
    let mut out = HashSet::new();
    for it in &prog.items {
        if let Item::Func(f) = it {
            scan_block_calls(&f.body, &mut out);
        }
    }
    out
}

fn scan_block_calls(b: &Block, out: &mut HashSet<String>) {
    for s in &b.stats {
        scan_stat_calls(s, out);
    }
}

fn scan_stat_calls(s: &Stat, out: &mut HashSet<String>) {
    match s {
        Stat::Local { init, .. } => {
            for e in init {
                scan_exp_calls(e, out);
            }
        }
        Stat::Assign { value, .. } => scan_exp_calls(value, out),
        Stat::Call(e) => scan_exp_calls(e, out),
        Stat::If { arms, els } => {
            for (c, b) in arms {
                scan_exp_calls(c, out);
                scan_block_calls(b, out);
            }
            if let Some(b) = els {
                scan_block_calls(b, out);
            }
        }
        Stat::While { cond, body } => {
            scan_exp_calls(cond, out);
            scan_block_calls(body, out);
        }
        Stat::ForNum { lo, hi, step, body, .. } => {
            scan_exp_calls(lo, out);
            scan_exp_calls(hi, out);
            if let Some(e) = step {
                scan_exp_calls(e, out);
            }
            scan_block_calls(body, out);
        }
        Stat::ForIn { iter, body, .. } => {
            scan_exp_calls(iter, out);
            scan_block_calls(body, out);
        }
        Stat::Return(e) => {
            if let Some(e) = e {
                scan_exp_calls(e, out);
            }
        }
        Stat::Break | Stat::Continue => {}
    }
}

fn scan_exp_calls(e: &Exp, out: &mut HashSet<String>) {
    match e {
        Exp::Call(callee, args) => {
            if let Exp::Name(n) = &**callee {
                out.insert(n.clone());
            }
            scan_exp_calls(callee, out);
            for a in args {
                scan_exp_calls(a, out);
            }
        }
        Exp::Unary(_, x) => scan_exp_calls(x, out),
        Exp::Binary(_, a, b) => {
            scan_exp_calls(a, out);
            scan_exp_calls(b, out);
        }
        Exp::Index(a, i) => {
            scan_exp_calls(a, out);
            scan_exp_calls(i, out);
        }
        Exp::Field(a, _) => scan_exp_calls(a, out),
        Exp::ArrayLit(items) => {
            for x in items {
                scan_exp_calls(x, out);
            }
        }
        Exp::MapLit(entries) => {
            for en in entries {
                if let MapKey::Expr(k) = &en.key {
                    scan_exp_calls(k, out);
                }
                scan_exp_calls(&en.val, out);
            }
        }
        Exp::StructLit(_, _, fields) => {
            for (_, v) in fields {
                scan_exp_calls(v, out);
            }
        }
        Exp::Spawn(_, args) => {
            for a in args {
                scan_exp_calls(a, out);
            }
        }
        Exp::Closure { body, .. } => scan_block_calls(body, out),
        Exp::ChanCtor(_, cap) => scan_exp_calls(cap, out),
        Exp::SharedCtor(_, init) => scan_exp_calls(init, out),
        Exp::Question(x, _) => scan_exp_calls(x, out),
        Exp::Int(_) | Exp::Float(_) | Exp::Str(_) | Exp::Bool(_) | Exp::Name(_) => {}
    }
}

pub fn check(prog: &Program) -> Vec<CkError> {
    let mut ck = Ck::new(prog);
    ck.run();
    ck.errors
}

/// 窄检查：只校验每个 `spawn` 的目标是否为顶层函数。
///
/// 完整类型检查由 [`check`] 承担；`run` 兜底路径按 G2 口径不在解释前强制中止
/// 整条类型检查（内建类型不符等回归网依赖解释档走到运行时再报错），但
/// `spawn` 目标不是顶层函数这一条，解释档 / JIT 档必须在执行前拦下，
/// 与 `lumen check` / `lumen build` 给出同一条 E3013。
///
/// 本函数只做「目标名是否在顶层函数表 / 泛型原型表」这一项判定：
/// 不查类型标注、不查实参签名、不收集其它类型错误，避免把 run 路径既有的
/// 运行时报错口径污染掉。判定分支与 [`check`] 里 `Exp::Spawn` 那条一致。
pub fn check_spawn_targets(prog: &Program) -> Vec<CkError> {
    let mut top: HashSet<String> = HashSet::new();
    let mut generic: HashSet<String> = HashSet::new();
    for item in &prog.items {
        if let Item::Func(f) = item {
            if !f.typarams.is_empty() {
                generic.insert(f.name.clone());
            }
            top.insert(f.name.clone());
        }
    }
    let mut errs: Vec<CkError> = Vec::new();
    for item in &prog.items {
        if let Item::Func(f) = item {
            spawn_check_block(&f.body, &f.name, &top, &generic, &mut errs);
        }
    }
    errs
}

fn spawn_err(fname: &str, code: &'static str, msg: String, pos: Option<crate::token::Pos>) -> CkError {
    let msg = if fname.is_empty() {
        msg
    } else {
        format!("函数 {}: {}", fname, msg)
    };
    CkError { code, msg, pos }
}

fn spawn_check_block(
    b: &Block,
    fname: &str,
    top: &HashSet<String>,
    generic: &HashSet<String>,
    errs: &mut Vec<CkError>,
) {
    for (i, s) in b.stats.iter().enumerate() {
        let pos = b.poss.get(i).copied();
        spawn_check_stat(s, fname, pos, top, generic, errs);
    }
}

fn spawn_check_stat(
    s: &Stat,
    fname: &str,
    pos: Option<crate::token::Pos>,
    top: &HashSet<String>,
    generic: &HashSet<String>,
    errs: &mut Vec<CkError>,
) {
    match s {
        Stat::Local { init, .. } => {
            for e in init {
                spawn_check_exp(e, fname, pos, top, generic, errs);
            }
        }
        Stat::Assign { value, .. } => spawn_check_exp(value, fname, pos, top, generic, errs),
        Stat::Call(e) => spawn_check_exp(e, fname, pos, top, generic, errs),
        Stat::If { arms, els } => {
            for (c, blk) in arms {
                spawn_check_exp(c, fname, pos, top, generic, errs);
                spawn_check_block(blk, fname, top, generic, errs);
            }
            if let Some(e) = els {
                spawn_check_block(e, fname, top, generic, errs);
            }
        }
        Stat::While { cond, body } => {
            spawn_check_exp(cond, fname, pos, top, generic, errs);
            spawn_check_block(body, fname, top, generic, errs);
        }
        Stat::ForNum { lo, hi, step, body, .. } => {
            spawn_check_exp(lo, fname, pos, top, generic, errs);
            spawn_check_exp(hi, fname, pos, top, generic, errs);
            if let Some(st) = step {
                spawn_check_exp(st, fname, pos, top, generic, errs);
            }
            spawn_check_block(body, fname, top, generic, errs);
        }
        Stat::ForIn { iter, body, .. } => {
            spawn_check_exp(iter, fname, pos, top, generic, errs);
            spawn_check_block(body, fname, top, generic, errs);
        }
        Stat::Return(Some(e)) => spawn_check_exp(e, fname, pos, top, generic, errs),
        Stat::Return(None) | Stat::Break | Stat::Continue => {}
    }
}

fn spawn_check_exp(
    e: &Exp,
    fname: &str,
    pos: Option<crate::token::Pos>,
    top: &HashSet<String>,
    generic: &HashSet<String>,
    errs: &mut Vec<CkError>,
) {
    match e {
        Exp::Spawn(name, args) => {
            if generic.contains(name) {
                errs.push(spawn_err(
                    fname,
                    "E3022",
                    format!("泛型函数 {} 尚未实例化（G1 只有骨架，实例化在 G2）", name),
                    pos,
                ));
            } else if !top.contains(name) {
                errs.push(spawn_err(
                    fname,
                    "E3013",
                    format!("spawn 只能作用于顶层函数，{} 不是", name),
                    pos,
                ));
            }
            for a in args {
                spawn_check_exp(a, fname, pos, top, generic, errs);
            }
        }
        Exp::Closure { body, .. } => spawn_check_block(body, fname, top, generic, errs),
        Exp::Unary(_, a) | Exp::SharedCtor(_, a) => {
            spawn_check_exp(a, fname, pos, top, generic, errs)
        }
        Exp::Binary(_, a, b) | Exp::Index(a, b) => {
            spawn_check_exp(a, fname, pos, top, generic, errs);
            spawn_check_exp(b, fname, pos, top, generic, errs);
        }
        Exp::Call(c, args) => {
            spawn_check_exp(c, fname, pos, top, generic, errs);
            for a in args {
                spawn_check_exp(a, fname, pos, top, generic, errs);
            }
        }
        Exp::Field(a, _) => spawn_check_exp(a, fname, pos, top, generic, errs),
        Exp::ArrayLit(items) => {
            for a in items {
                spawn_check_exp(a, fname, pos, top, generic, errs);
            }
        }
        Exp::MapLit(entries) => {
            for en in entries {
                if let MapKey::Expr(k) = &en.key {
                    spawn_check_exp(k, fname, pos, top, generic, errs);
                }
                spawn_check_exp(&en.val, fname, pos, top, generic, errs);
            }
        }
        Exp::StructLit(_, _, fields) => {
            for (_, v) in fields {
                spawn_check_exp(v, fname, pos, top, generic, errs);
            }
        }
        Exp::ChanCtor(_, cap) => spawn_check_exp(cap, fname, pos, top, generic, errs),
        Exp::Question(x, _) => spawn_check_exp(x, fname, pos, top, generic, errs),
        Exp::Int(_) | Exp::Float(_) | Exp::Str(_) | Exp::Bool(_) | Exp::Name(_) => {}
    }
}

struct Ck<'a> {
    prog: &'a Program,
    structs: HashMap<String, Vec<(String, Type)>>,
    funcs: HashMap<String, (Vec<Type>, Type)>,
    externs: HashMap<String, (Vec<Type>, Type)>,
    scopes: Vec<HashMap<String, Type>>,
    ret: Type,
    loop_depth: usize,
    pf_entry: Vec<usize>,
    cur_pos: Option<crate::token::Pos>,
    in_extern: bool,
    fname: String,
    /// G1 骨架：全部结构体名（类型标注的已知名字集合）。
    type_names: Vec<String>,
    /// G1 骨架：当前作用域可见的类型参数名（以 `Type::Named` 占位，不新增类型变量变体）。
    typarams: Vec<String>,
    /// G1 骨架：泛型函数名集合；原型被直接调用即报 E3022。
    generic_funcs: HashSet<String>,
    /// G1 骨架：泛型结构体名集合；原型被当作类型使用即报 E3022。
    generic_structs: HashSet<String>,
    /// G3：泛型结构体原型名 → 类型参数名表，供实例化对齐类型实参。
    generic_typarams: HashMap<String, Vec<String>>,
    /// Wave-19：泛型函数名 → 类型参数名表，供 `check_call` 回填返回类型（只做尽力推断）。
    generic_fn_typarams: HashMap<String, Vec<String>>,
    /// 程序里出现过调用点的函数名集合：从未被调用的「返回位置类型参数」原型仍在
    /// 声明层拦 E3023；被调用的原型能否实例化交给 mono 阶段判定（含期望类型回填）。
    called: HashSet<String>,
    errors: Vec<CkError>,
}

impl<'a> Ck<'a> {
    fn new(prog: &'a Program) -> Self {
        Ck {
            prog,
            structs: HashMap::new(),
            funcs: HashMap::new(),
            externs: HashMap::new(),
            scopes: vec![HashMap::new()],
            ret: Type::Void,
            loop_depth: 0,
            pf_entry: Vec::new(),
            cur_pos: None,
            in_extern: false,
            fname: String::new(),
            type_names: Vec::new(),
            typarams: Vec::new(),
            generic_funcs: HashSet::new(),
            generic_structs: HashSet::new(),
            generic_typarams: HashMap::new(),
            generic_fn_typarams: HashMap::new(),
            called: collect_called_names(prog),
            errors: Vec::new(),
        }
    }

    fn push_err(&mut self, e: CkError) {
        let mut e = e;
        if e.pos.is_none() {
            e.pos = self.cur_pos;
        }
        if !self.fname.is_empty() {
            e.msg = format!("函数 {}: {}", self.fname, e.msg);
        }
        self.errors.push(e);
    }

    // ---------- 作用域 ----------
    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }
    fn pop_scope(&mut self) {
        self.scopes.pop();
    }
    fn declare(&mut self, name: &str, ty: Type) {
        self.scopes.last_mut().unwrap().insert(name.to_string(), ty);
    }
    /// 返回 (类型, 声明所在作用域层号)；层号越小越靠外
    fn lookup_with_depth(&self, name: &str) -> Option<(Type, usize)> {
        for (i, s) in self.scopes.iter().enumerate().rev() {
            if let Some(t) = s.get(name) {
                return Some((t.clone(), i));
            }
        }
        None
    }

    fn lookup(&self, name: &str) -> Option<Type> {
        for s in self.scopes.iter().rev() {
            if let Some(t) = s.get(name) {
                return Some(t.clone());
            }
        }
        None
    }

    // ---------- 入口 ----------
    fn run(&mut self) {
        // 第一遍：收集顶层声明
        for item in &self.prog.items {
            match item {
                Item::Struct(s) => {
                    if self.structs.contains_key(&s.name) {
                        self.errors.push(CkError {
                            code: "E3001",
                            msg: format!("结构体 {} 重复定义", s.name),
                            pos: None,
                        });
                        continue;
                    }
                    if !s.typarams.is_empty() {
                        self.generic_structs.insert(s.name.clone());
                        self.generic_typarams
                            .insert(s.name.clone(), s.typarams.clone());
                    }
                    let fields = s.fields.iter().map(|f| (f.name.clone(), f.ty.clone())).collect();
                    self.structs.insert(s.name.clone(), fields);
                }
                Item::Func(f) => {
                    if self.funcs.contains_key(&f.name) || self.externs.contains_key(&f.name) {
                        self.errors.push(CkError {
                            code: "E3001",
                            msg: format!("函数 {} 重复定义", f.name),
                            pos: None,
                        });
                        continue;
                    }
                    if !f.typarams.is_empty() {
                        self.generic_funcs.insert(f.name.clone());
                        self.generic_fn_typarams
                            .insert(f.name.clone(), f.typarams.clone());
                    }
                    self.funcs.insert(
                        f.name.clone(),
                        (f.params.iter().map(|p| p.ty.clone()).collect(), f.ret.clone()),
                    );
                }
                Item::Extern(e) => {
                    if self.funcs.contains_key(&e.name) || self.externs.contains_key(&e.name) {
                        self.errors.push(CkError {
                            code: "E3001",
                            msg: format!("外部函数 {} 与已有声明重名", e.name),
                            pos: None,
                        });
                        continue;
                    }
                    self.externs.insert(
                        e.name.clone(),
                        (
                            e.params.iter().map(|p| boundary_as_int(&p.ty)).collect(),
                            boundary_as_int(&e.ret),
                        ),
                    );
                }
            }
        }

        // 第二遍：校验所有类型标注里的名字
        self.type_names = self.structs.keys().cloned().collect();
        let names: Vec<String> = self.type_names.clone();
        for item in &self.prog.items {
            match item {
                Item::Struct(s) => {
                    let mut local_names = names.clone();
                    local_names.extend(s.typarams.iter().cloned());
                    for f in &s.fields {
                        self.check_type(&f.ty, &local_names, &format!("结构体 {} 字段 {}", s.name, f.name));
                    }
                }
                Item::Func(f) => {
                    let mut local_names = names.clone();
                    local_names.extend(f.typarams.iter().cloned());
                    for p in &f.params {
                        self.check_type(&p.ty, &local_names, &format!("函数 {} 参数 {}", f.name, p.name));
                    }
                    self.check_type(&f.ret, &local_names, &format!("函数 {} 返回类型", f.name));
                }
                Item::Extern(e) => {
                    self.in_extern = true;
                    for p in &e.params {
                        self.check_type(&p.ty, &names, &format!("extern {} 参数 {}", e.name, p.name));
                        if !ffi_ok(&p.ty) {
                            self.push_err(CkError {
                                code: "E3018",
                                msg: format!(
                                    "extern {} 参数 {}: 跨 FFI 只支持 int/float/bool/string/void，实际 {}",
                                    e.name,
                                    p.name,
                                    ty_str(&p.ty)
                                ),
                                pos: None,
                            });
                        }
                    }
                    self.check_type(&e.ret, &names, &format!("extern {} 返回类型", e.name));
                    if !ffi_ok(&e.ret) {
                        self.push_err(CkError {
                            code: "E3018",
                            msg: format!(
                                "extern {} 返回类型: 跨 FFI 只支持 int/float/bool/string/void，实际 {}",
                                e.name,
                                ty_str(&e.ret)
                            ),
                            pos: None,
                        });
                    }
                    self.in_extern = false;
                }
            }
        }

        // 第三遍：函数体
        for item in &self.prog.items {
            if let Item::Func(f) = item {
                self.check_func(f);
            }
        }
    }

    /// 实例类型 `Proto<args>` 的字段表（按 σ 把原型字段类型里的类型变量替换成实参）。
    /// 原型不是泛型结构体 / 查不到时返回 None。
    fn inst_fields(&self, proto: &str, args: &[Type]) -> Option<Vec<(String, Type)>> {
        let typarams = self.generic_typarams.get(proto)?;
        if typarams.len() != args.len() {
            return None;
        }
        let sigma: HashMap<String, Type> = typarams
            .iter()
            .zip(args.iter())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let fields = self.structs.get(proto)?;
        Some(
            fields
                .iter()
                .map(|(n, t)| (n.clone(), crate::mono::subst_type(t, &sigma)))
                .collect(),
        )
    }

    /// 校验实例类型的类型实参个数；返回 σ（供字段 / 字面量比对使用）。
    fn check_inst_args(&self, proto: &str, args: &[Type], ctx: &str) -> R<HashMap<String, Type>> {
        let Some(typarams) = self.generic_typarams.get(proto) else {
            return err("E3025", format!("{}: 类型 {} 不是泛型结构体，不接受类型实参", ctx, proto));
        };
        if args.len() != typarams.len() {
            return err(
                "E3025",
                format!(
                    "{}: 泛型结构体 {}<{}> 需要 {} 个类型实参，实际给了 {} 个",
                    ctx,
                    proto,
                    typarams.join(","),
                    typarams.len(),
                    args.len()
                ),
            );
        }
        let sigma: HashMap<String, Type> = typarams
            .iter()
            .zip(args.iter())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        Ok(sigma)
    }

    fn check_type(&mut self, t: &Type, names: &[String], ctx: &str) {
        // 边界宽度类型只在 extern 签名里合法
        if !self.in_extern && matches!(t, Type::Int32 | Type::Int64) {
            self.errors.push(CkError {
                code: "E3019",
                msg: format!(
                    "{}: {} 只能出现在 extern 签名里（用于标注 C 侧整数宽度）",
                    ctx,
                    ty_str(t)
                ),
                pos: None,
            });
            return;
        }
        match t {
            Type::Inst(proto, args) => {
                if !self.structs.contains_key(proto) {
                    self.errors.push(CkError {
                        code: "E3008",
                        msg: format!("{}: 未知类型 {}", ctx, proto),
                        pos: None,
                    });
                    return;
                }
                for a in args {
                    self.check_type(a, names, ctx);
                }
                if self.generic_structs.contains(proto) {
                    if let Err(e) = self.check_inst_args(proto, args, ctx) {
                        self.errors.push(e);
                    }
                } else {
                    self.errors.push(CkError {
                        code: "E3025",
                        msg: format!("{}: 类型 {} 不是泛型结构体，不接受类型实参", ctx, proto),
                        pos: None,
                    });
                }
            }
            Type::Named(n) if self.generic_structs.contains(n) => {
                // G1 骨架：泛型结构体原型不能直接当类型用，实例化在 G3。
                self.errors.push(CkError {
                    code: "E3022",
                    msg: format!("{}: 泛型结构体 {} 尚未实例化（G1 只有骨架，实例化在 G3）", ctx, n),
                    pos: None,
                });
            }
            Type::Named(n) if !names.contains(n) && !self.typarams.contains(n) => {
                self.errors.push(CkError {
                    code: "E3008",
                    msg: format!("{}: 未知类型 {}", ctx, n),
                    pos: None,
                });
            }
            Type::Array(x) | Type::Ptr(x) | Type::Chan(x) | Type::Future(x) | Type::Shared(x) => {
                self.check_type(x, names, ctx)
            }
            Type::Map(k, v) => {
                self.check_type(k, names, ctx);
                self.check_type(v, names, ctx);
            }
            Type::Fn(a, r) => {
                for x in a {
                    self.check_type(x, names, ctx);
                }
                self.check_type(r, names, ctx);
            }
            _ => {}
        }
    }

    fn check_func(&mut self, f: &FuncDef) {
        self.fname = f.name.clone();
        self.ret = f.ret.clone();
        self.loop_depth = 0;
        self.scopes = vec![HashMap::new()];
        self.typarams = f.typarams.clone();
        // G2：泛型原型的函数体不在原型层检查——单态化后按具体类型在实例上检查
        // （类型变量 T 此时还是占位具名类型，按原型直接查会把算术/比较全部误报）。
        // 类型参数只出现在返回位置的原型：若从未被调用，属于死原型，声明层仍拦 E3023；
        // 有调用点的原型能否实例化交给 mono 判定（标注局部的期望类型可回填 σ），
        // 推不出的形状 mono 仍报 E3023，口径不变。
        if !f.typarams.is_empty() {
            for tp in &f.typarams {
                let in_params = f.params.iter().any(|p| type_has_name(&p.ty, tp));
                if !in_params && !self.called.contains(&f.name) {
                    self.push_err(CkError {
                        code: "E3023",
                        msg: format!(
                            "泛型函数 {} 的类型参数 {} 只出现在返回位置（或未确定的类型上），无法从实参推断",
                            f.name, tp
                        ),
                        pos: None,
                    });
                }
            }
            self.typarams.clear();
            self.fname.clear();
            return;
        }
        for p in &f.params {
            if p.ty == Type::Void {
                self.push_err(CkError {
                    code: "E3003",
                    msg: format!("参数 {} 不能是 void", p.name),
                    pos: None,
                });
            }
            self.declare(&p.name, p.ty.clone());
        }
        if let Err(e) = self.check_block(&f.body) {
            self.push_err(e);
        }
        self.typarams.clear();
        self.fname.clear();
    }

    fn check_block(&mut self, b: &Block) -> R<()> {
        self.push_scope();
        for (i, s) in b.stats.iter().enumerate() {
            self.cur_pos = b.poss.get(i).copied();
            if let Err(e) = self.check_stat(s) {
                self.push_err(e);
            }
        }
        self.cur_pos = None;
        self.pop_scope();
        Ok(())
    }

    // ---------- 语句 ----------
    fn check_stat(&mut self, s: &Stat) -> R<()> {
        match s {
            Stat::Local { binds, init } => {
                if !init.is_empty() && init.len() != binds.len() {
                    return err(
                        "E3004",
                        format!("声明 {} 个变量但有 {} 个初始值", binds.len(), init.len()),
                    );
                }
                let local_names: Vec<String> = self
                    .type_names
                    .iter()
                    .cloned()
                    .chain(self.typarams.iter().cloned())
                    .collect();
                for (i, b) in binds.iter().enumerate() {
                    // int32/int64 是 extern 专用标注，本地变量先用它就必须报清楚
                    if let Some(w) = &b.ty {
                        if matches!(w, Type::Int32 | Type::Int64) {
                            self.push_err(CkError {
                                code: "E3019",
                                msg: format!(
                                    "局部变量 {}: {} 只能出现在 extern 签名里",
                                    b.name,
                                    ty_str(w)
                                ),
                                pos: None,
                            });
                            continue;
                        }
                        // 标注里的结构体名 / 当前函数类型参数是否合法（泛型结构体原型在此拦下）
                        self.check_type(w, &local_names, &format!("局部变量 {}", b.name));
                    }
                    let ty = if !init.is_empty() {
                        let t = self.check_exp(&init[i], b.ty.as_ref())?;
                        match &b.ty {
                            Some(w) if !self.assignable(w, &t) => {
                                return err(
                                    "E3003",
                                    format!(
                                        "{} 声明为 {}，初始值是 {}",
                                        b.name,
                                        ty_str(w),
                                        ty_str(&t)
                                    ),
                                )
                            }
                            Some(w) => w.clone(),
                            None => t,
                        }
                    } else {
                        match &b.ty {
                            Some(t) => t.clone(),
                            None => {
                                return err(
                                    "E3012",
                                    format!("{} 既没有类型标注也没有初始值，无法推断类型", b.name),
                                )
                            }
                        }
                    };
                    if ty == Type::Void {
                        return err("E3003", format!("{} 不能声明为 void", b.name));
                    }
                    if self.scopes.last().unwrap().contains_key(&b.name) {
                        return err("E3016", format!("同一作用域内 {} 重复声明", b.name));
                    }
                    self.declare(&b.name, ty);
                }
                Ok(())
            }
            Stat::Assign { target, value } => {
                // parfor 体内写外层变量：两个后端语义会分叉（原生是隔离拷贝），直接禁掉
                if let Some(&entry) = self.pf_entry.last() {
                    if let Some((_, d)) = self.lookup_with_depth(&target.base) {
                        if d < entry {
                            return err(
                                "E3017",
                                format!(
                                    "parfor 体内不能改外层变量 {}（跨线程只能走 shared/chan）",
                                    target.base
                                ),
                            );
                        }
                    }
                }
                let want = self.lvalue_type(target)?;
                let got = self.check_exp(value, Some(&want))?;
                if !self.assignable(&want, &got) {
                    return err(
                        "E3003",
                        format!("赋值目标类型 {}，右侧是 {}", ty_str(&want), ty_str(&got)),
                    );
                }
                Ok(())
            }
            Stat::Call(e) => {
                self.check_exp(e, None)?;
                Ok(())
            }
            Stat::If { arms, els } => {
                for (c, b) in arms {
                    let t = self.check_exp(c, Some(&Type::Bool))?;
                    if t != Type::Bool {
                        return err("E3009", format!("if 条件必须是 bool，实际 {}", ty_str(&t)));
                    }
                    self.check_block(b)?;
                }
                if let Some(b) = els {
                    self.check_block(b)?;
                }
                Ok(())
            }
            Stat::While { cond, body } => {
                let t = self.check_exp(cond, Some(&Type::Bool))?;
                if t != Type::Bool {
                    return err("E3009", format!("while 条件必须是 bool，实际 {}", ty_str(&t)));
                }
                self.loop_depth += 1;
                self.check_block(body)?;
                self.loop_depth -= 1;
                Ok(())
            }
            Stat::ForNum {
                var,
                lo,
                hi,
                step,
                body,
                parallel,
            } => {
                for (e, what) in [(lo, "起点"), (hi, "终点")] {
                    let t = self.check_exp(e, Some(&Type::Int))?;
                    if !self.assignable(&Type::Int, &t) {
                        return err(
                            "E3003",
                            format!("for 的{}必须是 int，实际 {}", what, ty_str(&t)),
                        );
                    }
                }
                if let Some(e) = step {
                    let t = self.check_exp(e, Some(&Type::Int))?;
                    if !self.assignable(&Type::Int, &t) {
                        return err("E3003", format!("for 的步长必须是 int，实际 {}", ty_str(&t)));
                    }
                }
                self.push_scope();
                self.declare(var, Type::Int);
                // parfor 体内禁止写外层变量：原生后端是隔离拷贝，改不到外层；
                // 若允许，顺序执行的自举版就会产生不同结果。
                if *parallel {
                    self.pf_entry.push(self.scopes.len());
                }
                self.loop_depth += 1;
                self.check_block(body)?;
                self.loop_depth -= 1;
                if *parallel {
                    self.pf_entry.pop();
                }
                self.pop_scope();
                Ok(())
            }
            Stat::ForIn { vars, iter, body } => {
                let it = self.check_exp(iter, None)?;
                let (k, v) = match &it {
                    Type::Array(x) => (Type::Int, (**x).clone()),
                    Type::Map(a, b) => ((**a).clone(), (**b).clone()),
                    Type::Str => (Type::Int, Type::Str),
                    other => {
                        return err(
                            "E3007",
                            format!("for..in 不能遍历 {}（需要数组或映射）", ty_str(other)),
                        )
                    }
                };
                self.push_scope();
                match vars.len() {
                    1 => self.declare(&vars[0], v),
                    2 => {
                        self.declare(&vars[0], k);
                        self.declare(&vars[1], v);
                    }
                    n => return err("E3004", format!("for..in 最多两个变量，给了 {}", n)),
                }
                self.loop_depth += 1;
                self.check_block(body)?;
                self.loop_depth -= 1;
                self.pop_scope();
                Ok(())
            }
            Stat::Return(e) => {
                let want = self.ret.clone();
                match e {
                    None => {
                        if want != Type::Void {
                            return err(
                                "E3011",
                                format!("函数返回 {}，但这里 return 没有值", ty_str(&want)),
                            );
                        }
                    }
                    Some(e) => {
                        if want == Type::Void {
                            return err("E3011", "void 函数不能返回值".to_string());
                        }
                        let t = self.check_exp(e, Some(&want))?;
                        if !self.assignable(&want, &t) {
                            return err(
                                "E3011",
                                format!("返回类型 {}，实际 {}", ty_str(&want), ty_str(&t)),
                            );
                        }
                    }
                }
                Ok(())
            }
            Stat::Break | Stat::Continue => {
                if self.loop_depth == 0 {
                    return err("E3010", "break/continue 只能出现在循环里".to_string());
                }
                Ok(())
            }
        }
    }

    fn lvalue_type(&mut self, lv: &LValue) -> R<Type> {
        let mut cur = match self.lookup(&lv.base) {
            Some(t) => t,
            None => return err("E3002", format!("未定义的名字 {}", lv.base)),
        };
        for seg in &lv.path {
            match seg {
                PathSeg::Index(e) => {
                    cur = match cur {
                        Type::Array(x) => {
                            self.check_index_ty(&Type::Int, e, "数组")?;
                            (*x).clone()
                        }
                        Type::Map(k, v) => {
                            self.check_index_ty(&k, e, "映射")?;
                            (*v).clone()
                        }
                        Type::Str => return err("E3007", "string 不可修改".to_string()),
                        other => {
                            return err(
                                "E3007",
                                format!("{} 不能用下标访问", ty_str(&other)),
                            )
                        }
                    };
                }
                PathSeg::Field(n) => {
                    cur = match cur {
                        Type::Named(s) => {
                            let fields = self.structs.get(&s).cloned().unwrap_or_default();
                            match fields.iter().find(|(f, _)| f == n) {
                                Some((_, t)) => t.clone(),
                                None => {
                                    return err("E3006", format!("{} 没有字段 {}", s, n));
                                }
                            }
                        }
                        Type::Inst(proto, args) => {
                            let fields = self.inst_fields(&proto, &args).unwrap_or_default();
                            match fields.iter().find(|(f, _)| f == n) {
                                Some((_, t)) => t.clone(),
                                None => {
                                    return err("E3006", format!("{} 没有字段 {}", ty_str(&Type::Inst(proto, args.clone())), n));
                                }
                            }
                        }
                        other => {
                            return err(
                                "E3006",
                                format!("{} 不是结构体，没有字段 {}", ty_str(&other), n),
                            )
                        }
                    };
                }
            }
        }
        Ok(cur)
    }

    fn assignable(&self, want: &Type, got: &Type) -> bool {
        if want == got {
            return true;
        }
        matches!((want, got), (Type::Float, Type::Int))
    }

    // ---------- 表达式 ----------
    fn check_exp(&mut self, e: &Exp, want: Option<&Type>) -> R<Type> {
        match e {
            Exp::Closure { params, ret, body } => {
                self.push_scope();
                let mut ptys = Vec::new();
                for p in params {
                    self.declare(&p.name, p.ty.clone());
                    ptys.push(p.ty.clone());
                }
                let saved_ret = self.ret.clone();
                let saved_loop = self.loop_depth;
                self.ret = ret.clone();
                self.loop_depth = 0;
                let r = self.check_block(body);
                self.ret = saved_ret;
                self.loop_depth = saved_loop;
                self.pop_scope();
                r?;
                Ok(Type::Fn(ptys, Box::new(ret.clone())))
            }
            Exp::Int(_) => Ok(match want {
                Some(Type::Float) => Type::Float,
                _ => Type::Int,
            }),
            Exp::Float(_) => Ok(Type::Float),
            Exp::Str(_) => Ok(Type::Str),
            Exp::Bool(_) => Ok(Type::Bool),
            Exp::Name(n) => match self.lookup(n) {
                Some(t) => Ok(t),
                None => {
                    if self.funcs.contains_key(n) || self.externs.contains_key(n) {
                        err("E3005", format!("函数 {} 不能当作值使用（本语言没有函数值）", n))
                    } else {
                        err("E3002", format!("未定义的名字 {}", n))
                    }
                }
            },
            Exp::Unary(op, x) => match op {
                UnOp::Not => {
                    let t = self.check_exp(x, Some(&Type::Bool))?;
                    if t != Type::Bool {
                        return err("E3003", format!("not 需要 bool，实际 {}", ty_str(&t)));
                    }
                    Ok(Type::Bool)
                }
                UnOp::Neg => {
                    let t = self.check_exp(x, None)?;
                    match t {
                        Type::Int => Ok(Type::Int),
                        Type::Float => Ok(Type::Float),
                        other => err("E3003", format!("取负需要数值，实际 {}", ty_str(&other))),
                    }
                }
                UnOp::Len => {
                    let t = self.check_exp(x, None)?;
                    match t {
                        Type::Array(_) | Type::Map(_, _) | Type::Str => Ok(Type::Int),
                        other => err("E3003", format!("# 不能用于 {}", ty_str(&other))),
                    }
                }
            },
            Exp::Binary(op, a, b) => self.check_binary(*op, a, b, want),
            Exp::Call(callee, args) => self.check_call(callee, args, want),
            Exp::Index(a, i) => {
                let t = self.check_exp(a, None)?;
                match t {
                    Type::Array(x) => {
                        self.check_index_ty(&Type::Int, i, "数组")?;
                        Ok(*x)
                    }
                    Type::Map(k, v) => {
                        self.check_index_ty(&k, i, "映射")?;
                        Ok(*v)
                    }
                    Type::Str => {
                        self.check_index_ty(&Type::Int, i, "string")?;
                        Ok(Type::Int)
                    }
                    other => err("E3007", format!("{} 不能用下标访问", ty_str(&other))),
                }
            }
            Exp::Field(a, n) => {
                let t = self.check_exp(a, None)?;
                match t {
                    Type::Named(s) => {
                        let fields = self.structs.get(&s).cloned().unwrap_or_default();
                        match fields.iter().find(|(f, _)| f == n) {
                            Some((_, t)) => Ok(t.clone()),
                            None => err("E3006", format!("{} 没有字段 {}", s, n)),
                        }
                    }
                    Type::Inst(proto, args) => {
                        let fields = self.inst_fields(&proto, &args).unwrap_or_default();
                        match fields.iter().find(|(f, _)| f == n) {
                            Some((_, t)) => Ok(t.clone()),
                            None => err(
                                "E3006",
                                format!("{} 没有字段 {}", ty_str(&Type::Inst(proto, args.clone())), n),
                            ),
                        }
                    }
                    other => err(
                        "E3006",
                        format!("{} 没有字段 {}（只有结构体有字段）", ty_str(&other), n),
                    ),
                }
            }
            Exp::ArrayLit(items) => {
                let elem_want = match want {
                    Some(Type::Array(x)) => Some((**x).clone()),
                    _ => None,
                };
                let mut elem: Option<Type> = elem_want.clone();
                for it in items {
                    let t = self.check_exp(it, elem.as_ref())?;
                    elem = Some(match elem {
                        None => t,
                        Some(e) => self.unify(&e, &t)?,
                    });
                }
                match elem {
                    Some(t) => Ok(Type::Array(Box::new(t))),
                    None => match elem_want {
                        Some(t) => Ok(Type::Array(Box::new(t))),
                        None => err("E3015", "空数组 [] 需要期望类型才能确定元素类型".to_string()),
                    },
                }
            }
            Exp::MapLit(entries) => {
                let (kw, vw) = match want {
                    Some(Type::Map(k, v)) => (Some((**k).clone()), Some((**v).clone())),
                    _ => (None, None),
                };
                let mut kt = kw.clone();
                let mut vt = vw.clone();
                for en in entries {
                    let t = match &en.key {
                        MapKey::Name(_) => Type::Str,
                        MapKey::Expr(e) => self.check_exp(e, kt.as_ref())?,
                    };
                    kt = Some(match kt {
                        None => t,
                        Some(k0) => self.unify(&k0, &t)?,
                    });
                    let v = self.check_exp(&en.val, vt.as_ref())?;
                    vt = Some(match vt {
                        None => v,
                        Some(v0) => self.unify(&v0, &v)?,
                    });
                }
                match (kt, vt) {
                    (Some(k), Some(v)) => Ok(Type::Map(Box::new(k), Box::new(v))),
                    _ => err("E3015", "空映射 {} 需要期望类型才能确定类型".to_string()),
                }
            }
            Exp::StructLit(proto, args, given) => {
                // 泛型结构体：带类型实参才允许构造；不带实参的裸字面量仍按 G1 口径拦 E3022，
                // 不掉进「字段类型 T 与实际 int 不符」的错文案里。
                if self.generic_structs.contains(proto) {
                    if args.is_empty() {
                        return err(
                            "E3022",
                            format!("泛型结构体 {} 尚未实例化（G1 只有骨架，实例化在 G3）", proto),
                        );
                    }
                    let arg_names = self.type_names.clone();
                    for a in args {
                        self.check_type(a, &arg_names, &format!("结构体字面量 {}", proto));
                    }
                    let sigma = self.check_inst_args(
                        proto,
                        args,
                        &format!("结构体字面量 {}", proto),
                    )?;
                    let fields: Vec<(String, Type)> = match self.structs.get(proto) {
                        Some(f) => f
                            .iter()
                            .map(|(n, t)| (n.clone(), crate::mono::subst_type(t, &sigma)))
                            .collect(),
                        None => return err("E3008", format!("未知结构体 {}", proto)),
                    };
                    for (fname, fexp) in given {
                        let ft = match fields.iter().find(|(f, _)| f == fname) {
                            Some((_, t)) => t.clone(),
                            None => return err("E3006", format!("{} 没有字段 {}", proto, fname)),
                        };
                        let t = self.check_exp(fexp, Some(&ft))?;
                        if !self.assignable(&ft, &t) {
                            return err(
                                "E3003",
                                format!("字段 {} 类型 {}，实际 {}", fname, ty_str(&ft), ty_str(&t)),
                            );
                        }
                    }
                    return Ok(Type::Inst(proto.clone(), args.clone()));
                }
                if !args.is_empty() {
                    return err(
                        "E3025",
                        format!("类型 {} 不是泛型结构体，不接受类型实参", proto),
                    );
                }
                let fields = match self.structs.get(proto) {
                    Some(f) => f.clone(),
                    None => return err("E3008", format!("未知结构体 {}", proto)),
                };
                for (fname, fexp) in given {
                    let ft = match fields.iter().find(|(f, _)| f == fname) {
                        Some((_, t)) => t.clone(),
                        None => return err("E3006", format!("{} 没有字段 {}", proto, fname)),
                    };
                    let t = self.check_exp(fexp, Some(&ft))?;
                    if !self.assignable(&ft, &t) {
                        return err(
                            "E3003",
                            format!("字段 {} 类型 {}，实际 {}", fname, ty_str(&ft), ty_str(&t)),
                        );
                    }
                }
                Ok(Type::Named(proto.clone()))
            }
            Exp::Spawn(name, args) => {
                // G1 骨架：泛型函数原型不能被 spawn，实例化在 G2。
                if self.generic_funcs.contains(name) {
                    return err(
                        "E3022",
                        format!("泛型函数 {} 尚未实例化（G1 只有骨架，实例化在 G2）", name),
                    );
                }
                let sig = match self.funcs.get(name) {
                    Some(s) => s.clone(),
                    None => {
                        return err(
                            "E3013",
                            format!("spawn 只能作用于顶层函数，{} 不是", name),
                        )
                    }
                };
                self.check_args(name, &sig.0, args)?;
                Ok(Type::Future(Box::new(sig.1)))
            }
            Exp::ChanCtor(elem, cap) => {
                let t = self.check_exp(cap, Some(&Type::Int))?;
                if !self.assignable(&Type::Int, &t) {
                    return err("E3003", format!("chan 容量必须是 int，实际 {}", ty_str(&t)));
                }
                if *elem == Type::Void {
                    return err("E3003", "chan 不能装 void".to_string());
                }
                Ok(Type::Chan(Box::new(elem.clone())))
            }
            Exp::SharedCtor(elem, init) => {
                match *elem {
                    Type::Int | Type::Bool => {}
                    _ => {
                        return err(
                            "E3003",
                            format!("shared 只支持 int / bool，实际 {}", ty_str(elem)),
                        )
                    }
                }
                let t = self.check_exp(init, Some(elem))?;
                if !self.assignable(elem, &t) {
                    return err(
                        "E3003",
                        format!("shared 初值类型 {}，实际 {}", ty_str(elem), ty_str(&t)),
                    );
                }
                Ok(Type::Shared(Box::new(elem.clone())))
            }
            Exp::Question(inner, pos) => {
                // 语法层已挡住函数体外的用法；这里是带位置的防御性二次确认
                if self.fname.is_empty() {
                    return Err(CkError {
                        code: "E3020",
                        msg: "`?` 只能出现在函数体内".to_string(),
                        pos: Some(*pos),
                    });
                }
                let t = self.check_exp(inner, want)?;
                let ret = self.ret.clone();
                match ret {
                    Type::Void => {
                        // 过程函数：`?` 等价于提前 `return;`，内层必须是无返回值调用
                        if t != Type::Void {
                            return Err(CkError {
                                code: "E3021",
                                msg: "void 函数里的 `?` 只能作用于无返回值的调用（过程中的 `?` 等价于提前 return）"
                                    .to_string(),
                                pos: Some(*pos),
                            });
                        }
                    }
                    _ => {
                        if !has_natural_zero(&ret) {
                            return Err(CkError {
                                code: "E3020",
                                msg: format!(
                                    "返回类型 {} 没有自然零值，不能使用 `?`（短路时无法构造零值返回）",
                                    ty_str(&ret)
                                ),
                                pos: Some(*pos),
                            });
                        }
                        if !self.assignable(&ret, &t) {
                            return Err(CkError {
                                code: "E3003",
                                msg: format!(
                                    "返回类型 {}，`?` 内层表达式是 {}",
                                    ty_str(&ret),
                                    ty_str(&t)
                                ),
                                pos: Some(*pos),
                            });
                        }
                    }
                }
                Ok(t)
            }
        }
    }

    fn check_index_ty(&mut self, want: &Type, e: &Exp, what: &str) -> R<()> {
        let t = self.check_exp(e, Some(want))?;
        if !self.assignable(want, &t) {
            return err(
                "E3007",
                format!("{} 的下标应为 {}，实际 {}", what, ty_str(want), ty_str(&t)),
            );
        }
        Ok(())
    }

    fn unify(&self, a: &Type, b: &Type) -> R<Type> {
        if a == b {
            return Ok(a.clone());
        }
        match (a, b) {
            (Type::Float, Type::Int) | (Type::Int, Type::Float) => Ok(Type::Float),
            _ => err(
                "E3003",
                format!("类型不一致：{} 与 {}", ty_str(a), ty_str(b)),
            ),
        }
    }

    fn check_binary(&mut self, op: BinOp, a: &Exp, b: &Exp, want: Option<&Type>) -> R<Type> {
        match op {
            BinOp::And | BinOp::Or => {
                for x in [a, b] {
                    let t = self.check_exp(x, Some(&Type::Bool))?;
                    if t != Type::Bool {
                        return err(
                            "E3003",
                            format!("逻辑运算需要 bool，实际 {}", ty_str(&t)),
                        );
                    }
                }
                Ok(Type::Bool)
            }
            BinOp::Eq | BinOp::Ne => {
                let ta = self.check_exp(a, None)?;
                let tb = self.check_exp(b, Some(&ta))?;
                if !self.assignable(&ta, &tb) && !self.assignable(&tb, &ta) {
                    return err(
                        "E3003",
                        format!("{} 与 {} 不能比较", ty_str(&ta), ty_str(&tb)),
                    );
                }
                Ok(Type::Bool)
            }
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                let ta = self.check_exp(a, None)?;
                let tb = self.check_exp(b, Some(&ta))?;
                for t in [&ta, &tb] {
                    if !matches!(t, Type::Int | Type::Float | Type::Str) {
                        return err("E3003", format!("{} 不能比较大小", ty_str(t)));
                    }
                }
                Ok(Type::Bool)
            }
            BinOp::Cat => {
                for x in [a, b] {
                    let t = self.check_exp(x, None)?;
                    if matches!(t, Type::Void | Type::Ptr(_) | Type::Fn(_, _)) {
                        return err("E3003", format!("{} 不能拼接", ty_str(&t)));
                    }
                }
                Ok(Type::Str)
            }
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => {
                let hint = match want {
                    Some(t @ (Type::Int | Type::Float)) => Some(t.clone()),
                    _ => None,
                };
                let ta = self.check_exp(a, hint.as_ref())?;
                let tb = self.check_exp(b, Some(&ta))?;
                let num = |t: &Type| matches!(t, Type::Int | Type::Float);
                if !num(&ta) || !num(&tb) {
                    return err(
                        "E3003",
                        format!("算术运算需要数值，实际 {} 与 {}", ty_str(&ta), ty_str(&tb)),
                    );
                }
                if op == BinOp::Mod && (ta == Type::Float || tb == Type::Float) {
                    return err("E3003", "% 只支持 int".to_string());
                }
                self.unify(&ta, &tb)
            }
        }
    }

    fn check_args(&mut self, name: &str, params: &[Type], args: &[Exp]) -> R<()> {
        if params.len() != args.len() {
            return err(
                "E3004",
                format!(
                    "{} 需要 {} 个实参，给了 {} 个",
                    name,
                    params.len(),
                    args.len()
                ),
            );
        }
        for (i, (p, a)) in params.iter().zip(args).enumerate() {
            let t = self.check_exp(a, Some(p))?;
            if !self.assignable(p, &t) {
                return err(
                    "E3003",
                    format!(
                        "{} 第 {} 个实参应为 {}，实际 {}",
                        name,
                        i + 1,
                        ty_str(p),
                        ty_str(&t)
                    ),
                );
            }
        }
        Ok(())
    }

    fn check_call(&mut self, callee: &Exp, args: &[Exp], want: Option<&Type>) -> R<Type> {
        if let Exp::Name(n) = callee {
            // G2：泛型原型在 mono 阶段按实参类型单态化；这里只宽松检查实参表达式
            // 本身，不做形参可赋值判定（形参类型里还有类型变量占位）。
            //
            // 但**返回类型**不能把类型变量原样交出去：`local x = get(Box<int>{…})` 之后
            // 再写 `x.value`，若把 `T` 当返回类型，字段访问会被判成「T 没有字段 value」
            // （E3006，Wave-19 实测）。这里按实参静态类型做一次**尽力而为**的 σ 推断，
            // 只用于回填返回类型；判不出来就原样返回，不因此报错（真正的推断失败仍由
            // mono 阶段报 E3023，口径不变）。期望类型（标注局部的注解）也参与回填：
            // 类型参数只出现在返回位置的零参构造器，靠返回类型与期望类型对齐补 σ。
            if self.generic_funcs.contains(n) {
                let mut argts = Vec::with_capacity(args.len());
                for a in args {
                    argts.push(self.check_exp(a, None)?);
                }
                let sig = self.funcs.get(n).cloned();
                if let Some((params, ret)) = sig {
                    let mut sigma: HashMap<String, Type> = HashMap::new();
                    if let Some(tps) = self.generic_fn_typarams.get(n).cloned() {
                        for (p, a) in params.iter().zip(argts.iter()) {
                            unify_typaram_best_effort(p, a, &tps, &mut sigma);
                        }
                        if let Some(w) = want {
                            unify_expected_ret(&ret, w, &tps, &mut sigma);
                        }
                        let ret_resolved = crate::mono::subst_type(&ret, &sigma);
                        // 仍未解析的类型参数：出现在返回类型里、σ 又没填上。
                        let missing: Vec<String> = tps
                            .iter()
                            .filter(|tp| !sigma.contains_key(*tp) && type_has_name(&ret_resolved, tp))
                            .cloned()
                            .collect();
                        // 没有期望类型（标注局部注解 / 形参类型等上下文）兜底，实参也推不出：
                        // 与 mono 同口径报 E3023，消灭 check 绿 / build 红分裂。有期望类型
                        // 时走上方回填，交 mono 实例化，不在此处误拦。
                        if !missing.is_empty() && want.is_none() {
                            return err(
                                "E3023",
                                format!(
                                    "泛型函数 {} 的类型参数 {} 无法从实参推断（它只出现在返回位置或未确定的类型上）",
                                    n,
                                    missing.join(",")
                                ),
                            );
                        }
                        return Ok(ret_resolved);
                    }
                    return Ok(ret);
                }
                return Ok(Type::Void);
            }
            // 用户函数 / 外部声明优先于内建：用户定义可遮蔽内建，与解释档、C 后端口径一致。
            if let Some(sig) = self.funcs.get(n).cloned() {
                self.check_args(n, &sig.0, args)?;
                return Ok(sig.1);
            }
            if let Some(sig) = self.externs.get(n).cloned() {
                self.check_args(n, &sig.0, args)?;
                return Ok(sig.1);
            }
            if let Some(Type::Fn(ps, r)) = self.lookup(n) {
                if ps.len() != args.len() {
                    return err(
                        "E3005",
                        format!("{} 需要 {} 个参数，实际 {}", n, ps.len(), args.len()),
                    );
                }
                for (i, (a, p)) in args.iter().zip(ps.iter()).enumerate() {
                    let t = self.check_exp(a, Some(p))?;
                    if !self.assignable(p, &t) {
                        return err(
                            "E3005",
                            format!("{} 第 {} 个参数应为 {}，实际 {}", n, i + 1, ty_str(p), ty_str(&t)),
                        );
                    }
                }
                return Ok(*r);
            }
            // 内建：仅当没有同名用户定义时才参与签名判定
            if let Some(r) = self.check_builtin(n, args)? {
                return Ok(r);
            }
            if self.lookup(n).is_some() {
                return err("E3005", format!("{} 不是函数", n));
            }
            return err("E3002", format!("未定义的函数 {}", n));
        }

        // 结构体字段闭包调用 / 方法调用：先看字段类型，字段本身是 `fn(..) -> ..`
        // 时按闭包调用规则检查；不是 Fn 才继续走 chan/future/shared 的方法派发。
        if let Exp::Field(recv, m) = callee {
            let rt = self.check_exp(recv, None)?;
            if let Some(ft) = self.field_type_of(&rt, m) {
                if let Type::Fn(ps, r) = &ft {
                    return self.check_fn_sig(&**ps, r, args);
                }
            }
            return self.check_method(&rt, m, args);
        }

        let t = self.check_exp(callee, None)?;
        // 数组元素/字段里的闭包：`fs[0](...)`
        if let Type::Fn(ps, r) = &t {
            return self.check_fn_sig(ps, r, args);
        }
        err("E3005", format!("{} 不可调用", ty_str(&t)))
    }

    /// 结构体 `rt` 上名为 `m` 的字段类型；`rt` 不是结构体或字段不存在时返回 None。
    fn field_type_of(&self, rt: &Type, m: &str) -> Option<Type> {
        match rt {
            Type::Named(s) => self
                .structs
                .get(s)
                .cloned()
                .unwrap_or_default()
                .iter()
                .find(|(f, _)| f == m)
                .map(|(_, t)| t.clone()),
            Type::Inst(proto, args) => self
                .inst_fields(proto, args)
                .unwrap_or_default()
                .iter()
                .find(|(f, _)| f == m)
                .map(|(_, t)| t.clone()),
            _ => None,
        }
    }

    /// 闭包/函数值调用的参数个数、参数类型与返回类型检查（与 `Exp::Call` 里
    /// `Type::Fn` 分支共用同一套规则，不另写一套）。
    fn check_fn_sig(&mut self, ps: &[Type], r: &Type, args: &[Exp]) -> R<Type> {
        if ps.len() != args.len() {
            return err(
                "E3005",
                format!("需要 {} 个参数，实际 {}", ps.len(), args.len()),
            );
        }
        for (i, (a, p)) in args.iter().zip(ps.iter()).enumerate() {
            let at = self.check_exp(a, Some(p))?;
            if !self.assignable(p, &at) {
                return err(
                    "E3005",
                    format!(
                        "第 {} 个参数应为 {}，实际 {}",
                        i + 1,
                        ty_str(p),
                        ty_str(&at)
                    ),
                );
            }
        }
        Ok(r.clone())
    }

    fn check_method(&mut self, rt: &Type, m: &str, args: &[Exp]) -> R<Type> {
        match (rt, m) {
            (Type::Chan(elem), "send") => {
                self.arity(m, 1, args.len())?;
                let t = self.check_exp(&args[0], Some(elem))?;
                if !self.assignable(elem, &t) {
                    return err(
                        "E3003",
                        format!("send 需要 {}，实际 {}", ty_str(elem), ty_str(&t)),
                    );
                }
                Ok(Type::Void)
            }
            (Type::Chan(elem), "recv") => {
                self.arity(m, 0, args.len())?;
                Ok((**elem).clone())
            }
            (Type::Chan(_), "close") => {
                self.arity(m, 0, args.len())?;
                Ok(Type::Void)
            }
            (Type::Chan(_), "is_closed") => {
                self.arity(m, 0, args.len())?;
                Ok(Type::Bool)
            }
            (Type::Chan(_), "len") => {
                self.arity(m, 0, args.len())?;
                Ok(Type::Int)
            }
            (Type::Future(t), "get") => {
                self.arity(m, 0, args.len())?;
                Ok((**t).clone())
            }
            (Type::Shared(t), "load") => {
                self.arity(m, 0, args.len())?;
                Ok((**t).clone())
            }
            (Type::Shared(t), "store") => {
                self.arity(m, 1, args.len())?;
                let a = self.check_exp(&args[0], Some(t))?;
                if !self.assignable(t, &a) {
                    return err(
                        "E3003",
                        format!("store 需要 {}，实际 {}", ty_str(t), ty_str(&a)),
                    );
                }
                Ok(Type::Void)
            }
            (Type::Shared(t), "fetch_add") => {
                if **t != Type::Int {
                    return err("E3014", "fetch_add 只存在于 shared[int]".to_string());
                }
                self.arity(m, 1, args.len())?;
                self.check_exp(&args[0], Some(&Type::Int))?;
                Ok(Type::Int)
            }
            (Type::Shared(t), "compare_exchange") => {
                if !matches!(**t, Type::Int | Type::Bool) {
                    return err("E3014", "compare_exchange 只支持 int / bool".to_string());
                }
                self.arity(m, 2, args.len())?;
                self.check_exp(&args[0], Some(t))?;
                self.check_exp(&args[1], Some(t))?;
                Ok(Type::Bool)
            }
            (other, m) => err(
                "E3014",
                format!("{} 没有方法 {}", ty_str(other), m),
            ),
        }
    }

    fn arity(&self, m: &str, want: usize, got: usize) -> R<()> {
        if want == got {
            Ok(())
        } else {
            err(
                "E3004",
                format!("{}() 需要 {} 个实参，给了 {}", m, want, got),
            )
        }
    }

    /// 返回 Some(ret) 表示这是内建函数；None 表示不是内建。
    ///
    /// 「是不是内建」的判定来自 [`crate::builtins`] 表；表内通用的元数与
    /// 参数类型校验由表驱动，下面只保留 receiver 类型需要特判的分支
    /// （`print` 可变参、`len` 多接收者、`push` 数组元素一致性），
    /// 各分支的报错文案与改动前一致。
    fn check_builtin(&mut self, n: &str, args: &[Exp]) -> R<Option<Type>> {
        let sig = match crate::builtins::find(n) {
            Some(s) => s,
            None => return Ok(None),
        };
        let any = |ck: &mut Ck, a: &Exp| ck.check_exp(a, None);
        match n {
            "print" => {
                for a in args {
                    any(self, a)?;
                }
                Ok(Some(Type::Void))
            }
            "len" => {
                self.arity(n, 1, args.len())?;
                let t = any(self, &args[0])?;
                match t {
                    Type::Array(_) | Type::Map(_, _) | Type::Str => Ok(Some(Type::Int)),
                    Type::Chan(_) => Ok(Some(Type::Int)),
                    other => err("E3003", format!("len 不能用于 {}", ty_str(&other))),
                }
            }
            "push" => {
                self.arity(n, 2, args.len())?;
                let t = any(self, &args[0])?;
                match t {
                    Type::Array(x) => {
                        let v = self.check_exp(&args[1], Some(&x))?;
                        if !self.assignable(&x, &v) {
                            return err(
                                "E3003",
                                format!("push 需要 {}，实际 {}", ty_str(&x), ty_str(&v)),
                            );
                        }
                        Ok(Some(Type::Void))
                    }
                    other => err("E3003", format!("push 需要数组，实际 {}", ty_str(&other))),
                }
            }
            _ => {
                // 表驱动通用路径：元数、参数类型、返回类型都读 builtins 表。
                if args.len() < sig.min_args || args.len() > sig.max_args {
                    self.arity(n, sig.min_args, args.len())?;
                }
                for (i, p) in sig.params.iter().enumerate() {
                    let want: Type = match p {
                        crate::builtins::BuiltinTy::Any => {
                            any(self, &args[i])?;
                            continue;
                        }
                        crate::builtins::BuiltinTy::Str => Type::Str,
                        crate::builtins::BuiltinTy::Int => Type::Int,
                        crate::builtins::BuiltinTy::Float => Type::Float,
                        crate::builtins::BuiltinTy::Bool => Type::Bool,
                        crate::builtins::BuiltinTy::ArrayStr => Type::Array(Box::new(Type::Str)),
                        crate::builtins::BuiltinTy::Void => Type::Void,
                    };
                    self.check_exp(&args[i], Some(&want))?;
                }
                Ok(Some(match sig.ret {
                    crate::builtins::BuiltinTy::Any => Type::Void,
                    crate::builtins::BuiltinTy::Int => Type::Int,
                    crate::builtins::BuiltinTy::Float => Type::Float,
                    crate::builtins::BuiltinTy::Bool => Type::Bool,
                    crate::builtins::BuiltinTy::Str => Type::Str,
                    crate::builtins::BuiltinTy::ArrayStr => Type::Array(Box::new(Type::Str)),
                    crate::builtins::BuiltinTy::Void => Type::Void,
                }))
            }
        }
    }
}