//! 解释器的 JIT：把「标量 + 容器」的 Lumen 函数编成机器码。
//!
//! 设计取舍（v3）：
//! - 标量部分与 v2 相同：`int`/`bool`/`float` 走寄存器，调用约定统一成
//!   `extern "C" fn(i64, i64, i64, i64) -> i64`，float 用 f64 位模式塞进 i64。
//! - v3 新增容器子集：`int[]` / `bool[]` / `float[]` / `map[int,int]`。
//!   容器值在机器码里就是一个指针（`jit_rt::JArr` / `JMap`），索引读写**内联**
//!   成「取长度 → 无符号比较 → 取数据指针 → load/store」，只有 `push`、哈希表
//!   探测、越界报错才回调宿主函数。
//! - 容器只在机器码内部流转：解释器把 `Value::Arr` 喂给 JIT 函数时仍然会退回
//!   解释执行（`call_func` 里只接受标量参数），所以不必在边界上做封送。
//!
//! 语义与解释器逐项对齐：越界报错文案、`print` 的 `\t` 分隔、float 打印格式、
//! `map` 缺键取零值、`m[k] = m[k] + d` 的读改写。

use std::collections::{HashMap, HashSet};

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::types::{F64, I8, I64};
use cranelift_codegen::ir::{AbiParam, FuncRef, InstBuilder, MemFlags, UserFuncName, Value};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_codegen::Context;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{FuncId, Linkage, Module};

use crate::ast::*;

/// 机器码入口；`ret_float` 决定返回值按 f64 位模式解释
#[derive(Clone, Copy)]
pub struct Entry {
    pub ptr: *const u8,
    pub nparams: usize,
    pub ret_void: bool,
    pub ret_float: bool,
    /// 返回类型是 bool：机器码里是 i64 0/1，装箱时必须还原成 Value::Bool，
    /// 否则调用方拿到 Int，`if f(x) then` 会报"条件必须是 bool"。
    pub ret_bool: bool,
}

pub struct Jit {
    map: HashMap<String, Entry>,
}

impl Jit {
    pub fn get(&self, name: &str) -> Option<Entry> {
        self.map.get(name).copied()
    }
    pub fn len(&self) -> usize {
        self.map.len()
    }
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ty {
    I,
    /// 布尔：机器层同 I64，只是 print 要打 true/false
    B,
    F,
}

/// 捕获槽的机器种类。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CapTy {
    /// 标量：int / bool / float，env 槽存 8 位位模式
    Reg(Ty),
    /// 捕获另一个已提升闭包：env 槽存内层闭包的 env 指针（8 字节）。
    /// 内层闭包的代码入口在编译期已知（合成函数名），不引入间接调用。
    EnvPtr,
}

/// 容器种类。机器码里一律是 `*mut JArr` / `*mut JMap`（i64 指针）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum KKind {
    ArrI,
    ArrB,
    ArrF,
    MapII,
    /// 结构体数组，参数是 `structs` 表里的下标；每元素 `8 × 字段数` 字节
    ArrS(u32),
}

impl KKind {
    fn esz(self, structs: &[StructDef]) -> i64 {
        match self {
            KKind::ArrB => 1,
            KKind::ArrS(sid) => 8 * structs[sid as usize].fields.len() as i64,
            _ => 8,
        }
    }
    fn elem_ty(self) -> Ty {
        match self {
            KKind::ArrF => Ty::F,
            KKind::ArrB => Ty::B,
            _ => Ty::I,
        }
    }
    fn is_struct(self) -> bool {
        matches!(self, KKind::ArrS(_))
    }
}

/// 变量的机器层类型：标量走寄存器，容器走指针（i64）
#[derive(Clone, PartialEq)]
enum VTy {
    Reg(Ty),
    K(KKind),
    /// 结构体元素指针（`local p = ps[i]` 之后的 p）
    Elem(u32),
    /// 闭包句柄：编译期对应提升出来的合成顶层函数。第二个字段是非空捕获时存放 env
    /// 指针的机器变量（零捕获为 `None`）。句柄不当机器码值使用；只在调用点按名字解析成
    /// 直接调用，env 作为隐藏首参传入。
    FnHandle(String, Option<Variable>),
}

impl VTy {
    fn reg(&self) -> Ty {
        match self {
            VTy::Reg(t) => *t,
            _ => Ty::I,
        }
    }
    fn kind(&self) -> Option<KKind> {
        match self {
            VTy::K(k) => Some(*k),
            _ => None,
        }
    }
    fn elem_sid(&self) -> Option<u32> {
        match self {
            VTy::Elem(s) => Some(*s),
            _ => None,
        }
    }
}

#[derive(Clone)]
struct Var {
    v: Variable,
    t: VTy,
}

fn kind_of_ty(t: &Type, sid: &HashMap<String, u32>) -> Option<KKind> {
    match t {
        Type::Array(b) => match b.as_ref() {
            Type::Int | Type::Int32 | Type::Int64 => Some(KKind::ArrI),
            Type::Bool => Some(KKind::ArrB),
            Type::Float => Some(KKind::ArrF),
            Type::Named(n) => sid.get(n).map(|s| KKind::ArrS(*s)),
            _ => None,
        },
        Type::Map(k, v) => {
            if matches!(**k, Type::Int) && matches!(**v, Type::Int) {
                Some(KKind::MapII)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn is_num_ty(t: &Type) -> bool {
    matches!(
        t,
        Type::Int | Type::Bool | Type::Int32 | Type::Int64 | Type::Float
    )
}

fn ty_of(lumen: &Type) -> Ty {
    match lumen {
        Type::Float => Ty::F,
        Type::Bool => Ty::B,
        _ => Ty::I,
    }
}

/// `atol(getenv("X"))` → 编译期常量（环境变量进程内不变，等价于启动读一次）
fn env_const(e: &Exp) -> Option<i64> {
    let Exp::Call(c, args) = e else { return None };
    let Exp::Name(cn) = c.as_ref() else {
        return None;
    };
    if cn != "atol" || args.len() != 1 {
        return None;
    }
    let Exp::Call(c2, a2) = &args[0] else {
        return None;
    };
    let Exp::Name(c2n) = c2.as_ref() else {
        return None;
    };
    if c2n != "getenv" || a2.len() != 1 {
        return None;
    }
    let Exp::Str(k) = &a2[0] else { return None };
    let key = std::str::from_utf8(k).ok()?;
    std::env::var(key).ok()?.trim().parse::<i64>().ok()
}

/// 允许 JIT 直接调用的宿主导入（`extern fn`）
const EXT_OK: &[&str] = &["clock"];

// ---------------------------------------------------------------- 扫描

/// 内建名名单由 `crate::builtins` 单一来源表派生（仅用于自由变量分类，
/// 不代表 JIT 支持该内建），不在此手抄第二份。

/// 收集一个闭包作用域内绑定的全部名字：形参、体内局部、以及嵌套闭包的形参/局部。
/// `free_vars` 是保守候选集，会把嵌套闭包自己的形参/局部也报出来，
/// 用这张表把它们从「外层捕获」里剔除。
fn bound_set(params: &[Param], body: &Block) -> HashSet<String> {
    let mut s: HashSet<String> = HashSet::new();
    for p in params {
        s.insert(p.name.clone());
    }
    bound_block(body, &mut s);
    s
}

fn bound_block(b: &Block, s: &mut HashSet<String>) {
    for st in &b.stats {
        match st {
            Stat::Local { binds, init } => {
                for bd in binds {
                    s.insert(bd.name.clone());
                }
                for e in init {
                    bound_exp(e, s);
                }
            }
            Stat::Assign { target, value } => {
                bound_exp(value, s);
                for seg in &target.path {
                    if let PathSeg::Index(e) = seg {
                        bound_exp(e, s);
                    }
                }
            }
            Stat::If { arms, els } => {
                for (c, bl) in arms {
                    bound_exp(c, s);
                    bound_block(bl, s);
                }
                if let Some(e) = els {
                    bound_block(e, s);
                }
            }
            Stat::While { cond, body } => {
                bound_exp(cond, s);
                bound_block(body, s);
            }
            Stat::ForNum { var, lo, hi, step, body, .. } => {
                s.insert(var.clone());
                bound_exp(lo, s);
                bound_exp(hi, s);
                if let Some(x) = step {
                    bound_exp(x, s);
                }
                bound_block(body, s);
            }
            Stat::ForIn { vars, iter, body } => {
                for v in vars {
                    s.insert(v.clone());
                }
                bound_exp(iter, s);
                bound_block(body, s);
            }
            Stat::Return(Some(e)) => bound_exp(e, s),
            _ => {}
        }
    }
}

fn bound_exp(e: &Exp, s: &mut HashSet<String>) {
    match e {
        Exp::Closure { params, ret: _, body } => {
            for p in params {
                s.insert(p.name.clone());
            }
            bound_block(body, s);
        }
        Exp::Unary(_, a) => bound_exp(a, s),
        Exp::Binary(_, a, c) => {
            bound_exp(a, s);
            bound_exp(c, s);
        }
        Exp::Index(a, i) => {
            bound_exp(a, s);
            bound_exp(i, s);
        }
        Exp::Field(a, _) => bound_exp(a, s),
        Exp::ArrayLit(v) => {
            for x in v {
                bound_exp(x, s);
            }
        }
        Exp::MapLit(v) => {
            for en in v {
                if let MapKey::Expr(k) = &en.key {
                    bound_exp(k, s);
                }
                bound_exp(&en.val, s);
            }
        }
        Exp::StructLit(_, _, fields) => {
            for (_, v) in fields {
                bound_exp(v, s);
            }
        }
        Exp::Call(c, args) => {
            bound_exp(c, s);
            for a in args {
                bound_exp(a, s);
            }
        }
        Exp::Question(x, _) => bound_exp(x, s),
        _ => {}
    }
}

/// 外层作用域名字的机器层分类：标量可进 env 捕获；容器/未知形状保守退回解释。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum OuterTy {
    Scalar(Ty),
    Container,
}

/// 从外层函数的形参与局部声明推断每个名字的分类。只走直接语句块；嵌套闭包字面量
/// 内部的绑定不进这张表（属于内层作用域，保守处理）。
fn outer_map(f: &FuncDef, sid: &HashMap<String, u32>) -> HashMap<String, OuterTy> {
    let mut m: HashMap<String, OuterTy> = HashMap::new();
    for p in &f.params {
        if is_num_ty(&p.ty) {
            m.insert(p.name.clone(), OuterTy::Scalar(ty_of(&p.ty)));
        } else if kind_of_ty(&p.ty, sid).is_some() {
            m.insert(p.name.clone(), OuterTy::Container);
        }
    }
    collect_outer_block(&f.body, sid, &mut m);
    m
}

fn collect_outer_block(
    b: &Block,
    sid: &HashMap<String, u32>,
    m: &mut HashMap<String, OuterTy>,
) {
    for s in &b.stats {
        match s {
            Stat::Local { binds, init } => {
                for (i, bd) in binds.iter().enumerate() {
                    match &bd.ty {
                        Some(t) if is_num_ty(t) => {
                            m.insert(bd.name.clone(), OuterTy::Scalar(ty_of(t)));
                        }
                        Some(t) if kind_of_ty(t, sid).is_some() => {
                            m.insert(bd.name.clone(), OuterTy::Container);
                        }
                        Some(_) => {}
                        None => {
                            if let Some(st) = init.get(i).and_then(outer_exp_ty) {
                                m.insert(bd.name.clone(), OuterTy::Scalar(st));
                            }
                        }
                    }
                }
                for e in init {
                    collect_outer_exp(e, sid, m);
                }
            }
            Stat::Assign { value, target } => {
                collect_outer_exp(value, sid, m);
                for seg in &target.path {
                    if let PathSeg::Index(e) = seg {
                        collect_outer_exp(e, sid, m);
                    }
                }
            }
            Stat::If { arms, els } => {
                for (c, bl) in arms {
                    collect_outer_exp(c, sid, m);
                    collect_outer_block(bl, sid, m);
                }
                if let Some(bl) = els {
                    collect_outer_block(bl, sid, m);
                }
            }
            Stat::While { cond, body } => {
                collect_outer_exp(cond, sid, m);
                collect_outer_block(body, sid, m);
            }
            Stat::ForNum { var, lo, hi, step, body, .. } => {
                m.insert(var.clone(), OuterTy::Scalar(Ty::I));
                collect_outer_exp(lo, sid, m);
                collect_outer_exp(hi, sid, m);
                if let Some(x) = step {
                    collect_outer_exp(x, sid, m);
                }
                collect_outer_block(body, sid, m);
            }
            Stat::ForIn { vars, iter, body } => {
                for v in vars {
                    m.insert(v.clone(), OuterTy::Scalar(Ty::I));
                }
                collect_outer_exp(iter, sid, m);
                collect_outer_block(body, sid, m);
            }
            Stat::Call(e) => collect_outer_exp(e, sid, m),
            _ => {}
        }
    }
}

fn collect_outer_exp(
    e: &Exp,
    sid: &HashMap<String, u32>,
    m: &mut HashMap<String, OuterTy>,
) {
    match e {
        Exp::Closure { .. } => {} // 内层作用域，不外探
        Exp::Unary(_, a) => collect_outer_exp(a, sid, m),
        Exp::Binary(_, a, c) => {
            collect_outer_exp(a, sid, m);
            collect_outer_exp(c, sid, m);
        }
        Exp::Index(a, i) => {
            collect_outer_exp(a, sid, m);
            collect_outer_exp(i, sid, m);
        }
        Exp::Field(a, _) => collect_outer_exp(a, sid, m),
        Exp::ArrayLit(v) => {
            for x in v {
                collect_outer_exp(x, sid, m);
            }
        }
        Exp::MapLit(v) => {
            for en in v {
                if let MapKey::Expr(k) = &en.key {
                    collect_outer_exp(k, sid, m);
                }
                collect_outer_exp(&en.val, sid, m);
            }
        }
        Exp::StructLit(_, _, fields) => {
            for (_, v) in fields {
                collect_outer_exp(v, sid, m);
            }
        }
        Exp::Call(c, args) => {
            collect_outer_exp(c, sid, m);
            for a in args {
                collect_outer_exp(a, sid, m);
            }
        }
        Exp::Question(x, _) => collect_outer_exp(x, sid, m),
        _ => {}
    }
}

fn outer_exp_ty(e: &Exp) -> Option<Ty> {
    match e {
        Exp::Int(_) => Some(Ty::I),
        Exp::Bool(_) => Some(Ty::B),
        Exp::Float(_) => Some(Ty::F),
        Exp::Unary(_, a) => outer_exp_ty(a),
        _ => None,
    }
}

/// 预扫描：把「零捕获 / 仅标量捕获」闭包提升为合成顶层函数。
///
/// 自由变量候选里，凡不属于顶层函数 / 本程序 extern / 内建名 / 本闭包作用域绑定的：
/// - 外层作用域里是标量（int/bool/float）→ 收进捕获表，按值打包进 env 缓冲区；
/// - 容器 / 字符串 / 结构体 / 查不到 → 本包不提升，外层函数安全退回解释执行。
fn hoist_closures(
    body: &Block,
    top: &HashSet<String>,
    outer: &HashMap<String, OuterTy>,
    synth: &mut HashMap<String, FuncDef>,
    clo_map: &mut HashMap<usize, String>,
    caps_of: &mut HashMap<String, Vec<(String, CapTy)>>,
    handles: &mut HashMap<String, String>,
    seq: &mut u32,
) {
    walk_block(body, top, outer, handles, synth, clo_map, caps_of, seq);
}

fn walk_block(
    b: &Block,
    top: &HashSet<String>,
    outer: &HashMap<String, OuterTy>,
    handles: &mut HashMap<String, String>,
    synth: &mut HashMap<String, FuncDef>,
    clo_map: &mut HashMap<usize, String>,
    caps_of: &mut HashMap<String, Vec<(String, CapTy)>>,
    seq: &mut u32,
) {
    // 句柄作用域按块复制：内层闭包自己绑定的名字不污染外层分类表；
    // 绑定名同时回写到父级登记表（global），供扫描 / 代码生成按名解析。
    let mut h = handles.clone();
    for s in &b.stats {
        walk_stat(s, top, outer, &mut h, handles, synth, clo_map, caps_of, seq);
    }
}

fn walk_stat(
    s: &Stat,
    top: &HashSet<String>,
    outer: &HashMap<String, OuterTy>,
    local: &mut HashMap<String, String>,
    global: &mut HashMap<String, String>,
    synth: &mut HashMap<String, FuncDef>,
    clo_map: &mut HashMap<usize, String>,
    caps_of: &mut HashMap<String, Vec<(String, CapTy)>>,
    seq: &mut u32,
) {
    match s {
        Stat::Local { binds, init } => {
            for (i, bd) in binds.iter().enumerate() {
                if let Some(Exp::Closure { .. }) = init.get(i) {
                    if let Some(name) = hoist_one(
                        &init[i],
                        top,
                        outer,
                        global,
                        synth,
                        clo_map,
                        caps_of,
                        seq,
                    ) {
                        local.insert(bd.name.clone(), name.clone());
                        global.insert(bd.name.clone(), name);
                    }
                    // 闭包体已由 hoist_one 走进合成函数体副本，原表达式不再重复走。
                    continue;
                }
                if let Some(e) = init.get(i) {
                    walk_exp(e, top, outer, global, synth, clo_map, caps_of, seq);
                }
            }
        }
        Stat::Assign { value, target } => {
            walk_exp(value, top, outer, global, synth, clo_map, caps_of, seq);
            for seg in &target.path {
                if let PathSeg::Index(e) = seg {
                    walk_exp(e, top, outer, global, synth, clo_map, caps_of, seq);
                }
            }
        }
        Stat::If { arms, els } => {
            for (c, b) in arms {
                walk_exp(c, top, outer, global, synth, clo_map, caps_of, seq);
                walk_block(b, top, outer, global, synth, clo_map, caps_of, seq);
            }
            if let Some(b) = els {
                walk_block(b, top, outer, global, synth, clo_map, caps_of, seq);
            }
        }
        Stat::While { cond, body } => {
            walk_exp(cond, top, outer, global, synth, clo_map, caps_of, seq);
            walk_block(body, top, outer, global, synth, clo_map, caps_of, seq);
        }
        Stat::ForNum { lo, hi, step, body, .. } => {
            walk_exp(lo, top, outer, global, synth, clo_map, caps_of, seq);
            walk_exp(hi, top, outer, global, synth, clo_map, caps_of, seq);
            if let Some(s) = step {
                walk_exp(s, top, outer, global, synth, clo_map, caps_of, seq);
            }
            walk_block(body, top, outer, global, synth, clo_map, caps_of, seq);
        }
        Stat::Call(e) => walk_exp(e, top, outer, global, synth, clo_map, caps_of, seq),
        _ => {}
    }
}

/// 提升单个闭包字面量为合成顶层函数。
///
/// 地址表以最终 owned AST 为准：外层槽位登记一次，递归走进合成函数体副本再登记
/// 内层槽位；后续扫描 / 代码生成都在这份 owned AST 上操作，指针不再错配。
fn hoist_one(
    e: &Exp,
    top: &HashSet<String>,
    outer: &HashMap<String, OuterTy>,
    global: &mut HashMap<String, String>,
    synth: &mut HashMap<String, FuncDef>,
    clo_map: &mut HashMap<usize, String>,
    caps_of: &mut HashMap<String, Vec<(String, CapTy)>>,
    seq: &mut u32,
) -> Option<String> {
    let Exp::Closure { params, ret, body } = e else {
        return None;
    };
    let bound = bound_set(params, body);
    let free = free_vars(params, body);
    let mut caps: Vec<(String, CapTy)> = Vec::new();
    let mut hoistable = true;
    for n in &free {
        if top.contains(n) || bound.contains(n) {
            continue;
        }
        // 捕获另一个已提升闭包：env 槽存内层闭包的 env 指针。
        if global.contains_key(n) {
            caps.push((n.clone(), CapTy::EnvPtr));
            continue;
        }
        match outer.get(n) {
            Some(OuterTy::Scalar(t)) => caps.push((n.clone(), CapTy::Reg(*t))),
            Some(OuterTy::Container) => {
                hoistable = false;
                break;
            }
            None => {
                hoistable = false;
                break;
            }
        }
    }
    if !hoistable {
        return None;
    }
    let name = format!("__c{}", *seq);
    *seq += 1;
    let def = FuncDef {
        name: name.clone(),
        module: String::new(),
        exported: false,
        params: params.clone(),
        ret: ret.clone(),
        body: body.clone(),
        typarams: Vec::new(),
    };
    clo_map.insert(e as *const Exp as usize, name.clone());
    caps_of.insert(name.clone(), caps);
    // 先递归走进将要入库的函数体副本（本地持有这份副本），登记内层闭包地址；
    // 递归只往 synth 追加新合成函数，不改动当前这份 body。扫描 / 代码生成随后
    // 都读这份 owned 副本，指针地址一致。
    walk_block(
        &def.body,
        top,
        outer,
        global,
        synth,
        clo_map,
        caps_of,
        seq,
    );
    synth.insert(name.clone(), def);
    Some(name)
}

fn walk_exp(
    e: &Exp,
    top: &HashSet<String>,
    outer: &HashMap<String, OuterTy>,
    global: &mut HashMap<String, String>,
    synth: &mut HashMap<String, FuncDef>,
    clo_map: &mut HashMap<usize, String>,
    caps_of: &mut HashMap<String, Vec<(String, CapTy)>>,
    seq: &mut u32,
) {
    match e {
        Exp::Closure { .. } => {
            let _ = hoist_one(e, top, outer, global, synth, clo_map, caps_of, seq);
        }
        Exp::Unary(_, a) => walk_exp(a, top, outer, global, synth, clo_map, caps_of, seq),
        Exp::Binary(_, a, c) => {
            walk_exp(a, top, outer, global, synth, clo_map, caps_of, seq);
            walk_exp(c, top, outer, global, synth, clo_map, caps_of, seq);
        }
        Exp::Index(a, i) => {
            walk_exp(a, top, outer, global, synth, clo_map, caps_of, seq);
            walk_exp(i, top, outer, global, synth, clo_map, caps_of, seq);
        }
        Exp::Field(a, _) => walk_exp(a, top, outer, global, synth, clo_map, caps_of, seq),
        Exp::ArrayLit(v) => {
            for x in v {
                walk_exp(x, top, outer, global, synth, clo_map, caps_of, seq);
            }
        }
        Exp::MapLit(v) => {
            for en in v {
                if let MapKey::Expr(k) = &en.key {
                    walk_exp(k, top, outer, global, synth, clo_map, caps_of, seq);
                }
                walk_exp(&en.val, top, outer, global, synth, clo_map, caps_of, seq);
            }
        }
        Exp::StructLit(_, _, fields) => {
            for (_, v) in fields {
                walk_exp(v, top, outer, global, synth, clo_map, caps_of, seq);
            }
        }
        Exp::Call(c, args) => {
            walk_exp(c, top, outer, global, synth, clo_map, caps_of, seq);
            for a in args {
                walk_exp(a, top, outer, global, synth, clo_map, caps_of, seq);
            }
        }
        Exp::Question(x, _) => walk_exp(x, top, outer, global, synth, clo_map, caps_of, seq),
        _ => {}
    }
}

/// 死入口剔除：收集可 JIT 函数体内被**直接调用**的合成闭包名。
/// 句柄只在 `Call` 的 callee 位置才算被引用；绑定后从未调用的闭包不进集合。
fn collect_refs(
    b: &Block,
    clo_map: &HashMap<usize, String>,
    binds: &HashMap<String, String>,
    handles: &HashMap<String, String>,
    out: &mut HashSet<String>,
) {
    // 块内绑定表随语句顺序累积：后面的 Call 能解析到前面 Local 绑定的句柄；
    // 捕获进来的句柄（env 槽）按程序级 handles 表解析。
    let mut binds = binds.clone();
    for s in &b.stats {
        match s {
            Stat::Local { binds: bd, init } => {
                for (i, bd) in bd.iter().enumerate() {
                    if let Some(Exp::Closure { .. }) = init.get(i) {
                        if let Some(name) = clo_map.get(&(&init[i] as *const Exp as usize)) {
                            binds.insert(bd.name.clone(), name.clone());
                        }
                    }
                }
                for e in init {
                    collect_exp_refs(e, clo_map, &binds, handles, out);
                }
            }
            Stat::Assign { value, target } => {
                collect_exp_refs(value, clo_map, &binds, handles, out);
                for seg in &target.path {
                    if let PathSeg::Index(e) = seg {
                        collect_exp_refs(e, clo_map, &binds, handles, out);
                    }
                }
            }
            Stat::If { arms, els } => {
                for (c, bl) in arms {
                    collect_exp_refs(c, clo_map, &binds, handles, out);
                    collect_refs(bl, clo_map, &binds, handles, out);
                }
                if let Some(bl) = els {
                    collect_refs(bl, clo_map, &binds, handles, out);
                }
            }
            Stat::While { cond, body } => {
                collect_exp_refs(cond, clo_map, &binds, handles, out);
                collect_refs(body, clo_map, &binds, handles, out);
            }
            Stat::ForNum { lo, hi, step, body, .. } => {
                collect_exp_refs(lo, clo_map, &binds, handles, out);
                collect_exp_refs(hi, clo_map, &binds, handles, out);
                if let Some(x) = step {
                    collect_exp_refs(x, clo_map, &binds, handles, out);
                }
                collect_refs(body, clo_map, &binds, handles, out);
            }
            Stat::ForIn { vars: _, iter, body, .. } => {
                collect_exp_refs(iter, clo_map, &binds, handles, out);
                collect_refs(body, clo_map, &binds, handles, out);
            }
            Stat::Return(Some(e)) => collect_exp_refs(e, clo_map, &binds, handles, out),
            Stat::Call(e) => collect_exp_refs(e, clo_map, &binds, handles, out),
            _ => {}
        }
    }
}

fn collect_exp_refs(
    e: &Exp,
    clo_map: &HashMap<usize, String>,
    binds: &HashMap<String, String>,
    handles: &HashMap<String, String>,
    out: &mut HashSet<String>,
) {
    match e {
        Exp::Call(c, args) => {
            if let Exp::Name(n) = c.as_ref() {
                if let Some(synth) = binds.get(n).or_else(|| handles.get(n)) {
                    out.insert(synth.clone());
                }
            }
            // IIFE：闭包字面量直接作被调者，按地址表登记合成函数被引用。
            if let Exp::Closure { .. } = c.as_ref() {
                let key = c.as_ref() as *const Exp as usize;
                if let Some(synth) = clo_map.get(&key) {
                    out.insert(synth.clone());
                }
            }
            collect_exp_refs(c, clo_map, binds, handles, out);
            for a in args {
                collect_exp_refs(a, clo_map, binds, handles, out);
            }
        }
        Exp::Unary(_, a) => collect_exp_refs(a, clo_map, binds, handles, out),
        Exp::Binary(_, a, c) => {
            collect_exp_refs(a, clo_map, binds, handles, out);
            collect_exp_refs(c, clo_map, binds, handles, out);
        }
        Exp::Index(a, i) => {
            collect_exp_refs(a, clo_map, binds, handles, out);
            collect_exp_refs(i, clo_map, binds, handles, out);
        }
        Exp::Field(a, _) => collect_exp_refs(a, clo_map, binds, handles, out),
        Exp::ArrayLit(v) => {
            for x in v {
                collect_exp_refs(x, clo_map, binds, handles, out);
            }
        }
        Exp::MapLit(v) => {
            for en in v {
                if let MapKey::Expr(k) = &en.key {
                    collect_exp_refs(k, clo_map, binds, handles, out);
                }
                collect_exp_refs(&en.val, clo_map, binds, handles, out);
            }
        }
        Exp::StructLit(_, _, fields) => {
            for (_, v) in fields {
                collect_exp_refs(v, clo_map, binds, handles, out);
            }
        }
        Exp::Question(x, _) => collect_exp_refs(x, clo_map, binds, handles, out),
        // 闭包体内的调用归该闭包自己的合成函数收集，不跨作用域解析外层句柄。
        Exp::Closure { .. } => {}
        _ => {}
    }
}

/// 扫描前把合成函数的捕获值登记进 kinds：标量捕获按 Reg 类型，句柄捕获按 FnHandle。
/// 与代码生成 prelude 从 env 槽加载捕获值的约定保持一致。
fn seed_captures(
    kinds: &mut HashMap<String, VTy>,
    caps_of: &HashMap<String, Vec<(String, CapTy)>>,
    handles: &HashMap<String, String>,
    name: &str,
) {
    if let Some(caps) = caps_of.get(name) {
        for (cn, ct) in caps {
            match ct {
                CapTy::Reg(t) => {
                    kinds.insert(cn.clone(), VTy::Reg(*t));
                }
                CapTy::EnvPtr => {
                    if let Some(sb) = handles.get(cn) {
                        kinds.insert(cn.clone(), VTy::FnHandle(sb.clone(), None));
                    }
                }
            }
        }
    }
}

/// 判断一个函数能否整只编成机器码，并收集「哪些变量是容器、是哪种容器」。
///
/// 生成阶段就按这里的结论写代码，所以扫描必须保守：任何拿不准的形状一律判否，
/// 让这个函数留在解释器里。
struct Scan<'a> {
    kinds: HashMap<String, VTy>,
    /// 当前已判定可 JIT 的函数集合（传递闭包迭代中变化）
    all: &'a HashSet<String>,
    /// 程序级名字全集：顶层函数 + extern + 内建；自由变量分类用
    top: &'a HashSet<String>,
    /// 闭包字面量地址 → 合成函数名（预扫描产物）
    clo_map: &'a HashMap<usize, String>,
    /// 合成函数名 → 捕获表（按 env 槽位顺序）
    caps_of: &'a HashMap<String, Vec<(String, CapTy)>>,
    /// 句柄名 → 合成函数名（已提升闭包绑定的程序级登记表）
    handles: &'a HashMap<String, String>,
    sid: &'a HashMap<String, u32>,
    ok: bool,
}

impl<'a> Scan<'a> {
    fn cont(&self, n: &str) -> Option<KKind> {
        self.kinds.get(n).and_then(|t| t.kind())
    }

    /// 闭包能否进机器码：形参/返回只走现有 ABI；未提升（容器捕获/未知形状）的闭包判否；
    /// 提升过的闭包，其自由变量要么是程序级名字，要么在捕获表里。闭包体的局部表不污染外层。
    fn closure_ok(
        &mut self,
        synth: Option<&str>,
        params: &[Param],
        ret: &Type,
        body: &Block,
    ) -> bool {
        let Some(synth) = synth else {
            return false;
        };
        if params.len() > 4 {
            return false;
        }
        if !params
            .iter()
            .all(|p| is_num_ty(&p.ty) || kind_of_ty(&p.ty, self.sid).is_some())
        {
            return false;
        }
        if !(is_num_ty(ret) || matches!(ret, Type::Void)) {
            return false;
        }
        let bound = bound_set(params, body);
        let free = free_vars(params, body);
        let cap_list = self
            .caps_of
            .get(synth)
            .cloned()
            .unwrap_or_default();
        let caps: HashSet<String> = cap_list.iter().map(|(n, _)| n.clone()).collect();
        if free.iter().any(|n| {
            !self.top.contains(n) && !bound.contains(n) && !caps.contains(n)
        }) {
            return false;
        }
        let saved = self.kinds.clone();
        // EnvPtr 捕获：内层闭包句柄在本函数作用域登记成 FnHandle，调用点按合成名解析。
        for (n, ct) in &cap_list {
            if let CapTy::EnvPtr = ct {
                if let Some(sb) = self.handles.get(n) {
                    self.kinds
                        .insert(n.clone(), VTy::FnHandle(sb.clone(), None));
                }
            }
        }
        let ok = self.block(body);
        self.kinds = saved;
        ok
    }

    fn block(&mut self, bl: &Block) -> bool {
        let mut good = true;
        for s in &bl.stats {
            if !self.stat(s) {
                good = false;
            }
        }
        good
    }

    fn stat(&mut self, s: &Stat) -> bool {
        match s {
            Stat::Local { binds, init } => {
                let mut good = true;
                for (i, bd) in binds.iter().enumerate() {
                    let e = init.get(i);
                    // 闭包句柄：登记成句柄，调用点按合成函数名直接解析
                    if let Some(Exp::Closure { params, ret, body }) = e {
                        let key = e.map(|x| x as *const Exp as usize).unwrap_or(0);
                        let synth = self.clo_map.get(&key).cloned();
                        if self.closure_ok(synth.as_deref(), params, ret, body) {
                            self.kinds
                                .insert(bd.name.clone(), VTy::FnHandle(synth.unwrap_or_default(), None));
                        } else {
                            good = false;
                        }
                        continue;
                    }
                    if let Some(k) = bd.ty.as_ref().and_then(|t| kind_of_ty(t, self.sid)) {
                        let ok = matches!(e, Some(Exp::ArrayLit(v)) if v.is_empty())
                            || matches!(e, Some(Exp::MapLit(v)) if v.is_empty());
                        if !ok {
                            good = false;
                        }
                        self.kinds.insert(bd.name.clone(), VTy::K(k));
                        continue;
                    }
                    // 结构体元素引用：`local p = ps[i]` / `local p: P = ps[i]`
                    let mut elem = None;
                    if let Some(Type::Named(n)) = &bd.ty {
                        elem = self.sid.get(n).copied();
                        if elem.is_none() {
                            good = false;
                        }
                    }
                    if elem.is_none() {
                        if let Some(Exp::Index(b, _)) = e {
                            if let Exp::Name(bn) = b.as_ref() {
                                if let Some(KKind::ArrS(x)) = self.cont(bn) {
                                    elem = Some(x);
                                }
                            }
                        }
                    }
                    if let Some(x) = elem {
                        if let Some(e) = e {
                            if !self.exp(e) {
                                good = false;
                            }
                        }
                        self.kinds.insert(bd.name.clone(), VTy::Elem(x));
                        continue;
                    }
                    if let Some(t) = &bd.ty {
                        if !is_num_ty(t) {
                            good = false;
                        }
                    }
                    if let Some(e) = e {
                        if !self.exp(e) {
                            good = false;
                        }
                    }
                }
                good
            }
            Stat::Assign { target, value } => {
                // 闭包句柄不允许被整体重绑（句柄是编译期名字，不是机器码值）
                if matches!(self.kinds.get(&target.base), Some(VTy::FnHandle(..))) {
                    return false;
                }
                if target.path.is_empty() {
                    // 整体赋值：容器变量被重绑就走解释器
                    if self.cont(&target.base).is_some() {
                        return false;
                    }
                    return self.exp(value);
                }
                if target.path.len() != 1 {
                    return false;
                }
                match &target.path[0] {
                    PathSeg::Index(k) => {
                        if self.cont(&target.base).is_none() {
                            return false;
                        }
                        self.exp(k) && self.exp(value)
                    }
                    PathSeg::Field(f) => {
                        // 只允许 `p.x = ...`，且 p 是结构体元素
                        if self.kinds.get(&target.base).and_then(|t| t.elem_sid()).is_none() {
                            return false;
                        }
                        let _ = f;
                        self.exp(value)
                    }
                }
            }
            Stat::If { arms, els } => {
                let mut good = true;
                for (c, b) in arms {
                    if !self.exp(c) || !self.block(b) {
                        good = false;
                    }
                }
                if let Some(b) = els {
                    if !self.block(b) {
                        good = false;
                    }
                }
                good
            }
            Stat::While { cond, body } => self.exp(cond) && self.block(body),
            Stat::ForNum {
                lo,
                hi,
                step,
                body,
                parallel,
                ..
            } => {
                !*parallel
                    && self.exp(lo)
                    && self.exp(hi)
                    && step.as_ref().map(|s| self.exp(s)).unwrap_or(true)
                    && self.block(body)
            }
            Stat::Return(e) => e.as_ref().map(|e| self.exp(e)).unwrap_or(true),
            Stat::Call(e) => self.exp(e),
            _ => false,
        }
    }

    fn exp(&mut self, e: &Exp) -> bool {
        if env_const(e).is_some() {
            return true;
        }
        match e {
            Exp::Int(_) | Exp::Bool(_) | Exp::Float(_) => true,
            // 闭包句柄只允许作为直接调用的 callee；出现在实参/运算/返回等位置一律退回解释
            Exp::Name(n) => match self.kinds.get(n) {
                Some(VTy::FnHandle(..)) => false,
                _ => true,
            },
            Exp::Unary(_, a) => self.exp(a),
            Exp::Binary(op, a, c) => !matches!(op, BinOp::Cat) && self.exp(a) && self.exp(c),
            Exp::Index(b, i) => {
                let Exp::Name(n) = b.as_ref() else { return false };
                self.cont(n).is_some() && self.exp(i)
            }
            Exp::Field(b, _) => {
                let Exp::Name(n) = b.as_ref() else { return false };
                self.kinds.get(n).and_then(|t| t.elem_sid()).is_some()
            }
            Exp::ArrayLit(v) => v.is_empty(),
            Exp::MapLit(v) => v.is_empty(),
            // `?` 短路语义暂不进机器码：含 `?` 的函数整只退回解释执行，保证三档一致
            Exp::Question(..) => false,
            Exp::Closure { params, ret, body } => {
                let key = e as *const Exp as usize;
                let synth = self.clo_map.get(&key).cloned();
                self.closure_ok(synth.as_deref(), params, ret, body)
            }
            Exp::Call(c, args) => {
                // IIFE：闭包字面量直接作为调用的被调者 `(function(…) … end)(args)`。
                if let Exp::Closure { params, ret, body } = c.as_ref() {
                    let key = c.as_ref() as *const Exp as usize;
                    let synth = self.clo_map.get(&key).cloned();
                    return self.closure_ok(synth.as_deref(), params, ret, body)
                        && args.iter().all(|a| self.exp(a));
                }
                // 闭包句柄调用：编译期已知合成函数名
                if let Exp::Name(n) = c.as_ref() {
                    if let Some(VTy::FnHandle(synth, _)) = self.kinds.get(n) {
                        let synth = synth.clone();
                        return self.all.contains(&synth) && args.iter().all(|a| self.exp(a));
                    }
                }
                let Exp::Name(n) = c.as_ref() else { return false };
                if n == "print" {
                    return args.iter().all(|a| self.exp(a));
                }
                if n == "push" {
                    if args.len() != 2 {
                        return false;
                    }
                    let Exp::Name(b) = &args[0] else { return false };
                    let Some(k) = self.cont(b) else { return false };
                    return match (&args[1], k) {
                        (Exp::StructLit(_, _, fields), KKind::ArrS(_)) => {
                            fields.iter().all(|(_, v)| self.exp(v))
                        }
                        (v, _) => self.exp(v),
                    };
                }
                if EXT_OK.contains(&n.as_str()) {
                    return args.iter().all(|a| self.exp(a));
                }
                self.all.contains(n) && args.iter().all(|a| self.exp(a))
            }
            _ => false,
        }
    }
}

struct Ctxg<'a> {
    refs: &'a HashMap<String, FuncRef>,
    /// 可 JIT 函数的返回类型
    ftys: &'a HashMap<String, Ty>,
    /// 当前函数的返回类型
    ret_ty: Ty,
    /// 全部结构体声明（`ArrS(sid)` 用它算字段偏移与宽度）
    structs: &'a [StructDef],
    /// 结构体名 → sid
    sid: &'a HashMap<String, u32>,
    /// 闭包字面量地址 → 合成函数名
    clo_map: &'a HashMap<usize, String>,
    /// 合成函数名 → 捕获表（按 env 槽位顺序）
    caps_of: &'a HashMap<String, Vec<(String, CapTy)>>,
    /// 句柄名 → 合成函数名（当前作用域已提升的闭包绑定）；EnvPtr 捕获解析内层入口用。
    handles: &'a HashMap<String, String>,
    /// 本函数所属源文件 basename 的 NUL 结尾串指针（`CString::into_raw`）；
    /// 0 表示位置不可知，致命出口优雅降级，不带 `[文件:行]` 后缀。
    file_ptr: i64,
}

fn vars_ty(vars: &HashMap<String, Var>) -> HashMap<String, VTy> {
    vars.iter().map(|(k, v)| (k.clone(), v.t.clone())).collect()
}

/// 表达式静态类型（只区分整数域 / 浮点域；容器一律当整数指针）
fn exp_ty(e: &Exp, tys: &HashMap<String, VTy>, cx: &Ctxg) -> Ty {
    if env_const(e).is_some() {
        return Ty::I;
    }
    match e {
        Exp::Float(_) => Ty::F,
        Exp::Bool(_) => Ty::B,
        Exp::Int(_) => Ty::I,
        Exp::Name(n) => tys.get(n).map(|t| t.reg()).unwrap_or(Ty::I),
        Exp::Unary(UnOp::Neg, a) => exp_ty(a, tys, cx),
        Exp::Unary(UnOp::Len, _) => Ty::I,
        Exp::Unary(_, _) => Ty::B,
        Exp::Index(b, _) => match b.as_ref() {
            Exp::Name(n) => match tys.get(n).and_then(|t| t.kind()) {
                Some(KKind::ArrS(_)) => Ty::I,
                Some(k) => k.elem_ty(),
                None => Ty::I,
            },
            _ => Ty::I,
        },
        Exp::Field(b, f) => match b.as_ref() {
            Exp::Name(n) => match tys.get(n).and_then(|t| t.elem_sid()) {
                Some(sid) => cx
                    .structs
                    .get(sid as usize)
                    .and_then(|sd| sd.fields.iter().find(|x| &x.name == f))
                    .map(|x| ty_of(&x.ty))
                    .unwrap_or(Ty::I),
                None => Ty::I,
            },
            _ => Ty::I,
        },
        Exp::Binary(op, a, c) => match op {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => {
                if exp_ty(a, tys, cx) == Ty::F || exp_ty(c, tys, cx) == Ty::F {
                    Ty::F
                } else {
                    Ty::I
                }
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => Ty::B,
            BinOp::And | BinOp::Or => Ty::B,
            _ => Ty::I,
        },
        Exp::Call(c, _) => {
            // IIFE：闭包字面量直接作被调者，返回类型取合成函数的 fty。
            if let Exp::Closure { .. } = c.as_ref() {
                let key = c.as_ref() as *const Exp as usize;
                if let Some(s) = cx.clo_map.get(&key) {
                    return cx.ftys.get(s.as_str()).copied().unwrap_or(Ty::I);
                }
            }
            if let Exp::Name(n) = c.as_ref() {
                if let Some(VTy::FnHandle(s, _)) = tys.get(n) {
                    return cx.ftys.get(s.as_str()).copied().unwrap_or(Ty::I);
                }
                if n == "print" || n == "push" {
                    return Ty::I;
                }
                if n == "clock" {
                    return Ty::I;
                }
                return cx.ftys.get(n).copied().unwrap_or(Ty::I);
            }
            Ty::I
        }
        _ => Ty::I,
    }
}

fn new_var(b: &mut FunctionBuilder, nv: &mut u32, ty: Ty) -> Variable {
    let v = Variable::from_u32(*nv);
    *nv += 1;
    b.declare_var(v, if ty == Ty::F { F64 } else { I64 });
    v
}

fn bitcast(b: &mut FunctionBuilder, to: Ty, v: Value) -> Value {
    if to == Ty::F {
        b.ins().bitcast(F64, MemFlags::new(), v)
    } else {
        b.ins().bitcast(I64, MemFlags::new(), v)
    }
}

/// 物化闭包 env 快照：非空捕获时调用 `__env_new` 分配并按捕获表填槽；
/// 空捕获返回 (None, 0)。返回的 env 变量供后续句柄登记；env 指针值供调用/释放使用。
fn materialize_env(
    b: &mut FunctionBuilder,
    nv: &mut u32,
    vars: &HashMap<String, Var>,
    cx: &Ctxg,
    synth: &str,
) -> (Option<Variable>, Value) {
    let caps = cx.caps_of.get(synth).cloned().unwrap_or_default();
    if caps.is_empty() {
        return (None, b.ins().iconst(I64, 0));
    }
    let var = new_var(b, nv, Ty::I);
    let env_ptr = match cx.refs.get("__env_new").copied() {
        Some(f) => {
            let n = b.ins().iconst(I64, caps.len() as i64);
            let call = b.ins().call(f, &[n]);
            b.inst_results(call)[0]
        }
        None => b.ins().iconst(I64, 0),
    };
    b.def_var(var, env_ptr);
    for (slot, (name, ct)) in caps.iter().enumerate() {
        let bits = match ct {
            CapTy::Reg(t) => {
                let raw = match vars.get(name).cloned() {
                    Some(v) => b.use_var(v.v),
                    None => b.ins().iconst(I64, 0),
                };
                // env 槽统一存 8 位位模式：float 先位转 i64
                if *t == Ty::F {
                    bitcast(b, Ty::I, raw)
                } else {
                    raw
                }
            }
            CapTy::EnvPtr => {
                // 快照内层闭包的 env 指针；内层零捕获句柄存 0。
                match vars.get(name) {
                    Some(Var { t: VTy::FnHandle(_, envv), .. }) => match envv {
                        Some(ev) => b.use_var(*ev),
                        None => b.ins().iconst(I64, 0),
                    },
                    _ => b.ins().iconst(I64, 0),
                }
            }
        };
        b.ins()
            .store(MemFlags::new(), bits, env_ptr, (slot * 8) as i32);
    }
    (Some(var), env_ptr)
}

/// 数值域转换（不是位重解释）
fn coerce(b: &mut FunctionBuilder, v: Value, from: Ty, to: Ty) -> Value {
    let fi = matches!(from, Ty::I | Ty::B);
    let ti = matches!(to, Ty::I | Ty::B);
    if from == to || (fi && ti) {
        v
    } else if to == Ty::F {
        b.ins().fcvt_from_sint(F64, v)
    } else {
        b.ins().fcvt_to_sint_sat(I64, v)
    }
}

// ---------------------------------------------------------------- 容器访问

/// 越界检查：`(u64)idx >= (u64)len` 就调宿主报错并退出。返回 len。
/// `pos` 是出错语句的源码位置，随故障调用实参一并传给宿主（行号直接做立即数，
/// 不写全局；位置不可知时宿主端降级不带 `[文件:行]`）。
fn bounds(b: &mut FunctionBuilder, cx: &Ctxg, base: Value, idx: Value, pos: crate::token::Pos) -> Value {
    let len = b.ins().load(I64, MemFlags::new(), base, 0);
    let bad = b
        .ins()
        .icmp(IntCC::UnsignedGreaterThanOrEqual, idx, len);
    let bb = b.create_block();
    let gb = b.create_block();
    b.ins().brif(bad, bb, &[], gb, &[]);
    b.switch_to_block(bb);
    b.seal_block(bb);
    if let Some(f) = cx.refs.get("__oob").copied() {
        let line = b.ins().iconst(I64, pos.line as i64);
        let file = b.ins().iconst(I64, cx.file_ptr);
        b.ins().call(f, &[idx, len, line, file]);
    }
    let z = b.ins().iconst(I64, 0);
    b.ins().return_(&[z]);
    b.switch_to_block(gb);
    b.seal_block(gb);
    len
}

fn elem_addr(b: &mut FunctionBuilder, base: Value, idx: Value, esz: i64) -> Value {
    let d = b.ins().load(I64, MemFlags::new(), base, 16);
    let off = if esz == 1 {
        idx
    } else {
        let c = b.ins().iconst(I64, esz);
        b.ins().imul(idx, c)
    };
    b.ins().iadd(d, off)
}

fn gen_load_idx(
    b: &mut FunctionBuilder,
    cx: &Ctxg,
    base: Value,
    idx: Value,
    k: KKind,
    esz: i64,
    pos: crate::token::Pos,
) -> Value {
    bounds(b, cx, base, idx, pos);
    let addr = elem_addr(b, base, idx, esz);
    match k {
        KKind::ArrF => b.ins().load(F64, MemFlags::new(), addr, 0),
        KKind::ArrB => {
            let v = b.ins().load(I8, MemFlags::new(), addr, 0);
            b.ins().uextend(I64, v)
        }
        _ => b.ins().load(I64, MemFlags::new(), addr, 0),
    }
}

fn gen_store_idx(
    b: &mut FunctionBuilder,
    cx: &Ctxg,
    base: Value,
    idx: Value,
    k: KKind,
    esz: i64,
    v: Value,
    pos: crate::token::Pos,
) {
    bounds(b, cx, base, idx, pos);
    let addr = elem_addr(b, base, idx, esz);
    match k {
        KKind::ArrF => {
            b.ins().store(MemFlags::new(), v, addr, 0);
        }
        KKind::ArrB => {
            let z = b.ins().iconst(I64, 0);
            let nz = b.ins().icmp(IntCC::NotEqual, v, z);
            let wide = b.ins().uextend(I64, nz);
            let byte = b.ins().ireduce(I8, wide);
            b.ins().store(MemFlags::new(), byte, addr, 0);
        }
        _ => {
            b.ins().store(MemFlags::new(), v, addr, 0);
        }
    }
}

// ---------------------------------------------------------------- 表达式

fn gen_exp(
    b: &mut FunctionBuilder,
    vars: &mut HashMap<String, Var>,
    nv: &mut u32,
    cx: &Ctxg,
    e: &Exp,
    pos: crate::token::Pos,
) -> Value {
    if let Some(k) = env_const(e) {
        return b.ins().iconst(I64, k);
    }
    let tys = vars_ty(vars);
    match e {
        Exp::Int(k) => b.ins().iconst(I64, *k),
        Exp::Float(f) => b.ins().f64const(*f),
        Exp::Bool(v) => b.ins().iconst(I64, if *v { 1 } else { 0 }),
        Exp::Name(n) => match vars.get(n) {
            Some(v) => b.use_var(v.v),
            None => b.ins().iconst(I64, 0),
        },
        Exp::Index(base, idx) => {
            let Exp::Name(n) = base.as_ref() else {
                return b.ins().iconst(I64, 0);
            };
            let Some(bv) = vars.get(n).cloned() else {
                return b.ins().iconst(I64, 0);
            };
            let Some(k) = bv.t.kind() else {
                return b.ins().iconst(I64, 0);
            };
            let base_v = b.use_var(bv.v);
            let it = exp_ty(idx, &tys, cx);
            let raw = gen_exp(b, vars, nv, cx, idx, pos);
            let i = coerce(b, raw, it, Ty::I);
            match k {
                KKind::MapII => {
                    if let Some(f) = cx.refs.get("__mget").copied() {
                        let call = b.ins().call(f, &[base_v, i]);
                        b.inst_results(call)[0]
                    } else {
                        b.ins().iconst(I64, 0)
                    }
                }
                KKind::ArrS(_) => {
                    bounds(b, cx, base_v, i, pos);
                    elem_addr(b, base_v, i, k.esz(cx.structs))
                }
                _ => gen_load_idx(b, cx, base_v, i, k, k.esz(cx.structs), pos),
            }
        }
        Exp::Field(b0, fname) => {
            let Exp::Name(n) = b0.as_ref() else {
                return b.ins().iconst(I64, 0);
            };
            let Some(v) = vars.get(n).cloned() else {
                return b.ins().iconst(I64, 0);
            };
            let Some(sid) = v.t.elem_sid() else {
                return b.ins().iconst(I64, 0);
            };
            let Some(sd) = cx.structs.get(sid as usize) else {
                return b.ins().iconst(I64, 0);
            };
            let Some(k) = sd.fields.iter().position(|x| &x.name == fname) else {
                return b.ins().iconst(I64, 0);
            };
            let ft = ty_of(&sd.fields[k].ty);
            let addr = b.use_var(v.v);
            let off = (k * 8) as i32;
            match ft {
                Ty::F => b.ins().load(F64, MemFlags::new(), addr, off),
                _ => {
                    let raw = b.ins().load(I64, MemFlags::new(), addr, off);
                    if ft == Ty::B {
                        let z = b.ins().iconst(I64, 0);
                        let c = b.ins().icmp(IntCC::NotEqual, raw, z);
                        b.ins().uextend(I64, c)
                    } else {
                        raw
                    }
                }
            }
        }
        Exp::Unary(UnOp::Len, a) => {
            let Exp::Name(n) = a.as_ref() else {
                return b.ins().iconst(I64, 0);
            };
            match vars.get(n).cloned() {
                Some(v) if v.t.kind().is_some() => {
                    let base = b.use_var(v.v);
                    b.ins().load(I64, MemFlags::new(), base, 0)
                }
                _ => b.ins().iconst(I64, 0),
            }
        }
        Exp::Unary(op, a) => {
            let at = exp_ty(a, &tys, cx);
            let x = gen_exp(b, vars, nv, cx, a, pos);
            match op {
                UnOp::Neg => {
                    if at == Ty::F {
                        b.ins().fneg(x)
                    } else {
                        b.ins().ineg(x)
                    }
                }
                _ => {
                    let z = b.ins().iconst(I64, 0);
                    let c = b.ins().icmp(IntCC::Equal, x, z);
                    b.ins().uextend(I64, c)
                }
            }
        }
        Exp::Binary(op, a, c) => {
            let lt = exp_ty(a, &tys, cx);
            let rt = exp_ty(c, &tys, cx);
            let f = lt == Ty::F || rt == Ty::F;
            let x0 = gen_exp(b, vars, nv, cx, a, pos);
            let y0 = gen_exp(b, vars, nv, cx, c, pos);
            let x = coerce(b, x0, lt, if f { Ty::F } else { Ty::I });
            let y = coerce(b, y0, rt, if f { Ty::F } else { Ty::I });
            match op {
                BinOp::Add => {
                    if f {
                        b.ins().fadd(x, y)
                    } else {
                        b.ins().iadd(x, y)
                    }
                }
                BinOp::Sub => {
                    if f {
                        b.ins().fsub(x, y)
                    } else {
                        b.ins().isub(x, y)
                    }
                }
                BinOp::Mul => {
                    if f {
                        b.ins().fmul(x, y)
                    } else {
                        b.ins().imul(x, y)
                    }
                }
                BinOp::Div | BinOp::Mod => {
                    if f {
                        if matches!(op, BinOp::Div) {
                            b.ins().fdiv(x, y)
                        } else if let Some(fr) = cx.refs.get("__fmod").copied() {
                            let call = b.ins().call(fr, &[x, y]);
                            b.inst_results(call)[0]
                        } else {
                            b.ins().fdiv(x, y)
                        }
                    } else {
                        let z = b.ins().iconst(I64, 0);
                        let isz = b.ins().icmp(IntCC::Equal, y, z);
                        let bad = b.create_block();
                        let good = b.create_block();
                        b.ins().brif(isz, bad, &[], good, &[]);
                        b.switch_to_block(bad);
                        b.seal_block(bad);
                        if let Some(fref) = cx.refs.get("__divz").copied() {
                            let is_mod =
                                b.ins().iconst(I64, if matches!(op, BinOp::Mod) { 1 } else { 0 });
                            let line = b.ins().iconst(I64, pos.line as i64);
                            let file = b.ins().iconst(I64, cx.file_ptr);
                            b.ins().call(fref, &[is_mod, line, file]);
                        }
                        let z2 = b.ins().iconst(I64, 0);
                        b.ins().return_(&[z2]);
                        b.switch_to_block(good);
                        b.seal_block(good);
                        if matches!(op, BinOp::Div) {
                            b.ins().sdiv(x, y)
                        } else {
                            b.ins().srem(x, y)
                        }
                    }
                }
                BinOp::And | BinOp::Or => {
                    if matches!(op, BinOp::And) {
                        b.ins().band(x, y)
                    } else {
                        b.ins().bor(x, y)
                    }
                }
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    let cond = if f {
                        let cc = match op {
                            BinOp::Eq => FloatCC::Equal,
                            BinOp::Ne => FloatCC::NotEqual,
                            BinOp::Lt => FloatCC::LessThan,
                            BinOp::Le => FloatCC::LessThanOrEqual,
                            BinOp::Gt => FloatCC::GreaterThan,
                            _ => FloatCC::GreaterThanOrEqual,
                        };
                        b.ins().fcmp(cc, x, y)
                    } else {
                        let cc = match op {
                            BinOp::Eq => IntCC::Equal,
                            BinOp::Ne => IntCC::NotEqual,
                            BinOp::Lt => IntCC::SignedLessThan,
                            BinOp::Le => IntCC::SignedLessThanOrEqual,
                            BinOp::Gt => IntCC::SignedGreaterThan,
                            _ => IntCC::SignedGreaterThanOrEqual,
                        };
                        b.ins().icmp(cc, x, y)
                    };
                    b.ins().uextend(I64, cond)
                }
                BinOp::Cat => x,
            }
        }
        Exp::ArrayLit(_) => {
            // 只有 `local a: int[] = []` 这种空字面量，走 Local 分支创建
            b.ins().iconst(I64, 0)
        }
        Exp::MapLit(_) => b.ins().iconst(I64, 0),
        Exp::Call(c, args) => {
            // IIFE：闭包字面量直接作为调用的被调者 `(function(…) … end)(args)`。
            // 该 env 在调用返回后不再被任何句柄引用，可证明安全 → 调用后立即归还。
            if let Exp::Closure { .. } = c.as_ref() {
                let key = c.as_ref() as *const Exp as usize;
                // 不变量：Scan::exp 的 IIFE 分支要求 `closure_ok(Some(synth), …)` 成立，
                // 而 `closure_ok(None, …)` 直接返回 false —— 所以能走到代码生成的 IIFE
                // 一定在 clo_map 里有合成函数名。这里仍然显式判空：查不到就生成一条
                // **响亮的中止调用**（stderr 报错 + exit 1），绝不静默把调用结果写成 0。
                let synth = match cx.clo_map.get(&key).cloned() {
                    Some(s) if !s.is_empty() => s,
                    _ => {
                        if let Some(f) = cx.refs.get("__iife_bad").copied() {
                            b.ins().call(f, &[]);
                        }
                        return b.ins().iconst(I64, 0);
                    }
                };
                let (envv, env_ptr) = materialize_env(b, nv, vars, cx, &synth);
                let mut vals: Vec<Value> = Vec::new();
                if envv.is_some() {
                    vals.push(env_ptr);
                }
                for a in args {
                    let at = exp_ty(a, &tys, cx);
                    let v = gen_exp(b, vars, nv, cx, a, pos);
                    vals.push(if at == Ty::F { bitcast(b, Ty::I, v) } else { v });
                }
                return match cx.refs.get(&synth).copied() {
                    Some(fref) => {
                        let call = b.ins().call(fref, &vals);
                        let res: Vec<Value> = b.inst_results(call).to_vec();
                        // 调用返回后立即归还 env（仅非空捕获时分配过）；内层被捕获
                        // 闭包的 env 不在此处释放，保守留作泄漏（见设计文档）。
                        if envv.is_some() {
                            if let Some(free) = cx.refs.get("__env_free").copied() {
                                b.ins().call(free, &[env_ptr]);
                            }
                        }
                        if res.is_empty() {
                            b.ins().iconst(I64, 0)
                        } else {
                            let r = res[0];
                            if cx.ftys.get(&synth) == Some(&Ty::F) {
                                bitcast(b, Ty::F, r)
                            } else {
                                r
                            }
                        }
                    }
                    None => {
                        // 合成函数已命名但没注册进 JIT 模块：同样是内部错误，不许静默返回 0。
                        if let Some(f) = cx.refs.get("__iife_bad").copied() {
                            b.ins().call(f, &[]);
                        }
                        b.ins().iconst(I64, 0)
                    }
                };
            }
            // 闭包句柄：编译期解析到合成函数的直接调用；非空捕获时 env 指针作隐藏首参
            let handle = match c.as_ref() {
                Exp::Name(n) => match vars.get(n) {
                    Some(Var { t: VTy::FnHandle(s, envv), .. }) => Some((s.clone(), *envv)),
                    _ => None,
                },
                _ => None,
            };
            if let Some((synth, envv)) = handle {
                let mut vals: Vec<Value> = Vec::new();
                if let Some(ev) = envv {
                    vals.push(b.use_var(ev));
                }
                for a in args {
                    let at = exp_ty(a, &tys, cx);
                    let v = gen_exp(b, vars, nv, cx, a, pos);
                    vals.push(if at == Ty::F { bitcast(b, Ty::I, v) } else { v });
                }
                return match cx.refs.get(&synth).copied() {
                    Some(fref) => {
                        let call = b.ins().call(fref, &vals);
                        let res = b.inst_results(call);
                        if res.is_empty() {
                            b.ins().iconst(I64, 0)
                        } else {
                            let r = res[0];
                            if cx.ftys.get(&synth) == Some(&Ty::F) {
                                bitcast(b, Ty::F, r)
                            } else {
                                r
                            }
                        }
                    }
                    None => b.ins().iconst(I64, 0),
                };
            }
            let Exp::Name(n) = c.as_ref() else {
                return b.ins().iconst(I64, 0);
            };
            // print：逐参数打「值 + \t」，最后换行（与解释器一致）
            if n == "print" {
                let nargs = args.len();
                for (ai, a) in args.iter().enumerate() {
                    let at = exp_ty(a, &tys, cx);
                    let v = gen_exp(b, vars, nv, cx, a, pos);
                    let key = match at {
                        Ty::F => "__pf",
                        Ty::B => "__pb",
                        _ => "__pi",
                    };
                    if let Some(f) = cx.refs.get(key).copied() {
                        b.ins().call(f, &[v]);
                    }
                    if ai + 1 < nargs {
                        if let Some(f) = cx.refs.get("__tab").copied() {
                            b.ins().call(f, &[]);
                        }
                    }
                }
                if let Some(f) = cx.refs.get("__nl").copied() {
                    b.ins().call(f, &[]);
                }
                return b.ins().iconst(I64, 0);
            }
            // push：容器指针 + 值（float[] 先转 f64，bool[] 用 push1）
            if n == "push" && args.len() == 2 {
                let Exp::Name(bn) = &args[0] else {
                    return b.ins().iconst(I64, 0);
                };
                let Some(bv) = vars.get(bn).cloned() else {
                    return b.ins().iconst(I64, 0);
                };
                let Some(k) = bv.t.kind() else {
                    return b.ins().iconst(I64, 0);
                };
                let base = b.use_var(bv.v);
                if let (KKind::ArrS(sid), Exp::StructLit(_, _, fields)) = (k, &args[1]) {
                    let Some(sd) = cx.structs.get(sid as usize) else {
                        return b.ins().iconst(I64, 0);
                    };
                    let addr = match cx.refs.get("__alloc1").copied() {
                        Some(f) => {
                            let call = b.ins().call(f, &[base]);
                            b.inst_results(call)[0]
                        }
                        None => b.ins().iconst(I64, 0),
                    };
                    for (fname, fe) in fields {
                        let Some(ci) = sd.fields.iter().position(|x| &x.name == fname) else {
                            continue;
                        };
                        let ft = ty_of(&sd.fields[ci].ty);
                        let et = exp_ty(fe, &tys, cx);
                        let raw = gen_exp(b, vars, nv, cx, fe, pos);
                        let v = coerce(b, raw, et, ft);
                        b.ins().store(MemFlags::new(), v, addr, (ci * 8) as i32);
                    }
                    return b.ins().iconst(I64, 0);
                }
                let at = exp_ty(&args[1], &tys, cx);
                let raw = gen_exp(b, vars, nv, cx, &args[1], pos);
                let key = match k {
                    KKind::ArrB => "__push1",
                    KKind::ArrF => "__push8",
                    _ => "__push8",
                };
                let v = match k {
                    KKind::ArrF => {
                        let fv = coerce(b, raw, at, Ty::F);
                        bitcast(b, Ty::I, fv)
                    }
                    KKind::ArrB => {
                        let iv = coerce(b, raw, at, Ty::I);
                        iv
                    }
                    _ => coerce(b, raw, at, Ty::I),
                };
                if let Some(f) = cx.refs.get(key).copied() {
                    b.ins().call(f, &[base, v]);
                }
                return b.ins().iconst(I64, 0);
            }
            // 宿主导入：clock()
            if n == "clock" && args.is_empty() {
                if let Some(f) = cx.refs.get("__clock").copied() {
                    let call = b.ins().call(f, &[]);
                    return b.inst_results(call)[0];
                }
                return b.ins().iconst(I64, 0);
            }
            let mut vals = Vec::new();
            for a in args {
                let at = exp_ty(a, &tys, cx);
                let v = gen_exp(b, vars, nv, cx, a, pos);
                // 统一 i64 ABI：float 走位模式
                vals.push(if at == Ty::F { bitcast(b, Ty::I, v) } else { v });
            }
            match cx.refs.get(n).copied() {
                Some(fref) => {
                    let call = b.ins().call(fref, &vals);
                    let res = b.inst_results(call);
                    if res.is_empty() {
                        b.ins().iconst(I64, 0)
                    } else {
                        let r = res[0];
                        if cx.ftys.get(n) == Some(&Ty::F) {
                            bitcast(b, Ty::F, r)
                        } else {
                            r
                        }
                    }
                }
                None => b.ins().iconst(I64, 0),
            }
        }
        _ => b.ins().iconst(I64, 0),
    }
}

/// 归还 env 句柄（块退出 / return 路径上调用）。
///
/// 安全前提：能走到代码生成的「绑定后按名调用」闭包，已在 Scan 阶段被约束在当前
/// 词法块内——句柄不许进容器 / 跨函数传参 / 作返回值 / 整体重绑，也不许出现在
/// 调用位置以外的表达式里（逃逸形状整只退回解释，JIT 不物化 env）。因此块结束时
/// 已没有任何句柄引用这块 env，此刻归还可证安全；内层被捕获闭包的 env 仍按保守
/// 策略不在此处释放（与 IIFE 既有实现一致）。
fn free_owned_envs(b: &mut FunctionBuilder, cx: &Ctxg, owned: &[Variable]) {
    let Some(free) = cx.refs.get("__env_free").copied() else {
        return;
    };
    for ev in owned.iter().rev() {
        let ptr = b.use_var(*ev);
        b.ins().call(free, &[ptr]);
    }
}

/// 返回 true 表示这个块已经以 return 收尾
///
/// `stack` 是当前函数内按绑定顺序累积的 env 句柄栈：块落到底只归还本块绑定的
/// 后缀切片；块内 `return` 提前出函数时，归还栈上目前绑定的全部 env（外层 + 本块）。
fn gen_block(
    b: &mut FunctionBuilder,
    vars: &mut HashMap<String, Var>,
    nv: &mut u32,
    cx: &Ctxg,
    stmts: &Block,
    stack: &mut Vec<Variable>,
) -> bool {
    let start = stack.len();
    let mut term = false;
    for (s, pos) in stmts.stats.iter().zip(stmts.poss.iter()) {
        if term {
            let dead = b.create_block();
            b.switch_to_block(dead);
            b.seal_block(dead);
            term = false;
        }
        term = gen_stat(b, vars, nv, cx, s, *pos, stack);
    }
    if term {
        // 提前 return：栈上 env 已由 Return 分支在 return_ 前统一归还；这里只做
        // 代码gen 元数据回退，不重复插桩。
        stack.truncate(start);
    } else {
        free_owned_envs(b, cx, &stack[start..]);
        stack.truncate(start);
    }
    term
}

fn gen_stat(
    b: &mut FunctionBuilder,
    vars: &mut HashMap<String, Var>,
    nv: &mut u32,
    cx: &Ctxg,
    s: &Stat,
    pos: crate::token::Pos,
    stack: &mut Vec<Variable>,
) -> bool {
    match s {
        Stat::Local { binds, init } => {
            for (i, bd) in binds.iter().enumerate() {
                // 闭包句柄：零捕获不物化机器码值；非空捕获在这一刻按值打包 env 快照
                if let Some(Exp::Closure { .. }) = init.get(i) {
                    let key = &init[i] as *const Exp as usize;
                    let synth = cx.clo_map.get(&key).cloned().unwrap_or_default();
                    let (envv, _env_ptr) = materialize_env(b, nv, vars, cx, &synth);
                    if let Some(ev) = envv {
                        stack.push(ev);
                    }
                    // 零捕获时 envv 为 None，仍为句柄名声明一个占位变量（沿用原行为）。
                    let var = envv.unwrap_or_else(|| new_var(b, nv, Ty::I));
                    vars.insert(bd.name.clone(), Var { v: var, t: VTy::FnHandle(synth, envv) });
                    continue;
                }
                let tys = vars_ty(vars);
                if let Some(k) = bd.ty.as_ref().and_then(|t| kind_of_ty(t, cx.sid)) {
                    // 容器：新建一个 JArr / JMap
                    let var = new_var(b, nv, Ty::I);
                    let ptr = match k {
                        KKind::MapII => match cx.refs.get("__mapnew").copied() {
                            Some(f) => {
                                let call = b.ins().call(f, &[]);
                                b.inst_results(call)[0]
                            }
                            None => b.ins().iconst(I64, 0),
                        },
                        _ => match cx.refs.get("__arrnew").copied() {
                            Some(f) => {
                                let esz = b.ins().iconst(I64, k.esz(cx.structs));
                                let call = b.ins().call(f, &[esz]);
                                b.inst_results(call)[0]
                            }
                            None => b.ins().iconst(I64, 0),
                        },
                    };
                    b.def_var(var, ptr);
                    vars.insert(bd.name.clone(), Var { v: var, t: VTy::K(k) });
                    continue;
                }
                // 结构体元素引用：`local p = ps[i]`
                let mut esid = None;
                if let Some(Type::Named(n)) = &bd.ty {
                    esid = cx.sid.get(n).copied();
                }
                if esid.is_none() {
                    if let Some(Exp::Index(bb, _)) = init.get(i) {
                        if let Exp::Name(bn) = bb.as_ref() {
                            if let Some(vv) = vars.get(bn) {
                                if let Some(KKind::ArrS(x)) = vv.t.kind() {
                                    esid = Some(x);
                                }
                            }
                        }
                    }
                }
                if let Some(x) = esid {
                    let var = new_var(b, nv, Ty::I);
                    let v = gen_exp(b, vars, nv, cx, &init[i], pos);
                    b.def_var(var, v);
                    vars.insert(bd.name.clone(), Var { v: var, t: VTy::Elem(x) });
                    continue;
                }
                let et = match &bd.ty {
                    Some(t) => ty_of(t),
                    None => init
                        .get(i)
                        .map(|e| exp_ty(e, &tys, cx))
                        .unwrap_or(Ty::I),
                };
                let var = new_var(b, nv, et);
                let v = if i < init.len() {
                    let xt = exp_ty(&init[i], &tys, cx);
                    let raw = gen_exp(b, vars, nv, cx, &init[i], pos);
                    coerce(b, raw, xt, et)
                } else if et == Ty::F {
                    b.ins().f64const(0.0)
                } else {
                    b.ins().iconst(I64, 0)
                };
                b.def_var(var, v);
                vars.insert(
                    bd.name.clone(),
                    Var {
                        v: var,
                        t: VTy::Reg(et),
                    },
                );
            }
            false
        }
        Stat::Assign { target, value } => {
            let tys = vars_ty(vars);
            let tv = vars.get(&target.base).map(|x| x.t.clone()).unwrap_or(VTy::Reg(Ty::I));
            // 容器元素写
            if let Some(k) = tv.kind() {
                if let Some(PathSeg::Index(ix)) = target.path.first() {
                    let Some(bv) = vars.get(&target.base).cloned() else {
                        return false;
                    };
                    let base = b.use_var(bv.v);
                    let it = exp_ty(ix, &tys, cx);
                    let raw_i = gen_exp(b, vars, nv, cx, ix, pos);
                    let i = coerce(b, raw_i, it, Ty::I);
                    match k {
                        KKind::MapII => {
                            // m[k] = m[k] + d → 单次探测
                            let mut done = false;
                            if let Exp::Binary(BinOp::Add, l, r) = value {
                                if let Exp::Index(lb, li) = l.as_ref() {
                                    if matches!(lb.as_ref(), Exp::Name(bn) if bn == &target.base)
                                        && li.as_ref() == ix
                                    {
                                        let rt = exp_ty(r, &tys, cx);
                                        let rv = gen_exp(b, vars, nv, cx, r, pos);
                                        let d = coerce(b, rv, rt, Ty::I);
                                        if let Some(f) = cx.refs.get("__mincr").copied() {
                                            b.ins().call(f, &[base, i, d]);
                                            done = true;
                                        }
                                    }
                                }
                            }
                            if !done {
                                let vt = exp_ty(value, &tys, cx);
                                let vv = gen_exp(b, vars, nv, cx, value, pos);
                                let v = coerce(b, vv, vt, Ty::I);
                                if let Some(f) = cx.refs.get("__mset").copied() {
                                    b.ins().call(f, &[base, i, v]);
                                }
                            }
                        }
                        _ => {
                            let et = k.elem_ty();
                            let vt = exp_ty(value, &tys, cx);
                            let vv = gen_exp(b, vars, nv, cx, value, pos);
                            let v = coerce(b, vv, vt, et);
                            gen_store_idx(b, cx, base, i, k, k.esz(cx.structs), v, pos);
                        }
                    }
                    return false;
                }
            }
            // p.x = v（结构体元素字段写）
            if let Some(sid) = tv.elem_sid() {
                if let Some(PathSeg::Field(fname)) = target.path.first() {
                    let Some(vr) = vars.get(&target.base).cloned() else {
                        return false;
                    };
                    let Some(sd) = cx.structs.get(sid as usize) else {
                        return false;
                    };
                    let Some(ci) = sd.fields.iter().position(|x| &x.name == fname) else {
                        return false;
                    };
                    let ft = ty_of(&sd.fields[ci].ty);
                    let xt = exp_ty(value, &tys, cx);
                    let raw = gen_exp(b, vars, nv, cx, value, pos);
                    let v = coerce(b, raw, xt, ft);
                    let addr = b.use_var(vr.v);
                    b.ins().store(MemFlags::new(), v, addr, (ci * 8) as i32);
                    return false;
                }
            }
            let vt = tv.reg();
            let xt = exp_ty(value, &tys, cx);
            let raw = gen_exp(b, vars, nv, cx, value, pos);
            let v = coerce(b, raw, xt, vt);
            if let Some(vr) = vars.get(&target.base).cloned() {
                b.def_var(vr.v, v);
            }
            false
        }
        Stat::If { arms, els } => {
            let join = b.create_block();
            for (cond, body) in arms {
                let then_b = b.create_block();
                let next = b.create_block();
                let cv = gen_exp(b, vars, nv, cx, cond, pos);
                let z = b.ins().iconst(I64, 0);
                let c = b.ins().icmp(IntCC::NotEqual, cv, z);
                b.ins().brif(c, then_b, &[], next, &[]);
                b.switch_to_block(then_b);
                b.seal_block(then_b);
                let t = gen_block(b, vars, nv, cx, body, stack);
                if !t {
                    b.ins().jump(join, &[]);
                }
                b.switch_to_block(next);
                b.seal_block(next);
            }
            if let Some(body) = els {
                let t = gen_block(b, vars, nv, cx, body, stack);
                if !t {
                    b.ins().jump(join, &[]);
                }
            } else {
                b.ins().jump(join, &[]);
            }
            b.seal_block(join);
            b.switch_to_block(join);
            false
        }
        Stat::While { cond, body } => {
            let header = b.create_block();
            let body_b = b.create_block();
            let exit = b.create_block();
            b.ins().jump(header, &[]);
            b.switch_to_block(header);
            let cv = gen_exp(b, vars, nv, cx, cond, pos);
            let z = b.ins().iconst(I64, 0);
            let c = b.ins().icmp(IntCC::NotEqual, cv, z);
            b.ins().brif(c, body_b, &[], exit, &[]);
            b.switch_to_block(body_b);
            b.seal_block(body_b);
            let t = gen_block(b, vars, nv, cx, body, stack);
            if !t {
                b.ins().jump(header, &[]);
            }
            b.seal_block(header);
            b.switch_to_block(exit);
            b.seal_block(exit);
            false
        }
        Stat::ForNum {
            var,
            lo,
            hi,
            step,
            body,
            ..
        } => {
            let tys0 = vars_ty(vars);
            let ivar = new_var(b, nv, Ty::I);
            let lt = exp_ty(lo, &tys0, cx);
            let lo_v = gen_exp(b, vars, nv, cx, lo, pos);
            let lv = coerce(b, lo_v, lt, Ty::I);
            b.def_var(ivar, lv);
            vars.insert(
                var.clone(),
                Var {
                    v: ivar,
                    t: VTy::Reg(Ty::I),
                },
            );
            let step_v = new_var(b, nv, Ty::I);
            match step {
                Some(s) => {
                    let st = exp_ty(s, &tys0, cx);
                    let raw = gen_exp(b, vars, nv, cx, s, pos);
                    let sv = coerce(b, raw, st, Ty::I);
                    b.def_var(step_v, sv);
                }
                None => {
                    let one = b.ins().iconst(I64, 1);
                    b.def_var(step_v, one);
                }
            }
            let header = b.create_block();
            let body_b = b.create_block();
            let exit = b.create_block();
            b.ins().jump(header, &[]);
            b.switch_to_block(header);
            let cur = b.use_var(ivar);
            let ht = exp_ty(hi, &tys0, cx);
            let hv0 = gen_exp(b, vars, nv, cx, hi, pos);
            let hv = coerce(b, hv0, ht, Ty::I);
            let c = b.ins().icmp(IntCC::SignedLessThanOrEqual, cur, hv);
            b.ins().brif(c, body_b, &[], exit, &[]);
            b.switch_to_block(body_b);
            b.seal_block(body_b);
            let t = gen_block(b, vars, nv, cx, body, stack);
            if !t {
                let cur2 = b.use_var(ivar);
                let st = b.use_var(step_v);
                let nvv = b.ins().iadd(cur2, st);
                b.def_var(ivar, nvv);
                b.ins().jump(header, &[]);
            }
            b.seal_block(header);
            b.switch_to_block(exit);
            b.seal_block(exit);
            false
        }
        Stat::Call(e) => {
            gen_exp(b, vars, nv, cx, e, pos);
            false
        }
        Stat::Return(e) => {
            let tys = vars_ty(vars);
            let (raw, xt) = match e {
                Some(e) => {
                    let xt = exp_ty(e, &tys, cx);
                    (gen_exp(b, vars, nv, cx, e, pos), xt)
                }
                None => (b.ins().iconst(I64, 0), Ty::I),
            };
            let v = coerce(b, raw, xt, cx.ret_ty);
            let v = if cx.ret_ty == Ty::F {
                bitcast(b, Ty::I, v)
            } else {
                v
            };
            // return 提前出函数：归还栈上目前绑定的全部 env（外层块 + 本块），再返回。
            free_owned_envs(b, cx, stack);
            b.ins().return_(&[v]);
            true
        }
        _ => false,
    }
}

/// JIT 版 print(int)：宿主直接写 stdout
extern "C" fn jit_print(v: i64) {
    use std::io::Write;
    let mut o = std::io::stdout();
    let _ = writeln!(o, "{}", v);
    let _ = o.flush();
}

/// JIT 版 print(float)：格式必须与解释器 `fmt_float` 一致，否则校验和会对不上
extern "C" fn jit_printf(v: f64) {
    use std::io::Write;
    let mut o = std::io::stdout();
    let _ = writeln!(o, "{}", crate::value::fmt_float(v));
    let _ = o.flush();
}

/// JIT 版 print(bool)
extern "C" fn jit_printb(v: i64) {
    use std::io::Write;
    let mut o = std::io::stdout();
    let _ = writeln!(o, "{}", if v != 0 { "true" } else { "false" });
    let _ = o.flush();
}

extern "C" fn jit_fmod(a: f64, b: f64) -> f64 {
    a % b
}

extern "C" fn jit_divz(is_mod: i64, line: i64, file: *const u8) {
    // 文案与编译档（rt.rs）/ 解释档（interp.rs）逐字节对齐：除零 `整数除以零`，
    // 取模零 `整数取模零`；位置不可知时由 `fatal_msg` 降级不带 `[文件:行]`。
    let msg = if is_mod != 0 { "整数取模零" } else { "整数除以零" };
    crate::jit_rt::fatal_msg(msg, line, file);
}

fn sig_of(module: &mut JITModule, np: usize) -> cranelift_codegen::ir::Signature {
    let mut sig = module.make_signature();
    for _ in 0..np {
        sig.params.push(AbiParam::new(I64));
    }
    sig.returns.push(AbiParam::new(I64));
    sig
}

extern "C" {
    fn clock() -> i64;
}

pub fn build(prog: &Program) -> Option<Jit> {
    if std::env::var("LUMEN_NO_JIT").is_ok() {
        return None;
    }
    // 全流程唯一克隆：提升 / 扫描 / 代码生成都在这份 owned AST 上操作，
    // 消除「副本的副本」导致的闭包字面量指针地址错配（见 docs/JIT-CLOSURE.md §4.3）。
    let mut prog = prog.clone();
    let mut funcs: HashMap<String, FuncDef> = HashMap::new();
    let mut top: HashSet<String> = HashSet::new();
    let mut structs: Vec<StructDef> = Vec::new();
    let mut sid: HashMap<String, u32> = HashMap::new();
    // 函数名 → 所属源文件 basename 的 NUL 结尾串指针（与解释档 `func_files` 同口径，
    // 取自 `prog.segments`）；合成闭包名查不到时 file_ptr=0，致命出口降级不带位置。
    let mut file_ptrs: HashMap<String, i64> = HashMap::new();
    for seg in &prog.segments {
        let base = std::path::Path::new(&seg.file)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| seg.file.clone());
        let ptr = file_ptrs.get(&base).copied().unwrap_or_else(|| {
            let c = std::ffi::CString::new(base.as_str())
                .unwrap_or_else(|_| std::ffi::CString::new("?").unwrap());
            c.into_raw() as i64
        });
        file_ptrs.insert(base.clone(), ptr);
        for f in &seg.funcs {
            file_ptrs.insert(f.clone(), ptr);
        }
    }
    for it in prog.items.drain(..) {
        match it {
            Item::Func(f) => {
                let name = f.name.clone();
                top.insert(name.clone());
                funcs.insert(name, f);
            }
            Item::Extern(e) => {
                top.insert(e.name);
            }
            Item::Struct(sd) => {
                // 结构体表只收字段全是标量的，够 JIT 用的；先于闭包提升，供外层分类。
                if sd.fields.iter().all(|f| is_num_ty(&f.ty)) {
                    sid.insert(sd.name.clone(), structs.len() as u32);
                    structs.push(sd);
                }
            }
        }
    }
    for b in crate::builtins::names() {
        top.insert((*b).to_string());
    }

    // 闭包提升为合成顶层函数：零捕获、仅标量捕获，或捕获另一个已提升闭包；
    // 容器捕获 / 进容器 / 跨函数传递不进这一步。
    let mut synth: HashMap<String, FuncDef> = HashMap::new();
    let mut clo_map: HashMap<usize, String> = HashMap::new();
    let mut caps_of: HashMap<String, Vec<(String, CapTy)>> = HashMap::new();
    let mut handles: HashMap<String, String> = HashMap::new();
    let mut clo_seq: u32 = 0;
    for f in funcs.values() {
        let outer = outer_map(f, &sid);
        hoist_closures(
            &f.body,
            &top,
            &outer,
            &mut synth,
            &mut clo_map,
            &mut caps_of,
            &mut handles,
            &mut clo_seq,
        );
    }
    for (n, f) in synth {
        top.insert(n.clone());
        funcs.insert(n, f);
    }
    let all: HashSet<String> = funcs.keys().cloned().collect();

    // 每个函数：扫描出「能否 JIT」与容器变量表
    let mut kinds_of: HashMap<String, HashMap<String, VTy>> = HashMap::new();
    let mut cand: HashSet<String> = HashSet::new();
    for (n, f) in funcs.iter() {
        if f.params.len() > 4 {
            continue;
        }
        // 参数只允许标量或四类容器；返回只允许标量/void
        let pok = f
            .params
            .iter()
            .all(|p| is_num_ty(&p.ty) || kind_of_ty(&p.ty, &sid).is_some());
        if !pok || !(is_num_ty(&f.ret) || matches!(f.ret, Type::Void)) {
            continue;
        }
        let mut sc = Scan {
            kinds: HashMap::new(),
            all: &all,
            top: &top,
            clo_map: &clo_map,
            caps_of: &caps_of,
            handles: &handles,
            sid: &sid,
            ok: true,
        };
        for p in &f.params {
            if let Some(k) = kind_of_ty(&p.ty, &sid) {
                sc.kinds.insert(p.name.clone(), VTy::K(k));
            }
        }
        seed_captures(&mut sc.kinds, &caps_of, &handles, n);
        let body_ok = sc.block(&f.body);
        if body_ok {
            kinds_of.insert(n.clone(), sc.kinds);
            cand.insert(n.clone());
        }
    }

    // 传递闭包：调用目标必须也可 JIT
    let mut ok = cand.clone();
    loop {
        let mut changed = false;
        let snap = ok.clone();
        for n in snap.iter() {
            let f = &funcs[n];
            let mut sc = Scan {
                kinds: kinds_of.get(n).cloned().unwrap_or_default(),
                all: &ok,
                top: &top,
                clo_map: &clo_map,
                caps_of: &caps_of,
                handles: &handles,
                sid: &sid,
                ok: true,
            };
            for p in &f.params {
                if let Some(k) = kind_of_ty(&p.ty, &sid) {
                    sc.kinds.insert(p.name.clone(), VTy::K(k));
                }
            }
            seed_captures(&mut sc.kinds, &caps_of, &handles, n);
            if !sc.block(&f.body) {
                ok.remove(n);
                changed = true;
            } else {
                kinds_of.insert(n.clone(), sc.kinds);
            }
        }
        if !changed {
            break;
        }
    }

    // 死入口剔除：只被已退回解释的函数引用、没有任何可 JIT 调用方的合成闭包，
    // 不编成机器码、不进 [jit] ok 集合。
    let mut referenced: HashSet<String> = HashSet::new();
    let empty_binds: HashMap<String, String> = HashMap::new();
    for n in ok.iter() {
        collect_refs(&funcs[n].body, &clo_map, &empty_binds, &handles, &mut referenced);
    }
    ok.retain(|n| !n.starts_with("__c") || referenced.contains(n));

    if ok.is_empty() {
        return None;
    }
    if std::env::var("LUMEN_JIT_DEBUG").is_ok() {
        let mut v: Vec<&String> = ok.iter().collect();
        v.sort();
        eprintln!("[jit] ok = {:?}", v);
    }

    let mut fb = settings::builder();
    fb.set("opt_level", "speed").ok()?;
    fb.set("is_pic", "false").ok()?;
    let isa = cranelift_native::builder()
        .ok()?
        .finish(settings::Flags::new(fb))
        .ok()?;
    let mut jb = JITBuilder::with_isa(isa, cranelift_module::default_libcall_names());
    jb.symbol("lumen_jit_divz", jit_divz as *const u8);
    jb.symbol("lumen_jit_print", jit_print as *const u8);
    jb.symbol("lumen_jit_printf", jit_printf as *const u8);
    jb.symbol("lumen_jit_printb", jit_printb as *const u8);
    jb.symbol("lumen_jit_fmod", jit_fmod as *const u8);
    jb.symbol("clock", clock as *const u8);
    for (n, p) in crate::jit_rt::SYMS {
        jb.symbol(*n, *p);
    }
    let mut module = JITModule::new(jb);

    let mut ids: HashMap<String, FuncId> = HashMap::new();
    let mut names: Vec<String> = ok.iter().cloned().collect();
    names.sort();
    for n in names.iter() {
        let env_extra = usize::from(caps_of.get(n).is_some_and(|c| !c.is_empty()));
        let np = funcs[n].params.len() + env_extra;
        let sig = sig_of(&mut module, np);
        let id = module
            .declare_function(&format!("lmjit_{}", n), Linkage::Export, &sig)
            .ok()?;
        ids.insert(n.clone(), id);
    }

    macro_rules! imp {
        ($name:expr, [$($p:expr),*], $ret:expr) => {{
            let mut sig = module.make_signature();
            $(sig.params.push(AbiParam::new($p));)*
            if $ret {
                sig.returns.push(AbiParam::new(I64));
            }
            module.declare_function($name, Linkage::Import, &sig).ok()?
        }};
    }
    let divz_sig = imp!("lumen_jit_divz", [I64, I64, I64], false);
    let print_sig = imp!("lumen_jit_print", [I64], false);
    let printf_sig = imp!("lumen_jit_printf", [F64], false);
    let printb_sig = imp!("lumen_jit_printb", [I64], false);
    let fmod_sig = imp!("lumen_jit_fmod", [F64, F64], true);
    let oob_sig = imp!("lumen_jit_oob", [I64, I64, I64, I64], false);
    let arrnew_sig = imp!("lumen_jit_arr_new", [I64], true);
    let push8_sig = imp!("lumen_jit_arr_push8", [I64, I64], false);
    let push1_sig = imp!("lumen_jit_arr_push1", [I64, I64], false);
    let alloc1_sig = imp!("lumen_jit_arr_alloc1", [I64], true);
    let mapnew_sig = imp!("lumen_jit_map_new", [], true);
    let mget_sig = imp!("lumen_jit_map_get", [I64, I64], true);
    let mset_sig = imp!("lumen_jit_map_set", [I64, I64, I64], false);
    let mincr_sig = imp!("lumen_jit_map_incr", [I64, I64, I64], true);
    let pi_sig = imp!("lumen_jit_pi", [I64], false);
    let pf_sig = imp!("lumen_jit_pf", [F64], false);
    let pb_sig = imp!("lumen_jit_pb", [I64], false);
    let nl_sig = imp!("lumen_jit_nl", [], false);
    let tab_sig = imp!("lumen_jit_tab", [], false);
    let clock_sig = imp!("clock", [], true);
    let envnew_sig = imp!("lumen_jit_env_new", [I64], true);
    let envfree_sig = imp!("lumen_jit_env_free", [I64], false);
    // 内部不变量被破坏时的响亮中止（IIFE 合成函数查不到），不许静默返回 0。
    let iifebad_sig = imp!("lumen_jit_iife_unmapped", [], false);

    let ftys: HashMap<String, Ty> = names
        .iter()
        .map(|n| (n.clone(), ty_of(&funcs[n].ret)))
        .collect();

    let mut entries: HashMap<String, Entry> = HashMap::new();
    for n in names.iter() {
        let f = &funcs[n.as_str()];
        let id = ids[n];
        let env_extra = usize::from(caps_of.get(n.as_str()).is_some_and(|c| !c.is_empty()));
        let mut ctx = Context::new();
        ctx.func.signature = sig_of(&mut module, f.params.len() + env_extra);
        ctx.func.name = UserFuncName::user(0, 1);
        let mut refs: HashMap<String, FuncRef> = HashMap::new();
        for (nm, fid) in ids.iter() {
            let r = module.declare_func_in_func(*fid, &mut ctx.func);
            refs.insert(nm.clone(), r);
        }
        let adds: Vec<(&str, FuncId)> = vec![
            ("__divz", divz_sig),
            ("__print", print_sig),
            ("__printf", printf_sig),
            ("__printb", printb_sig),
            ("__fmod", fmod_sig),
        ];
        for (k, s) in adds {
            refs.insert(k.into(), module.declare_func_in_func(s, &mut ctx.func));
        }
        let adds2: Vec<(&str, FuncId)> = vec![
            ("__oob", oob_sig),
            ("__arrnew", arrnew_sig),
            ("__push8", push8_sig),
            ("__push1", push1_sig),
            ("__alloc1", alloc1_sig),
            ("__mapnew", mapnew_sig),
            ("__mget", mget_sig),
            ("__mset", mset_sig),
            ("__mincr", mincr_sig),
            ("__pi", pi_sig),
            ("__pf", pf_sig),
            ("__pb", pb_sig),
            ("__nl", nl_sig),
            ("__tab", tab_sig),
            ("__clock", clock_sig),
            ("__env_new", envnew_sig),
            ("__env_free", envfree_sig),
            ("__iife_bad", iifebad_sig),
        ];
        for (k, s) in adds2 {
            refs.insert(k.into(), module.declare_func_in_func(s, &mut ctx.func));
        }
        let cx = Ctxg {
            refs: &refs,
            ftys: &ftys,
            ret_ty: ty_of(&f.ret),
            structs: &structs,
            sid: &sid,
            clo_map: &clo_map,
            caps_of: &caps_of,
            handles: &handles,
            file_ptr: file_ptrs.get(n.as_str()).copied().unwrap_or(0),
        };
        let mut bcx = FunctionBuilderContext::new();
        let mut vars: HashMap<String, Var> = HashMap::new();
        let mut nv: u32 = 0;
        {
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut bcx);
            let entry = b.create_block();
            b.append_block_params_for_function_params(entry);
            b.switch_to_block(entry);
            b.seal_block(entry);
            let params = b.block_params(entry).to_vec();
            // 合成闭包：隐藏首参是 env 指针；先把捕获值从快照槽加载进寄存器变量
            let caps = cx.caps_of.get(n.as_str()).cloned().unwrap_or_default();
            let env_off = usize::from(!caps.is_empty());
            if !caps.is_empty() {
                let envp = params[0];
                for (slot, (name, ct)) in caps.iter().enumerate() {
                    let raw = b.ins().load(I64, MemFlags::new(), envp, (slot * 8) as i32);
                    match ct {
                        CapTy::Reg(t) => {
                            let v = if *t == Ty::F {
                                bitcast(&mut b, Ty::F, raw)
                            } else {
                                raw
                            };
                            let var = new_var(&mut b, &mut nv, *t);
                            b.def_var(var, v);
                            vars.insert(name.clone(), Var { v: var, t: VTy::Reg(*t) });
                        }
                        CapTy::EnvPtr => {
                            // 内层闭包句柄：env 槽存内层 env 指针；代码入口按 handles
                            // 解析到合成函数。内层零捕获时没有隐藏首参，envv 置 None。
                            let synth_b = cx.handles.get(name).cloned().unwrap_or_default();
                            let inner_caps = cx.caps_of.get(&synth_b).cloned().unwrap_or_default();
                            let var = new_var(&mut b, &mut nv, Ty::I);
                            b.def_var(var, raw);
                            let envv = if inner_caps.is_empty() { None } else { Some(var) };
                            vars.insert(name.clone(), Var { v: var, t: VTy::FnHandle(synth_b, envv) });
                        }
                    }
                }
            }
            for (i, p) in f.params.iter().enumerate() {
                let vt = match kind_of_ty(&p.ty, &sid) {
                    Some(k) => VTy::K(k),
                    None => VTy::Reg(ty_of(&p.ty)),
                };
                let pt = vt.reg();
                let var = new_var(&mut b, &mut nv, pt);
                let raw = if i + env_off < params.len() {
                    params[i + env_off]
                } else {
                    b.ins().iconst(I64, 0)
                };
                // ABI 是 i64，float 参数在这里还原成 f64；容器参数直接是指针
                let v = if pt == Ty::F {
                    bitcast(&mut b, Ty::F, raw)
                } else {
                    raw
                };
                b.def_var(var, v);
                vars.insert(p.name.clone(), Var { v: var, t: vt });
            }
            let mut env_stack: Vec<Variable> = Vec::new();
            let term = gen_block(&mut b, &mut vars, &mut nv, &cx, &f.body, &mut env_stack);
            if !term {
                let z = b.ins().iconst(I64, 0);
                b.ins().return_(&[z]);
            }
            b.finalize();
            if std::env::var("LUMEN_JIT_IR").is_ok() {
                eprintln!("=== IR {} ===\n{}", n, ctx.func);
            }
        }
        if let Err(e) = module.define_function(id, &mut ctx) {
            if std::env::var("LUMEN_JIT_DEBUG").is_ok() {
                eprintln!("[jit] define {} 失败: {:?}", n, e);
            }
            continue;
        }
        module.clear_context(&mut ctx);
        entries.insert(
            n.clone(),
            Entry {
                ptr: std::ptr::null(),
                nparams: f.params.len(),
                ret_void: matches!(f.ret, Type::Void),
                ret_float: matches!(f.ret, Type::Float),
                ret_bool: matches!(f.ret, Type::Bool),
            },
        );
    }
    module.finalize_definitions().ok()?;
    let mut out = HashMap::new();
    for (n, e) in entries {
        let id = ids[&n];
        out.insert(
            n,
            Entry {
                ptr: module.get_finalized_function(id),
                nparams: e.nparams,
                ret_void: e.ret_void,
                ret_float: e.ret_float,
                ret_bool: e.ret_bool,
            },
        );
    }
    Some(Jit { map: out })
}