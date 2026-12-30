//! 模块名解析（P3）。
//!
//! 做法是**在 AST 上做一次重命名**，而不是让三个后端都认识"模块"这个概念：
//!
//! - `module a` 里未 export 的函数 `helper` → `a__helper`
//! - 函数体里对 `helper(...)` 的引用同步改成 `a__helper(...)`
//! - `export function api` 保持原名，全局可见
//!
//! 好处是 checker / interp / codegen / jit 一行都不用改——它们只看到最终名字，
//! 而 C 后端本来就是 `lm_fn_{name}`，前缀天然落到符号上。坏处是错误信息里
//! 显示的是改名后的名字（比 `helper` 更啰嗦，但指向明确）。
//!
//! 语义边界：`main` 永不改名（入口要在根命名空间）；结构体暂不参与命名空间，
//! 仍是全局唯一。

use crate::ast::*;
use std::collections::{HashMap, HashSet};

/// 按模块重写函数名与函数体内的引用。原地修改。
pub fn resolve(prog: &mut Program) {
    let mut privs: HashMap<String, HashSet<String>> = HashMap::new();
    for it in &prog.items {
        if let Item::Func(f) = it {
            if !f.module.is_empty() && !f.exported && f.name != "main" {
                privs
                    .entry(f.module.clone())
                    .or_default()
                    .insert(f.name.clone());
            }
        }
    }
    if privs.is_empty() {
        return;
    }

    for it in &mut prog.items {
        if let Item::Func(f) = it {
            let m = f.module.clone();
            if let Some(set) = privs.get(&m) {
                let map: HashMap<String, String> = set
                    .iter()
                    .map(|n| (n.clone(), format!("{}__{}", m, n)))
                    .collect();
                rn_block(&mut f.body, &map);
            }
            if !m.is_empty() && !f.exported && f.name != "main" {
                f.name = format!("{}__{}", m, f.name);
            }
        }
    }

    // segments 里记录的是旧名字，同步一份，否则代码生成按名字过滤会漏函数
    for seg in &mut prog.segments {
        for name in &mut seg.funcs {
            for (m, set) in &privs {
                if set.contains(name) && *name != "main" {
                    *name = format!("{}__{}", m, name);
                }
            }
        }
    }
}

fn rn_block(b: &mut Block, map: &HashMap<String, String>) {
    for s in &mut b.stats {
        rn_stat(s, map);
    }
}

fn rn_stat(s: &mut Stat, map: &HashMap<String, String>) {
    match s {
        Stat::Local { init, .. } => {
            for e in init {
                rn_exp(e, map);
            }
        }
        Stat::Assign { target, value } => {
            if let Some(n) = map.get(&target.base) {
                target.base = n.clone();
            }
            for seg in &mut target.path {
                if let PathSeg::Index(e) = seg {
                    rn_exp(e, map);
                }
            }
            rn_exp(value, map);
        }
        Stat::Call(e) => rn_exp(e, map),
        Stat::If { arms, els } => {
            for (c, b) in arms {
                rn_exp(c, map);
                rn_block(b, map);
            }
            if let Some(b) = els {
                rn_block(b, map);
            }
        }
        Stat::While { cond, body } => {
            rn_exp(cond, map);
            rn_block(body, map);
        }
        Stat::ForNum { lo, hi, step, body, .. } => {
            rn_exp(lo, map);
            rn_exp(hi, map);
            if let Some(s) = step {
                rn_exp(s, map);
            }
            rn_block(body, map);
        }
        Stat::ForIn { iter, body, .. } => {
            rn_exp(iter, map);
            rn_block(body, map);
        }
        Stat::Return(Some(e)) => rn_exp(e, map),
        Stat::Return(None) | Stat::Break | Stat::Continue => {}
    }
}

fn rn_exp(e: &mut Exp, map: &HashMap<String, String>) {
    match e {
        Exp::Name(n) => {
            if let Some(new) = map.get(n) {
                *n = new.clone();
            }
        }
        Exp::Unary(_, a) => rn_exp(a, map),
        Exp::Binary(_, a, b) => {
            rn_exp(a, map);
            rn_exp(b, map);
        }
        Exp::Closure { body, .. } => rn_block(body, map),
        Exp::Call(f, args) => {
            rn_exp(f, map);
            for a in args {
                rn_exp(a, map);
            }
        }
        Exp::Index(a, i) => {
            rn_exp(a, map);
            rn_exp(i, map);
        }
        Exp::Field(a, _) => rn_exp(a, map),
        Exp::ArrayLit(v) => {
            for x in v {
                rn_exp(x, map);
            }
        }
        Exp::MapLit(entries) => {
            for en in entries {
                if let MapKey::Expr(k) = &mut en.key {
                    rn_exp(k, map);
                }
                rn_exp(&mut en.val, map);
            }
        }
        Exp::StructLit(_, _, fields) => {
            for (_, v) in fields {
                rn_exp(v, map);
            }
        }
        Exp::Spawn(name, args) => {
            if let Some(new) = map.get(name) {
                *name = new.clone();
            }
            for a in args {
                rn_exp(a, map);
            }
        }
        Exp::ChanCtor(_, a) | Exp::SharedCtor(_, a) => rn_exp(a, map),
        Exp::Question(x, _) => rn_exp(x, map),
        Exp::Int(_) | Exp::Float(_) | Exp::Str(_) | Exp::Bool(_) => {}
    }
}