//! G2 泛型函数单态化（monomorphization）。
//!
//! 口径（docs/design/generics.md §3.1 / §4.1）：第一版走单态化，不做类型擦除。
//! 本模块在检查通过之后、代码生成 / 解释执行之前，把调用到的泛型原型按实参类型
//! 克隆成具体实例：
//!
//! 1. 收集全部泛型原型（`typarams` 非空的 `FuncDef`）；
//! 2. 扫描普通函数体内的调用点，按实参静态类型推断类型参数实参，克隆原型、
//!    mangle 实例名（`{proto}__{sig}`），并把调用点改写到实例名；
//! 3. 实例体内若再调泛型函数，按已替换的具体类型继续递归实例化，深度 / 个数
//!    超过上限（见 [`MAX_DEPTH`] / [`MAX_INSTANCES`]）编译期报错；
//! 4. 泛型原型本身不进最终程序（没有被任何调用点用到的原型直接丢弃），
//!    实例作为普通顶层函数追加进 items；segments 同步登记实例名，多段编译
//!    才不会在切模块时漏掉实例函数。
//!
//! 类型变量在 AST 里仍以 `Type::Named("T")` 占位（G1 偏差记录见 generics.md
//! §6），克隆时按 σ 逐类型叶子替换；替换不涉及新的运行时值变体。

use crate::ast::*;
use crate::checker::CkError;
use std::collections::{HashMap, HashSet};

/// 实例化递归深度上限（泛型调泛型的嵌套层数）。
const MAX_DEPTH: usize = 64;
/// 单个编译单元内实例化个数上限（兜底，防止递归展开出大量代码）。
const MAX_INSTANCES: usize = 64;

/// 推断不出类型时的内部占位类型叶子名；不会流出本模块。
const UNKNOWN: &str = "__lm_unknown";

fn err(code: &'static str, msg: impl Into<String>) -> CkError {
    CkError { code, msg: msg.into(), pos: None }
}

/// 单态化入口：返回替换后的新程序与实例化个数；有编译期错误时返回错误列表。
pub fn monomorphize(prog: &Program) -> Result<(Program, usize), Vec<CkError>> {
    let mut m = Mono::new(prog);
    let items = m.process_items(prog)?;
    if !m.errors.is_empty() {
        return Err(m.errors);
    }
    let n_inst = m.instances.len();
    // 实例追加在普通项之后：C 后端原型声明在前、函数体在后，顺序不链接。
    let inst_names: Vec<String> = m.instances.keys().cloned().collect();
    let mut items = items;
    for (_, f) in m.instances.drain() {
        items.push(Item::Func(f));
    }
    // segments 同步：实例挂到原型所在源文件的分段下，多段编译按名字过滤时不漏。
    let mut segments = prog.segments.clone();
    for seg in &mut segments {
        for proto in &prog.items {
            if let Item::Func(p) = proto {
                if seg.funcs.contains(&p.name) {
                    for inst in &inst_names {
                        if inst.starts_with(&format!("{}__", p.name)) && !seg.funcs.contains(inst) {
                            seg.funcs.push(inst.clone());
                        }
                    }
                }
            }
        }
    }
    Ok((Program {
        items,
        imports: Vec::new(),
        segments,
        source: prog.source.clone(),
    }, n_inst))
}

struct Mono<'a> {
    prototypes: HashMap<String, &'a FuncDef>,
    ordinary: HashSet<String>,
    instances: HashMap<String, FuncDef>,
    /// 去重键：`{proto}|{类型签名逗号分隔}`（Type 含 f64，不能直接做 HashMap 键）。
    seen: HashMap<String, String>,
    errors: Vec<CkError>,
}

impl<'a> Mono<'a> {
    fn new(prog: &'a Program) -> Self {
        let mut prototypes = HashMap::new();
        let mut ordinary = HashSet::new();
        for it in &prog.items {
            match it {
                Item::Func(f) => {
                    if f.typarams.is_empty() {
                        ordinary.insert(f.name.clone());
                    } else {
                        prototypes.insert(f.name.clone(), f);
                    }
                }
                Item::Extern(e) => {
                    ordinary.insert(e.name.clone());
                }
                Item::Struct(_) => {}
            }
        }
        Mono {
            prototypes,
            ordinary,
            instances: HashMap::new(),
            seen: HashMap::new(),
            errors: Vec::new(),
        }
    }

    /// 逐顶层项处理：普通函数克隆并改写调用点；泛型原型丢弃（由实例替代）。
    fn process_items(&mut self, prog: &'a Program) -> Result<Vec<Item>, Vec<CkError>> {
        let mut out = Vec::new();
        for it in &prog.items {
            match it {
                Item::Func(f) => {
                    if f.typarams.is_empty() {
                        let sigma = HashMap::new();
                        let pf = self.process_func(f, &sigma, 0)?;
                        out.push(Item::Func(pf));
                    }
                    // 泛型原型：不进最终程序，等调用点触发实例化。
                }
                Item::Extern(e) => out.push(Item::Extern(e.clone())),
                Item::Struct(s) => out.push(Item::Struct(s.clone())),
            }
        }
        Ok(out)
    }

    /// 克隆一个函数体，按 σ 替换类型变量；泛型调用点就地改写为实例名。
    fn process_func(
        &mut self,
        f: &FuncDef,
        sigma: &HashMap<String, Type>,
        depth: usize,
    ) -> Result<FuncDef, Vec<CkError>> {
        let params: Vec<Param> = f
            .params
            .iter()
            .map(|p| Param { name: p.name.clone(), ty: subst_type(&p.ty, sigma) })
            .collect();
        let ret = subst_type(&f.ret, sigma);
        let mut env: HashMap<String, Type> = HashMap::new();
        for p in &params {
            env.insert(p.name.clone(), p.ty.clone());
        }
        let body = self.process_block(&f.body, sigma, &mut env, depth)?;
        Ok(FuncDef {
            name: f.name.clone(),
            module: f.module.clone(),
            exported: f.exported,
            params,
            ret,
            body,
            typarams: Vec::new(),
        })
    }

    fn process_block(
        &mut self,
        b: &Block,
        sigma: &HashMap<String, Type>,
        env: &mut HashMap<String, Type>,
        depth: usize,
    ) -> Result<Block, Vec<CkError>> {
        let mut stats = Vec::new();
        for s in &b.stats {
            stats.push(self.process_stat(s, sigma, env, depth)?);
        }
        Ok(Block { stats, poss: b.poss.clone() })
    }

    fn process_stat(
        &mut self,
        s: &Stat,
        sigma: &HashMap<String, Type>,
        env: &mut HashMap<String, Type>,
        depth: usize,
    ) -> Result<Stat, Vec<CkError>> {
        match s {
            Stat::Local { binds, init } => {
                let mut nbinds = Vec::new();
                let mut ninit = Vec::new();
                for (i, bd) in binds.iter().enumerate() {
                    let ty = bd.ty.as_ref().map(|t| subst_type(t, sigma));
                    let e = init.get(i).map(|e| self.process_exp(e, sigma, env, depth));
                    let e = match e {
                        Some(Ok(e)) => {
                            ninit.push(e.clone());
                            Some(e)
                        }
                        Some(Err(e)) => return Err(e),
                        None => None,
                    };
                    let inferred = match &ty {
                        Some(t) => t.clone(),
                        None => e.as_ref().map(|x| self.infer(x, env, sigma)).unwrap_or_else(unknown),
                    };
                    env.insert(bd.name.clone(), inferred);
                    nbinds.push(Bind { name: bd.name.clone(), ty });
                }
                Ok(Stat::Local { binds: nbinds, init: ninit })
            }
            Stat::Assign { target, value } => {
                let nvalue = self.process_exp(value, sigma, env, depth)?;
                let mut npath = Vec::new();
                for seg in &target.path {
                    match seg {
                        PathSeg::Index(e) => {
                            npath.push(PathSeg::Index(self.process_exp(e, sigma, env, depth)?));
                        }
                        PathSeg::Field(n) => npath.push(PathSeg::Field(n.clone())),
                    }
                }
                Ok(Stat::Assign { target: LValue { base: target.base.clone(), path: npath }, value: nvalue })
            }
            Stat::Call(e) => Ok(Stat::Call(self.process_exp(e, sigma, env, depth)?)),
            Stat::If { arms, els } => {
                let mut narms = Vec::new();
                for (c, b) in arms {
                    let nc = self.process_exp(c, sigma, env, depth)?;
                    let nb = self.process_block(b, sigma, env, depth)?;
                    narms.push((nc, nb));
                }
                let nels = match els {
                    Some(b) => Some(self.process_block(b, sigma, env, depth)?),
                    None => None,
                };
                Ok(Stat::If { arms: narms, els: nels })
            }
            Stat::While { cond, body } => {
                let nc = self.process_exp(cond, sigma, env, depth)?;
                let nb = self.process_block(body, sigma, env, depth)?;
                Ok(Stat::While { cond: nc, body: nb })
            }
            Stat::ForNum { var, lo, hi, step, body, parallel } => {
                let nlo = self.process_exp(lo, sigma, env, depth)?;
                let nhi = self.process_exp(hi, sigma, env, depth)?;
                let nstep = match step {
                    Some(e) => Some(self.process_exp(e, sigma, env, depth)?),
                    None => None,
                };
                let nb = self.process_block(body, sigma, env, depth)?;
                env.insert(var.clone(), Type::Int);
                Ok(Stat::ForNum { var: var.clone(), lo: nlo, hi: nhi, step: nstep, body: nb, parallel: *parallel })
            }
            Stat::ForIn { vars, iter, body } => {
                let niter = self.process_exp(iter, sigma, env, depth)?;
                let it_ty = self.infer(&niter, env, sigma);
                let elem = match &it_ty {
                    Type::Array(x) => (**x).clone(),
                    Type::Str => Type::Str,
                    other => other.clone(),
                };
                let nb = self.process_block(body, sigma, env, depth)?;
                for v in vars {
                    env.insert(v.clone(), elem.clone());
                }
                Ok(Stat::ForIn { vars: vars.clone(), iter: niter, body: nb })
            }
            Stat::Return(e) => Ok(Stat::Return(match e {
                Some(e) => Some(self.process_exp(e, sigma, env, depth)?),
                None => None,
            })),
            Stat::Break => Ok(Stat::Break),
            Stat::Continue => Ok(Stat::Continue),
        }
    }

    fn process_exp(
        &mut self,
        e: &Exp,
        sigma: &HashMap<String, Type>,
        env: &mut HashMap<String, Type>,
        depth: usize,
    ) -> Result<Exp, Vec<CkError>> {
        match e {
            Exp::Int(_) | Exp::Float(_) | Exp::Str(_) | Exp::Bool(_) | Exp::Name(_) => Ok(e.clone()),
            Exp::Unary(op, x) => {
                let nx = self.process_exp(x, sigma, env, depth)?;
                Ok(Exp::Unary(*op, Box::new(nx)))
            }
            Exp::Binary(op, a, b) => {
                let na = self.process_exp(a, sigma, env, depth)?;
                let nb = self.process_exp(b, sigma, env, depth)?;
                Ok(Exp::Binary(*op, Box::new(na), Box::new(nb)))
            }
            Exp::Call(callee, args) => {
                let ncallee = self.process_exp(callee, sigma, env, depth)?;
                let mut nargs = Vec::new();
                for a in args {
                    nargs.push(self.process_exp(a, sigma, env, depth)?);
                }
                // 调用泛型原型：按实参类型实例化，改写调用点到实例名。
                if let Exp::Name(n) = &ncallee {
                    if let Some(proto) = self.prototypes.get(n).copied() {
                        match self.instantiate(proto, &nargs, env, depth + 1) {
                            Ok(mangled) => {
                                return Ok(Exp::Call(Box::new(Exp::Name(mangled)), nargs));
                            }
                            Err(e) => {
                                self.errors.extend(e);
                                return Err(std::mem::take(&mut self.errors));
                            }
                        }
                    }
                }
                // 记录被调函数返回类型，供外层实参推断（泛型调用链的返回值仍是 T）。
                Ok(Exp::Call(Box::new(ncallee), nargs))
            }
            Exp::Index(a, i) => {
                let na = self.process_exp(a, sigma, env, depth)?;
                let ni = self.process_exp(i, sigma, env, depth)?;
                Ok(Exp::Index(Box::new(na), Box::new(ni)))
            }
            Exp::Field(a, n) => {
                let na = self.process_exp(a, sigma, env, depth)?;
                Ok(Exp::Field(Box::new(na), n.clone()))
            }
            Exp::ArrayLit(items) => {
                let mut v = Vec::new();
                for x in items {
                    v.push(self.process_exp(x, sigma, env, depth)?);
                }
                Ok(Exp::ArrayLit(v))
            }
            Exp::MapLit(entries) => {
                let mut v = Vec::new();
                for en in entries {
                    let k = match &en.key {
                        MapKey::Name(n) => MapKey::Name(n.clone()),
                        MapKey::Expr(x) => MapKey::Expr(self.process_exp(x, sigma, env, depth)?),
                    };
                    let val = self.process_exp(&en.val, sigma, env, depth)?;
                    v.push(MapEntry { key: k, val });
                }
                Ok(Exp::MapLit(v))
            }
            Exp::StructLit(n, fields) => {
                let mut v = Vec::new();
                for (fn_, fe) in fields {
                    v.push((fn_.clone(), self.process_exp(fe, sigma, env, depth)?));
                }
                Ok(Exp::StructLit(n.clone(), v))
            }
            Exp::Spawn(name, args) => {
                // G2 不支持 spawn 泛型原型：保留调用，检查器按未定义/既有限口径报错，
                // 不在此静默实例化。
                let mut v = Vec::new();
                for a in args {
                    v.push(self.process_exp(a, sigma, env, depth)?);
                }
                Ok(Exp::Spawn(name.clone(), v))
            }
            Exp::Closure { params, ret, body } => {
                let nparams: Vec<Param> = params
                    .iter()
                    .map(|p| Param { name: p.name.clone(), ty: subst_type(&p.ty, sigma) })
                    .collect();
                let nret = subst_type(ret, sigma);
                let mut cenv = env.clone();
                for p in &nparams {
                    cenv.insert(p.name.clone(), p.ty.clone());
                }
                let nbody = self.process_block(body, sigma, &mut cenv, depth)?;
                Ok(Exp::Closure { params: nparams, ret: nret, body: nbody })
            }
            Exp::ChanCtor(elem, cap) => {
                let ncap = self.process_exp(cap, sigma, env, depth)?;
                Ok(Exp::ChanCtor(subst_type(elem, sigma), Box::new(ncap)))
            }
            Exp::SharedCtor(elem, init) => {
                let ninit = self.process_exp(init, sigma, env, depth)?;
                Ok(Exp::SharedCtor(subst_type(elem, sigma), Box::new(ninit)))
            }
            Exp::Question(inner, pos) => {
                let ni = self.process_exp(inner, sigma, env, depth)?;
                Ok(Exp::Question(Box::new(ni), *pos))
            }
        }
    }

    /// 按实参类型实例化一个泛型原型；返回 mangle 后的实例名。
    fn instantiate(
        &mut self,
        proto: &'a FuncDef,
        args: &[Exp],
        env: &HashMap<String, Type>,
        depth: usize,
    ) -> Result<String, Vec<CkError>> {
        if depth >= MAX_DEPTH {
            return Err(vec![err("E3023", format!("泛型实例化深度超过上限 {MAX_DEPTH}（原型 {}）", proto.name))]);
        }
        if self.instances.len() >= MAX_INSTANCES {
            return Err(vec![err("E3023", format!("泛型实例化个数超过上限 {MAX_INSTANCES}"))]);
        }
        // 推断每个实参的静态类型，再与形参结构对齐填 σ。
        let empty_sigma = HashMap::new();
        let arg_tys: Vec<Type> = args.iter().map(|a| self.infer(a, env, &empty_sigma)).collect();
        let mut sigma: HashMap<String, Type> = HashMap::new();
        for (p, at) in proto.params.iter().zip(arg_tys.iter()) {
            match match_typarams(&p.ty, at, &proto.typarams, &mut sigma) {
                Ok(()) => {}
                Err(e) => return Err(vec![e]),
            }
        }
        // 形参位置没覆盖到的类型参数（只出现在返回位置等）：推断不出来。
        for tp in &proto.typarams {
            if !sigma.contains_key(tp) {
                return Err(vec![err(
                    "E3023",
                    format!(
                        "泛型函数 {} 的类型参数 {} 无法从实参推断（它只出现在返回位置或未确定的类型上）",
                        proto.name, tp
                    ),
                )]);
            }
        }
        let key = format!(
            "{}|{}",
            proto.name,
            arg_tys.iter().map(typ_sig).collect::<Vec<_>>().join(",")
        );
        if let Some(existing) = self.seen.get(&key) {
            return Ok(existing.clone());
        }
        let mangled = mangle_name(&proto.name, &proto.typarams, &sigma);
        if self.ordinary.contains(&mangled) || self.instances.contains_key(&mangled) {
            return Err(vec![err(
                "E3023",
                format!("实例化名 {} 与既有函数冲突，请改用不同的函数名", mangled),
            )]);
        }
        let inst = self.process_func(proto, &sigma, depth + 1)?;
        let mut inst = inst;
        inst.name = mangled.clone();
        self.instances.insert(mangled.clone(), inst);
        self.seen.insert(key, mangled.clone());
        Ok(mangled)
    }

    /// 名字对应的函数返回类型（原型按当前 σ 替换；实例取自身签名）。
    fn ret_of(&self, n: &str, sigma: &HashMap<String, Type>) -> Option<Type> {
        if let Some(p) = self.prototypes.get(n) {
            Some(subst_type(&p.ret, sigma))
        } else {
            self.instances.get(n).map(|f| f.ret.clone())
        }
    }

    fn infer(&self, e: &Exp, env: &HashMap<String, Type>, sigma: &HashMap<String, Type>) -> Type {
        let r = |n: &str| self.ret_of(n, sigma);
        infer_exp(e, env, &r)
    }
}

/// 按 σ 替换类型叶子里的类型变量；未知叶子原样保留。
fn subst_type(t: &Type, sigma: &HashMap<String, Type>) -> Type {
    match t {
        Type::Named(n) => match sigma.get(n) {
            Some(v) => v.clone(),
            None => Type::Named(n.clone()),
        },
        Type::Array(x) => Type::Array(Box::new(subst_type(x, sigma))),
        Type::Map(k, v) => Type::Map(Box::new(subst_type(k, sigma)), Box::new(subst_type(v, sigma))),
        Type::Ptr(x) => Type::Ptr(Box::new(subst_type(x, sigma))),
        Type::Chan(x) => Type::Chan(Box::new(subst_type(x, sigma))),
        Type::Future(x) => Type::Future(Box::new(subst_type(x, sigma))),
        Type::Shared(x) => Type::Shared(Box::new(subst_type(x, sigma))),
        Type::Fn(ps, r) => Type::Fn(
            ps.iter().map(|p| subst_type(p, sigma)).collect(),
            Box::new(subst_type(r, sigma)),
        ),
        other => other.clone(),
    }
}

/// 把形参类型结构与实参类型对齐，收集类型参数实参到 σ。
fn match_typarams(
    param: &Type,
    arg: &Type,
    typarams: &[String],
    sigma: &mut HashMap<String, Type>,
) -> Result<(), CkError> {
    match param {
        Type::Named(n) if typarams.contains(n) => {
            if is_unknown(arg) {
                return Err(err("E3023", format!("类型参数 {} 的实参类型无法确定（实参没有可推断的静态类型）", n)));
            }
            if references_typaram(arg, typarams) {
                return Err(err(
                    "E3023",
                    format!("类型参数 {} 无法从仍含类型变量的类型 {} 确定", n, crate::checker::ty_str(arg)),
                ));
            }
            match sigma.get(n) {
                Some(prev) if prev != arg => {
                    return Err(err(
                        "E3023",
                        format!("类型参数 {} 被推断为两种不一致类型：{} 与 {}", n, crate::checker::ty_str(prev), crate::checker::ty_str(arg)),
                    ));
                }
                _ => {
                    sigma.insert(n.clone(), arg.clone());
                }
            }
            Ok(())
        }
        Type::Array(x) => match arg {
            Type::Array(y) => match_typarams(x, y, typarams, sigma),
            _ => Ok(()),
        },
        Type::Map(k1, v1) => match arg {
            Type::Map(k2, v2) => {
                match_typarams(k1, k2, typarams, sigma)?;
                match_typarams(v1, v2, typarams, sigma)
            }
            _ => Ok(()),
        },
        Type::Ptr(x) => match arg {
            Type::Ptr(y) => match_typarams(x, y, typarams, sigma),
            _ => Ok(()),
        },
        Type::Fn(ps1, r1) => match arg {
            Type::Fn(ps2, r2) => {
                for (a, b) in ps1.iter().zip(ps2.iter()) {
                    match_typarams(a, b, typarams, sigma)?;
                }
                match_typarams(r1, r2, typarams, sigma)
            }
            _ => Ok(()),
        },
        _ => Ok(()),
    }
}

fn references_typaram(t: &Type, typarams: &[String]) -> bool {
    match t {
        Type::Named(n) => typarams.contains(n),
        Type::Array(x) | Type::Ptr(x) | Type::Chan(x) | Type::Future(x) | Type::Shared(x) => {
            references_typaram(x, typarams)
        }
        Type::Map(k, v) => references_typaram(k, typarams) || references_typaram(v, typarams),
        Type::Fn(ps, r) => ps.iter().any(|p| references_typaram(p, typarams)) || references_typaram(r, typarams),
        _ => false,
    }
}

fn is_unknown(t: &Type) -> bool {
    matches!(t, Type::Named(n) if n == UNKNOWN)
}

fn unknown() -> Type {
    Type::Named(UNKNOWN.to_string())
}

/// 表达式静态类型近似推断：只够填类型参数 σ，不做错误判决。
fn infer_exp(e: &Exp, env: &HashMap<String, Type>, ret_of: &dyn Fn(&str) -> Option<Type>) -> Type {
    match e {
        Exp::Int(_) => Type::Int,
        Exp::Float(_) => Type::Float,
        Exp::Str(_) => Type::Str,
        Exp::Bool(_) => Type::Bool,
        Exp::Name(n) => env.get(n).cloned().or_else(|| ret_of(n)).unwrap_or_else(unknown),
        Exp::ArrayLit(items) => match items.first() {
            Some(first) => Type::Array(Box::new(infer_exp(first, env, ret_of))),
            None => unknown(),
        },
        Exp::Index(a, _) => match infer_exp(a, env, ret_of) {
            Type::Array(x) => *x,
            other => other,
        },
        Exp::Call(callee, _) => match &**callee {
            Exp::Name(n) => ret_of(n).unwrap_or_else(unknown),
            _ => unknown(),
        },
        Exp::Field(_, _) => unknown(),
        Exp::Binary(op, _, _) => match op {
            crate::ast::BinOp::Eq | crate::ast::BinOp::Ne | crate::ast::BinOp::Lt | crate::ast::BinOp::Le
            | crate::ast::BinOp::Gt | crate::ast::BinOp::Ge | crate::ast::BinOp::And | crate::ast::BinOp::Or => Type::Bool,
            _ => unknown(),
        },
        Exp::Unary(UnOp::Len, _) => Type::Int,
        Exp::Closure { params, ret, .. } => Type::Fn(
            params.iter().map(|p| p.ty.clone()).collect(),
            Box::new((*ret).clone()),
        ),
        _ => unknown(),
    }
}

/// 实例名 mangle：`{proto}__{类型实参签名}`。签名只取合法标识符字符，
/// 保证落到 C 符号 `lm_fn_{name}` 不产生非法字符。
fn mangle_name(proto: &str, typarams: &[String], sigma: &HashMap<String, Type>) -> String {
    let parts: Vec<String> = typarams
        .iter()
        .map(|tp| sigma.get(tp).map(typ_sig).unwrap_or_else(|| "x".to_string()))
        .collect();
    format!("{}__{}", proto, parts.join("_"))
}

fn typ_sig(t: &Type) -> String {
    match t {
        Type::Int => "int".into(),
        Type::Int32 => "int32".into(),
        Type::Int64 => "int64".into(),
        Type::Float => "float".into(),
        Type::Bool => "bool".into(),
        Type::Str => "string".into(),
        Type::Void => "void".into(),
        Type::Array(x) => format!("{}_arr", typ_sig(x)),
        Type::Map(k, v) => format!("map_{}_{}", typ_sig(k), typ_sig(v)),
        Type::Ptr(x) => format!("ptr_{}", typ_sig(x)),
        Type::Chan(x) => format!("chan_{}", typ_sig(x)),
        Type::Future(x) => format!("fut_{}", typ_sig(x)),
        Type::Shared(x) => format!("shr_{}", typ_sig(x)),
        Type::Fn(ps, r) => {
            format!("fn_{}_ret_{}", ps.iter().map(typ_sig).collect::<Vec<_>>().join("_"), typ_sig(r))
        }
        Type::Named(n) => n.clone(),
    }
}
