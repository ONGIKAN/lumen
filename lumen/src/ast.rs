//! AST 定义，对应《Lumen 语法规格 v1.1》§7。

/// 一条 `import "path.lm";`。loader 展开后会从这里消失，不进入检查与代码生成。
#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    pub path: String,
    pub pos: crate::token::Pos,
}

/// 一个源文件贡献的函数，用于把代码生成切到多个 .c（P2 增量编译）。
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub file: String,
    pub funcs: Vec<String>,
    /// 本文件定义的结构体名。分单元编译时只有"拥有者"出定义，其余模块出 extern。
    /// 少了这一项，每个模块都会各背一份全量描述符副本，改一个字段就全量重编。
    pub structs: Vec<String>,
    /// 入口文件（唯一一个会生成 C 的 main）
    pub is_entry: bool,
    /// 原始源码内容（manifest 增量缓存做内容哈希用；不进检查/代码生成）。
    pub source: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub items: Vec<Item>,
    /// 尚未展开的 import（由 loader 消费）。展开完成后恒为空。
    pub imports: Vec<Import>,
    /// 每个源文件贡献了哪些函数；为空表示"整个单元当作一个模块"。
    pub segments: Vec<Segment>,
    /// 本编译单元对应文件的原始源码（loader 填入，manifest 哈希用）。
    pub source: String,
}

impl Program {
    /// 把多个源文件解析出的 AST 合并成一个编译单元。
    ///
    /// 语言层面还没有 import，这里只负责"拼起来"，因此必须挡住重名：
    /// 函数名、类型名在整个编译单元内全局唯一（C 后端把函数直接映射成
    /// `lm_fn_{name}`，重名会在生成的 C 里无声覆盖）。
    ///
    /// `parts` 的顺序即用户给出的文件顺序；第一个文件视为入口。
    pub fn merge(parts: Vec<(String, Program)>) -> Result<Program, String> {
        use std::collections::HashMap;
        let mut items: Vec<Item> = Vec::new();
        let mut segments: Vec<Segment> = Vec::new();
        let mut funcs: HashMap<String, String> = HashMap::new();
        let mut types: HashMap<String, String> = HashMap::new();
        for (file, p) in parts {
            if p.segments.is_empty() {
                let funcs: Vec<String> = p
                    .items
                    .iter()
                    .filter_map(|i| match i {
                        Item::Func(f) => Some(f.name.clone()),
                        _ => None,
                    })
                    .collect();
                let structs: Vec<String> = p
                    .items
                    .iter()
                    .filter_map(|i| match i {
                        Item::Struct(s) => Some(s.name.clone()),
                        _ => None,
                    })
                    .collect();
                // 只有类型定义、没有函数的文件也要单独成段：否则它的结构体
                // 描述符没有任何"拥有者"，链接时找不到定义。
                if !funcs.is_empty() || !structs.is_empty() {
                    segments.push(Segment {
                        file: file.clone(),
                        funcs,
                        structs,
                        is_entry: false,
                        source: p.source.clone(),
                    });
                }
            } else {
                segments.extend(p.segments);
            }
            for it in p.items {
                match &it {
                    Item::Func(f) => {
                        if let Some(prev) = funcs.get(&f.name) {
                            return Err(format!(
                                "{}: 重复定义函数 `{}`（已在 {} 定义）",
                                file, f.name, prev
                            ));
                        }
                        funcs.insert(f.name.clone(), file.clone());
                    }
                    Item::Struct(s) => {
                        if let Some(prev) = types.get(&s.name) {
                            return Err(format!(
                                "{}: 重复定义类型 `{}`（已在 {} 定义）",
                                file, s.name, prev
                            ));
                        }
                        types.insert(s.name.clone(), file.clone());
                    }
                    // extern 允许重复声明：C 头文件式用法，只要签名一致
                    Item::Extern(_) => {}
                }
                items.push(it);
            }
        }
        for (n, f) in &funcs {
            if let Some(prev) = types.get(n) {
                return Err(format!(
                    "{}: `{}` 同时被定义为函数与类型（类型定义在 {}）",
                    f, n, prev
                ));
            }
        }
        Ok(Program { items, imports: Vec::new(), segments, source: String::new() })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Func(FuncDef),
    Extern(ExternDef),
    Struct(StructDef),
}

#[derive(Debug, Clone, PartialEq)]
pub struct FuncDef {
    pub name: String,
    /// 所属模块名；空串表示顶层（无模块）
    pub module: String,
    /// 是否 `export`：只有导出的函数能被其他模块按名字调用
    pub exported: bool,
    pub params: Vec<Param>,
    pub ret: Type,
    pub body: Block,
    /// G1 骨架：类型参数名（如 `<T, U>` 里的 `T` / `U`）；空表示非泛型。
    /// G1 不打开实例化，类型变量暂以 `Type::Named(T)` 占位，实例化留到 G2/G3。
    pub typarams: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExternDef {
    pub lib: Option<Vec<u8>>,
    pub name: String,
    pub params: Vec<Param>,
    pub ret: Type,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructDef {
    pub name: String,
    pub fields: Vec<Field>,
    /// G1 骨架：类型参数名（如 `<T>` 里的 `T`）；空表示非泛型。实例化留到 G3。
    pub typarams: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub ty: Type,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub ty: Type,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Type {
    Int,
    /// 仅用于 extern 签名：边界宽度 32 位的整型（C `int32_t`）
    Int32,
    /// 仅用于 extern 签名：边界宽度 64 位的整型（C `int64_t`）
    Int64,
    Float,
    Bool,
    Str,
    Void,
    Ptr(Box<Type>),
    Array(Box<Type>),
    Map(Box<Type>, Box<Type>),
    Chan(Box<Type>),
    Future(Box<Type>),
    Shared(Box<Type>),
    Fn(Vec<Type>, Box<Type>),
    Named(String),
    /// G3：泛型结构体实例，如 `Box<int>`。第一个字段是原型名，第二个是类型实参。
    /// 单态化后由 mono pass 改写成普通 `Named(实例 mangle 名)`，后端不直接认识本变体。
    Inst(String, Vec<Type>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub stats: Vec<Stat>,
    /// 与 stats 一一对应的源码位置（语句起始 token）。
    /// 用平行数组而不是给每个 Stat 变体加字段，改动面最小。
    pub poss: Vec<crate::token::Pos>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bind {
    pub name: String,
    pub ty: Option<Type>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LValue {
    pub base: String,
    pub path: Vec<PathSeg>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PathSeg {
    Index(Exp),
    Field(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stat {
    Local {
        binds: Vec<Bind>,
        init: Vec<Exp>,
    },
    Assign {
        target: LValue,
        value: Exp,
    },
    Call(Exp),
    If {
        arms: Vec<(Exp, Block)>,
        els: Option<Block>,
    },
    While {
        cond: Exp,
        body: Block,
    },
    /// `for`（`parallel == false`）与 `parfor`（`parallel == true`）共用
    ForNum {
        var: String,
        lo: Exp,
        hi: Exp,
        step: Option<Exp>,
        body: Block,
        parallel: bool,
    },
    ForIn {
        vars: Vec<String>,
        iter: Exp,
        body: Block,
    },
    Return(Option<Exp>),
    Break,
    Continue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Not,
    Neg,
    Len,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Cat,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MapKey {
    Name(String),
    Expr(Exp),
}

#[derive(Debug, Clone, PartialEq)]
pub struct MapEntry {
    pub key: MapKey,
    pub val: Exp,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Exp {
    Int(i64),
    Float(f64),
    Str(Vec<u8>),
    Bool(bool),
    Name(String),
    Unary(UnOp, Box<Exp>),
    Binary(BinOp, Box<Exp>, Box<Exp>),
    Call(Box<Exp>, Vec<Exp>),
    Index(Box<Exp>, Box<Exp>),
    Field(Box<Exp>, String),
    ArrayLit(Vec<Exp>),
    MapLit(Vec<MapEntry>),
    /// 结构体字面量：原型名、显式类型实参（非泛型结构体为空）、字段列表。
    StructLit(String, Vec<Type>, Vec<(String, Exp)>),
    Spawn(String, Vec<Exp>),
    /// 闭包字面量：`function (a: int): int ... end` 出现在表达式位置。
    /// 捕获按值进行（自由变量在创建时快照），与 C 后端的 env 结构体语义一致。
    Closure {
        params: Vec<Param>,
        ret: Type,
        body: Block,
    },
    ChanCtor(Type, Box<Exp>),
    SharedCtor(Type, Box<Exp>),
    /// `inner?`：求值内层表达式；若此时错误槽有值，按当前函数返回类型的
    /// 零值提前返回（错误槽保持不清空）；无错时取值就是内层值。
    /// 第二个字段为 `?` 所在源码位置，供检查器报错定位。
    Question(Box<Exp>, crate::token::Pos),
}
// ---------- 闭包的自由变量分析 ----------
// 只做"保守的候选集"：给出闭包体内引用到、且不是形参/体内局部声明的名字。
// 调用方再拿这个候选集去当前作用域里查（查不到就不捕获），
// 这样不必精确到作用域层级，也不会把函数名当成局部变量抓进来。
pub fn free_vars(params: &[Param], body: &Block) -> Vec<String> {
    use std::collections::HashSet;
    let mut locals: HashSet<String> = HashSet::new();
    for p in params {
        locals.insert(p.name.clone());
    }
    collect_locals(body, &mut locals);
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    collect_names(body, &locals, &mut out, &mut seen);
    out
}

fn collect_locals(b: &Block, out: &mut std::collections::HashSet<String>) {
    for s in &b.stats {
        match s {
            Stat::Local { binds, .. } => {
                for bd in binds {
                    out.insert(bd.name.clone());
                }
            }
            Stat::If { arms, els } => {
                for (_, blk) in arms {
                    collect_locals(blk, out);
                }
                if let Some(e) = els {
                    collect_locals(e, out);
                }
            }
            Stat::While { body, .. } => collect_locals(body, out),
            Stat::ForNum { var, body, .. } => {
                out.insert(var.clone());
                collect_locals(body, out);
            }
            Stat::ForIn { vars, body, .. } => {
                for v in vars {
                    out.insert(v.clone());
                }
                collect_locals(body, out);
            }
            _ => {}
        }
    }
}

fn collect_names(
    b: &Block,
    locals: &std::collections::HashSet<String>,
    out: &mut Vec<String>,
    seen: &mut std::collections::HashSet<String>,
) {
    for s in &b.stats {
        match s {
            Stat::Local { init, .. } => {
                for e in init {
                    exp_names(e, locals, out, seen);
                }
            }
            Stat::Assign { target, value } => {
                if !locals.contains(&target.base) && seen.insert(target.base.clone()) {
                    out.push(target.base.clone());
                }
                for seg in &target.path {
                    if let PathSeg::Index(e) = seg {
                        exp_names(e, locals, out, seen);
                    }
                }
                exp_names(value, locals, out, seen);
            }
            Stat::Call(e) => exp_names(e, locals, out, seen),
            Stat::If { arms, els } => {
                for (c, blk) in arms {
                    exp_names(c, locals, out, seen);
                    collect_names(blk, locals, out, seen);
                }
                if let Some(e) = els {
                    collect_names(e, locals, out, seen);
                }
            }
            Stat::While { cond, body } => {
                exp_names(cond, locals, out, seen);
                collect_names(body, locals, out, seen);
            }
            Stat::ForNum {
                lo, hi, step, body, ..
            } => {
                exp_names(lo, locals, out, seen);
                exp_names(hi, locals, out, seen);
                if let Some(s) = step {
                    exp_names(s, locals, out, seen);
                }
                collect_names(body, locals, out, seen);
            }
            Stat::ForIn { iter, body, .. } => {
                exp_names(iter, locals, out, seen);
                collect_names(body, locals, out, seen);
            }
            Stat::Return(Some(e)) => exp_names(e, locals, out, seen),
            Stat::Return(None) | Stat::Break | Stat::Continue => {}
        }
    }
}

fn exp_names(
    e: &Exp,
    locals: &std::collections::HashSet<String>,
    out: &mut Vec<String>,
    seen: &mut std::collections::HashSet<String>,
) {
    match e {
        Exp::Name(n) => {
            if !locals.contains(n) && seen.insert(n.clone()) {
                out.push(n.clone());
            }
        }
        Exp::Unary(_, a) | Exp::SharedCtor(_, a) | Exp::Index(a, _) => exp_names(a, locals, out, seen),
        Exp::Binary(_, a, b) | Exp::Index(a, b) => {
            exp_names(a, locals, out, seen);
            exp_names(b, locals, out, seen);
        }
        Exp::Call(c, args) => {
            exp_names(c, locals, out, seen);
            for a in args {
                exp_names(a, locals, out, seen);
            }
        }
        Exp::Field(a, _) => exp_names(a, locals, out, seen),
        Exp::ArrayLit(items) => {
            for a in items {
                exp_names(a, locals, out, seen);
            }
        }
        Exp::MapLit(entries) => {
            for en in entries {
                if let MapKey::Expr(k) = &en.key {
                    exp_names(k, locals, out, seen);
                }
                exp_names(&en.val, locals, out, seen);
            }
        }
        Exp::StructLit(_, _, fields) => {
            for (_, v) in fields {
                exp_names(v, locals, out, seen);
            }
        }
        Exp::Spawn(_, args) => {
            for a in args {
                exp_names(a, locals, out, seen);
            }
        }
        Exp::Closure { body: cb, .. } => collect_names(cb, locals, out, seen),
        Exp::Question(x, _) => exp_names(x, locals, out, seen),
        Exp::Int(_) | Exp::Float(_) | Exp::Str(_) | Exp::Bool(_) | Exp::ChanCtor(..) => {}
    }
}
