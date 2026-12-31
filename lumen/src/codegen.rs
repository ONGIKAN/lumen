//! AST → C 代码生成（boxed 表示）。
//!
//! 关键约束：**求值顺序必须与解释器一致**。所以每个子表达式都先落进一个临时变量，
//! 再拼装上层表达式，绝不依赖 C 的函数实参求值顺序。

use crate::ast::*;
use crate::value::StructTable;
use std::collections::HashMap;
use std::fmt::Write;

/// 一个 C 表达式在寄存器里的"原生形态"。
/// `Box` 就是现在的 `lm_val`（带 tag 的 16 字节值）；其余三种是裸 C 标量。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum K {
    Box,
    I,
    F,
    B,
}

fn ctype(k: K) -> &'static str {
    match k {
        K::I => "i64",
        K::F => "double",
        K::B => "int",
        K::Box => "lm_val",
    }
}

fn czero(k: K) -> &'static str {
    match k {
        K::I => "0",
        K::F => "0.0",
        K::B => "0",
        K::Box => "Vvoid()",
    }
}

fn k_of_type(t: &Type) -> K {
    match t {
        Type::Int | Type::Int32 | Type::Int64 => K::I,
        Type::Float => K::F,
        Type::Bool => K::B,
        _ => K::Box,
    }
}

/// 数组字面量在拿不到期望类型时的形态推断。
/// 只在 fast 后端使用：全整数字面量 → 紧凑 int 数组（与 `int[]` 标注路径一致），
/// 全 bool 字面量 → 紧凑 bool 数组，其余一律退回装箱数组。
/// 不做浮点推断：`[1, 2]` 在 `float[]` 期望下会走带标注的路径，到这里就说明没有期望类型。
fn infer_lit_kind(items: &[Exp]) -> K {
    let is_int = |e: &Exp| match e {
        Exp::Int(_) => true,
        Exp::Unary(UnOp::Neg, inner) => matches!(inner.as_ref(), Exp::Int(_)),
        _ => false,
    };
    if items.is_empty() {
        return K::Box;
    }
    if items.iter().all(is_int) {
        return K::I;
    }
    if items.iter().all(|e| matches!(e, Exp::Bool(_))) {
        return K::B;
    }
    K::Box
}

/// 把装箱数组归一化成紧凑表示的运行时函数名（标量元素数组才有）
fn norm_fn(k: K) -> Option<&'static str> {
    match k {
        K::I => Some("lm_iarr_from_val"),
        K::F => Some("lm_farr_from_val"),
        K::B => Some("lm_barr_from_val"),
        K::Box => None,
    }
}

/// 该表达式是否可能在运行时走致命出口（越界 / 除零 / 类型不符 / 调用失败 /
/// FFI 符号解析失败 / 内建致命）。类型检查通过的程序里，纯算术与取值不失败；
/// 位置桩只写在可能失败的语句前，避免热循环里每语句一次全局写（性能红线）。
fn exp_may_fail(e: &Exp) -> bool {
    match e {
        Exp::Index(..) | Exp::Field(..) => true,
        Exp::Call(..) => true,
        Exp::Spawn(..) => true,
        Exp::Binary(op, a, b) => {
            matches!(op, BinOp::Div | BinOp::Mod) || exp_may_fail(a) || exp_may_fail(b)
        }
        Exp::Unary(_, a) => exp_may_fail(a),
        Exp::ArrayLit(items) => items.iter().any(exp_may_fail),
        Exp::MapLit(entries) => entries.iter().any(|en| match &en.key {
            MapKey::Name(_) => exp_may_fail(&en.val),
            MapKey::Expr(k) => exp_may_fail(k) || exp_may_fail(&en.val),
        }),
        Exp::StructLit(_, _, fields) => fields.iter().any(|(_, v)| exp_may_fail(v)),
        Exp::Closure { body, .. } => body.stats.iter().any(stat_may_fail),
        Exp::ChanCtor(_, e) | Exp::SharedCtor(_, e) | Exp::Question(e, _) => exp_may_fail(e),
        _ => false,
    }
}

fn lvalue_may_fail(lv: &LValue) -> bool {
    // 下标解引用本身就可能越界（与下标子表达式是否失败无关）；字段取数可能类型不符。
    lv.path.iter().any(|p| match p {
        PathSeg::Index(_) => true,
        PathSeg::Field(_) => true,
    })
}

fn block_may_fail(b: &Block) -> bool {
    b.stats.iter().any(stat_may_fail)
}

fn stat_may_fail(s: &Stat) -> bool {
    match s {
        Stat::Local { init, .. } => init.iter().any(exp_may_fail),
        Stat::Assign { target, value } => exp_may_fail(value) || lvalue_may_fail(target),
        Stat::Call(e) => exp_may_fail(e),
        Stat::If { arms, els } => {
            arms.iter().any(|(c, b)| exp_may_fail(c) || block_may_fail(b))
                || els.as_ref().map_or(false, block_may_fail)
        }
        Stat::While { cond, body } => exp_may_fail(cond) || block_may_fail(body),
        Stat::ForNum { lo, hi, step, body, .. } => {
            exp_may_fail(lo) || exp_may_fail(hi)
                || step.as_ref().map_or(false, exp_may_fail)
                || block_may_fail(body)
        }
        Stat::ForIn { iter, body, .. } => exp_may_fail(iter) || block_may_fail(body),
        Stat::Return(e) => e.as_ref().map_or(false, exp_may_fail),
        Stat::Break | Stat::Continue => false,
    }
}

#[derive(Clone)]
struct FnSig {
    ret: K,
    params: Vec<K>,
}

pub struct Cg<'a> {
    prog: &'a Program,
    /// 只生成这些函数（None = 全部）；用于把代码拆进多个 .c
    only: Option<std::collections::HashSet<String>>,
    /// 是否生成 C 的 main（只有入口模块为 true）
    emit_main: bool,
    structs: StructTable,
    body: String,
    indent: usize,
    ntmp: usize,
    nvar: usize,
    scopes: Vec<HashMap<String, String>>,
    helpers: Vec<String>,
    npar: usize,
    /// --fast：给标量局部变量/形参分配原生 C 变量
    fast: bool,
    /// 与 scopes 一一对应的原生类型表（Box 表示仍是 lm_val）
    kinds: Vec<HashMap<String, K>>,
    /// 已知元素类型的局部数组（用于生成按标量读写的下标访问）
    etypes: Vec<HashMap<String, Type>>,
    /// 本轮函数内可安全使用内联布局的结构体数组变量
    sarrs: std::collections::HashSet<String>,
    /// 上面这些变量对应的结构体名
    sarr_ty: HashMap<String, String>,
    /// 借用数组元素（local p = ps[i]，p 只读）：(sarr 变量, 下标变量, 结构体名, 绑定语句行号)
    /// 行号记的是绑定语句（`local p = ps[i]`）所在行；解引用处的越界检查用它，
    /// 与 legacy / 解释档对齐报绑定点，而不是使用点。
    strefs: HashMap<String, (String, String, String, u32)>,
    /// 本函数内被写过的局部变量名（赋值目标/实参/元素 push），只读变量可免深拷贝
    mutated: std::collections::HashSet<String>,
    /// 本函数内局部变量/形参的静态类型（用于把字段访问编成下标）
    vtypes: HashMap<String, Type>,
    /// 有原生签名的函数（形参全是标量、返回值是标量）
    sig: HashMap<String, FnSig>,
    /// 每个函数的形参静态类型：调用点据此把类型传给实参生成（数组字面量需要它选表示）
    fn_params: HashMap<String, Vec<Type>>,
    /// 每个函数 / extern 的声明返回类型：调用返回的局部据此补推静态类型（结构体字段寻址）
    fn_ret: HashMap<String, Type>,
    /// 本模块拥有（需要生成定义）的结构体描述符；None = 全部拥有（单文件编译）
    owned_structs: Option<std::collections::HashSet<String>>,
    /// 本模块是否生成 extern 包装定义（分单元编译时只有第一个模块为 true，避免重复符号）
    own_wrappers: bool,
    /// 当前函数的返回形态
    cur_ret: K,
    /// 当前函数的声明返回类型：`?` 短路零值按它构造
    cur_ret_ty: Type,
    /// 最近一次 gen_exp 结果的形态
    kind: K,
    /// 循环内数组头提升：变量名 → (len 局部变量, 数据指针局部变量, 形态)
    hoist: HashMap<String, (String, String, K)>,
    nhoist: usize,
    /// 闭包 helper 的编号（lm_cl_<n>）
    ncl: usize,
    /// 当前函数所属源文件的 basename（不含绝对路径）；None 表示位置不可知，降级不写
    loc_file: Option<String>,
    /// 函数名 → 源文件 basename（来自 Program.segments）
    func_files: HashMap<String, String>,
}

pub fn generate(prog: &Program) -> Result<String, String> {
    Cg::new(prog, false).run()
}

pub fn generate_fast(prog: &Program) -> Result<String, String> {
    Cg::new(prog, true).run()
}

impl<'a> Cg<'a> {
    fn new(prog: &'a Program, fast: bool) -> Self {
        let mut structs = StructTable::default();
        for item in &prog.items {
            if let Item::Struct(s) = item {
                structs.names.insert(
                    s.name.clone(),
                    s.fields.iter().map(|f| f.name.clone()).collect(),
                );
                structs.types.insert(
                    s.name.clone(),
                    s.fields.iter().map(|f| (f.name.clone(), f.ty.clone())).collect(),
                );
            }
        }
        let mut sig = HashMap::new();
        let mut fn_params: HashMap<String, Vec<Type>> = HashMap::new();
        let mut fn_ret: HashMap<String, Type> = HashMap::new();
        for item in &prog.items {
            match item {
                Item::Func(f) => {
                    fn_params.insert(
                        f.name.clone(),
                        f.params.iter().map(|p| p.ty.clone()).collect(),
                    );
                    fn_ret.insert(f.name.clone(), f.ret.clone());
                }
                Item::Extern(e) => {
                    fn_ret.insert(e.name.clone(), e.ret.clone());
                }
                Item::Struct(_) => {}
            }
        }
        // 函数名 → 源文件 basename：致命错误报位置时只用文件名，不带绝对路径。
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
        if fast {
            // 被 spawn 引用的函数必须保持 lm_val(lm_val*) 签名（线程入口固定形态）
            let mut spawned = std::collections::HashSet::new();
            for item in &prog.items {
                if let Item::Func(f) = item {
                    collect_spawn(&f.body, &mut spawned);
                }
            }
            for item in &prog.items {
                if let Item::Func(f) = item {
                    if f.name == "main" || spawned.contains(&f.name) {
                        continue;
                    }
                    // 返回值和形参逐个判 K：标量走原生，容器/结构体走 lm_val，混着也行
                    let ret = k_of_type(&f.ret);
                    let params: Vec<K> = f.params.iter().map(|p| k_of_type(&p.ty)).collect();
                    // 形参数量与实参数量由检查器保证一致
                    sig.insert(f.name.clone(), FnSig { ret, params });
                }
            }
        }
        Cg {
            prog,
            only: None,
            emit_main: true,
            structs,
            body: String::new(),
            indent: 1,
            ntmp: 0,
            nvar: 0,
            scopes: vec![HashMap::new()],
            helpers: Vec::new(),
            npar: 0,
            fast,
            kinds: vec![HashMap::new()],
            etypes: vec![HashMap::new()],
            sarrs: std::collections::HashSet::new(),
            sarr_ty: HashMap::new(),
            strefs: HashMap::new(),
            mutated: std::collections::HashSet::new(),
            vtypes: HashMap::new(),
            sig,
            fn_params,
            fn_ret,
            owned_structs: None,
            own_wrappers: true,
            cur_ret: K::Box,
            cur_ret_ty: Type::Void,
            kind: K::Box,
            hoist: HashMap::new(),
            nhoist: 0,
            ncl: 0,
            loc_file: None,
            func_files,
        }
    }

    fn emit(&mut self, line: &str) {
        for _ in 0..self.indent {
            self.body.push_str("  ");
        }
        self.body.push_str(line);
        self.body.push('\n');
    }

    /// 写出当前函数的源文件 basename（函数 prologue 一次；语句级行号在 gen_stat 前写）
    fn emit_loc_file(&mut self) {
        if let Some(f) = &self.loc_file {
            self.emit(&format!("lm_rt_loc_file = \"{}\";", f));
        }
    }

    fn emit_loc_line(&mut self, line: u32) {
        self.emit(&format!("lm_rt_loc_line = {};", line));
    }

    fn tmp(&mut self) -> String {
        self.ntmp += 1;
        let n = format!("t{}", self.ntmp);
        self.emit(&format!("lm_val {};", n));
        n
    }

    fn declare(&mut self, name: &str) -> String {
        self.nvar += 1;
        let cn = format!("v{}_{}", self.nvar, name);
        self.scopes.last_mut().unwrap().insert(name.to_string(), cn.clone());
        self.kinds.last_mut().unwrap().insert(name.to_string(), K::Box);
        cn
    }

    fn set_kind(&mut self, name: &str, k: K) {
        self.kinds.last_mut().unwrap().insert(name.to_string(), k);
    }

    /// `for` 的循环变量只活在循环体里。生成结束后必须把它从作用域表里摘掉，
    /// 否则后面的 parfor 捕获或同名引用会指向已经出块的 C 变量（生成非法 C）。
    fn restore_binding(&mut self, name: &str, prev_s: Option<String>, prev_k: Option<K>) {
        let sc = self.scopes.last_mut().unwrap();
        match prev_s {
            Some(v) => { sc.insert(name.to_string(), v); }
            None => { sc.remove(name); }
        }
        let ks = self.kinds.last_mut().unwrap();
        match prev_k {
            Some(k) => { ks.insert(name.to_string(), k); }
            None => { ks.remove(name); }
        }
    }

    /// 局部数组的元素类型（只认显式标注，比如 `local mark: int[] = []`）
    fn elem_type(&self, name: &str) -> Option<Type> {
        if !self.fast {
            return None;
        }
        for s in self.etypes.iter().rev() {
            if let Some(t) = s.get(name) {
                return Some(match t {
                    // 数组：对外仍然报"元素类型"，容器信息另查 typed_arr_kind
                    Type::Array(inner) => (**inner).clone(),
                    other => other.clone(),
                });
            }
        }
        None
    }

    /// 表达式静态类型（只覆盖局部变量 / 字段 / 下标，够用于结构体字段寻址）
    fn type_of_exp(&self, e: &Exp) -> Option<Type> {
        match e {
            Exp::Name(n) => self.vtypes.get(n).cloned(),
            Exp::Field(a, f) => match self.type_of_exp(a)? {
                Type::Named(t) => {
                    let fdefs = self.structs.field_types(&t)?;
                    fdefs.iter().find(|(n, _)| n == f).map(|(_, ty)| ty.clone())
                }
                _ => None,
            },
            Exp::Index(a, _) => match self.type_of_exp(a)? {
                Type::Array(inner) => Some(*inner),
                _ => None,
            },
            _ => None,
        }
    }

    /// (字段下标, 类别)：类型推断失败时 None
    fn field_info(&self, recv: &Exp, f: &str) -> Option<(usize, K)> {
        if !self.fast {
            return None;
        }
        match self.type_of_exp(recv)? {
            Type::Named(t) => self
                .structs
                .field_types(&t)?
                .iter()
                .position(|(n, _)| n == f)
                .map(|i| {
                    let k = k_of_type(
                        &self.structs.field_types(&t).unwrap()[i].1,
                    );
                    (i, k)
                }),
            _ => None,
        }
    }

    /// 结构体字段下标：推断不出类型时返回 None（退回字符串查找）
    fn field_index(&self, recv: &Exp, f: &str) -> Option<usize> {
        match self.type_of_exp(recv)? {
            Type::Named(t) => {
                let fdefs = self.structs.field_types(&t)?;
                fdefs.iter().position(|(n, _)| n == f)
            }
            _ => None,
        }
    }

    /// map[int,int]：可走专用 8 字节键值表
    fn is_intmap(&self, name: &str) -> bool {
        if !self.fast {
            return false;
        }
        for s in self.etypes.iter().rev() {
            if let Some(Type::Map(k, v)) = s.get(name) {
                return k_of_type(k) == K::I && k_of_type(v) == K::I;
            }
        }
        false
    }

    /// 原生元素数组（int[] / float[]）的元素槽位类别
    fn typed_arr_kind(&self, name: &str) -> Option<K> {
        if !self.fast {
            return None;
        }
        for s in self.etypes.iter().rev() {
            if let Some(Type::Array(inner)) = s.get(name) {
                let k = k_of_type(inner);
                return if k == K::I || k == K::F || k == K::B { Some(k) } else { None };
            }
        }
        None
    }

    fn set_elem_type(&mut self, name: &str, t: Option<Type>) {
        match t {
            Some(t) => {
                self.etypes.last_mut().unwrap().insert(name.to_string(), t);
            }
            None => {}
        }
    }

    fn kind_of_var(&self, name: &str) -> K {
        if !self.fast {
            return K::Box;
        }
        for s in self.kinds.iter().rev() {
            if let Some(k) = s.get(name) {
                return *k;
            }
        }
        K::Box
    }

    /// 原生临时变量（`i64 t9;`）
    fn ntmp(&mut self, k: K) -> String {
        self.ntmp += 1;
        let n = format!("t{}", self.ntmp);
        self.emit(&format!("{} {};", ctype(k), n));
        n
    }

    /// 把原生标量装箱成 lm_val
    fn as_box(&self, s: &str, k: K) -> String {
        match k {
            K::Box => s.to_string(),
            K::I => format!("Vint({})", s),
            K::F => format!("Vfloat({})", s),
            K::B => format!("Vbool({})", s),
        }
    }

    /// 原生标量之间的类型转换（Int/Float/Bool 互转）
    fn coerce(&self, s: &str, from: K, to: K) -> String {
        if from == to {
            return s.to_string();
        }
        if to == K::Box {
            return self.as_box(s, from);
        }
        match (from, to) {
            (K::Box, K::I) => return format!("lm_numi({})", s),
            (K::Box, K::F) => return format!("lm_numf({})", s),
            (K::Box, K::B) => return format!("lm_truthy({})", s),
            (K::I, K::F) => format!("((double)({}))", s),
            (K::F, K::I) => format!("((i64)({}))", s),
            (K::B, K::I) => format!("((i64)({}))", s),
            (K::B, K::F) => format!("((double)({}))", s),
            (K::I, K::B) | (K::F, K::B) => format!("(({} != 0))", s),
            _ => s.to_string(),
        }
    }

    /// 条件位置的真值转换：原生标量直接比较，装箱值走 lm_truthy
    fn truthy_c(&self, s: &str, k: K) -> String {
        if k == K::Box {
            format!("lm_truthy({})", s)
        } else {
            format!("({} != 0)", s)
        }
    }

    /// 生成表达式并保证结果是 lm_val（需要箱子的调用点用这个）
    fn gen_boxed(&mut self, e: &Exp, want: Option<&Type>) -> String {
        let v = self.gen_exp(e, want);
        let k = self.kind;
        self.as_box(&v, k)
    }

    /// 纯语法层面的形态判定：不生成代码，只回答"这个表达式会以什么形态落在 C 里"
    fn kind_of_exp(&self, e: &Exp, want: Option<&Type>) -> K {
        if !self.fast {
            return K::Box;
        }
        match e {
            Exp::Int(_) => {
                if matches!(want, Some(Type::Float)) {
                    K::F
                } else {
                    K::I
                }
            }
            Exp::Float(_) => K::F,
            Exp::Bool(_) => K::B,
            Exp::Str(_) => K::Box,
            Exp::Name(n) => self.kind_of_var(n),
            Exp::Unary(UnOp::Not, x) => {
                if self.kind_of_exp(x, None) == K::Box {
                    K::Box
                } else {
                    K::B
                }
            }
            Exp::Unary(UnOp::Neg, x) => {
                let k = self.kind_of_exp(x, None);
                if k == K::I || k == K::F {
                    k
                } else {
                    K::Box
                }
            }
            Exp::Unary(UnOp::Len, x) => match x.as_ref() {
                // 原生元素数组的 #a 是 i64 值，不是装箱
                Exp::Name(n) => {
                    if self.sarrs.contains(n) {
                        K::I
                    } else if self.typed_arr_kind(n).is_some() || self.is_intmap(n) {
                        K::I
                    } else {
                        K::Box
                    }
                }
                _ => K::Box,
            },
            Exp::Field(a, f) => match self.field_info(a, f) {
                Some((_, K::I)) => K::I,
                Some((_, K::F)) => K::F,
                _ => K::Box,
            },
            Exp::Binary(op, a, b) => match op {
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => {
                    let ka = self.kind_of_exp(a, None);
                    let kb = self.kind_of_exp(b, None);
                    if ka == K::Box || kb == K::Box {
                        K::Box
                    } else if ka == K::F || kb == K::F {
                        K::F
                    } else {
                        K::I
                    }
                }
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    let ka = self.kind_of_exp(a, None);
                    let kb = self.kind_of_exp(b, None);
                    if ka == K::Box || kb == K::Box {
                        K::Box
                    } else {
                        K::B
                    }
                }
                BinOp::And | BinOp::Or => {
                    let ka = self.kind_of_exp(a, None);
                    let kb = self.kind_of_exp(b, None);
                    if ka == K::Box || kb == K::Box {
                        K::Box
                    } else {
                        K::B
                    }
                }
                BinOp::Cat => K::Box,
            },
            Exp::Index(a, _) => match a.as_ref() {
                Exp::Name(n) => match self.elem_type(n) {
                    Some(Type::Map(kt, vt)) => {
                        if k_of_type(&kt) == K::I && k_of_type(&vt) == K::I {
                            K::I
                        } else {
                            K::Box
                        }
                    }
                    Some(t) => {
                        let k = k_of_type(&t);
                        if k == K::I || k == K::F || k == K::B {
                            k
                        } else {
                            K::Box
                        }
                    }
                    None => K::Box,
                },
                _ => K::Box,
            },
            Exp::Call(callee, _) => match callee.as_ref() {
                Exp::Name(n) => match self.sig.get(n) {
                    Some(s) => s.ret,
                    None => K::Box,
                },
                _ => K::Box,
            },
            _ => K::Box,
        }
    }

    fn resolve(&self, name: &str) -> String {
        for s in self.scopes.iter().rev() {
            if let Some(c) = s.get(name) {
                return c.clone();
            }
        }
        // 顶层函数或未定义：boxed 后端不把函数当值传递
        "Vvoid()".to_string()
    }

    fn run(mut self) -> Result<String, String> {
        let mut out = String::new();
        out.push_str("/* 由 lumen build 生成 —— 请勿手改 */\n");
        out.push_str("#include \"lm_rt.h\"\n");
        out.push('\n');

        // 结构体字段名表
        // 分单元编译时只有"拥有该结构体的模块"生成定义，其余模块只出 extern 声明。
        // 这样改一个结构体字段只影响一个 .c，而不是让 130 个模块各重编一遍。
        for item in &self.prog.items {
            if let Item::Struct(s) = item {
                let owned = match &self.owned_structs {
                    None => true,
                    Some(h) => h.contains(&s.name),
                };
                if !owned {
                    let _ = writeln!(out, "extern const lm_stdesc lm_desc_{};", s.name);
                    continue;
                }
                if s.fields.is_empty() {
                    let _ = writeln!(out, "static const char* lm_fld_{}[] = {{ 0 }};", s.name);
                    let _ = writeln!(
                        out,
                        "static const unsigned char lm_knd_{}[] = {{ 0 }};",
                        s.name
                    );
                    let _ = writeln!(
                        out,
                        "const lm_stdesc lm_desc_{} = {{ \"{}\", 0, 0, lm_fld_{}, lm_knd_{} }};",
                        s.name,
                        s.name,
                        s.name,
                        s.name
                    );
                } else {
                    let names: Vec<String> =
                        s.fields.iter().map(|f| format!("\"{}\"", f.name)).collect();
                    let _ = writeln!(
                        out,
                        "static const char* lm_fld_{}[] = {{ {} }};",
                        s.name,
                        names.join(", ")
                    );
                    let kinds: Vec<String> = s
                        .fields
                        .iter()
                        .map(|f| {
                            match &f.ty {
                                Type::Int => "1",
                                Type::Float => "2",
                                _ => "0",
                            }
                            .to_string()
                        })
                        .collect();
                    let packed = if kinds.iter().all(|k| k != "0") { 1 } else { 0 };
                    let _ = writeln!(
                        out,
                        "static const unsigned char lm_knd_{}[] = {{ {} }};",
                        s.name,
                        kinds.join(", ")
                    );
                    let _ = writeln!(
                        out,
                        "const lm_stdesc lm_desc_{} = {{ \"{}\", {}, {}, lm_fld_{}, lm_knd_{} }};",
                        s.name,
                        s.name,
                        names.len(),
                        packed,
                        s.name,
                        s.name
                    );
                }
            }
        }
        out.push('\n');

        // 函数原型
        for item in &self.prog.items {
            match item {
                Item::Func(f) => {
                    match self.sig.get(&f.name) {
                        Some(sig) => {
                            let ps: Vec<String> = sig
                                .params
                                .iter()
                                .enumerate()
                                .map(|(i, k)| format!("{} a{}", ctype(*k), i))
                                .collect();
                            let _ = writeln!(
                                out,
                                "{} lm_fn_{}({});",
                                ctype(sig.ret),
                                f.name,
                                ps.join(", ")
                            );
                        }
                        None => {
                            let _ = writeln!(out, "lm_val lm_fn_{}(lm_val* a);", f.name);
                        }
                    }
                }
                Item::Extern(e) => {
                    let _ = writeln!(out, "lm_val lm_ext_{}(lm_val* a);", e.name);
                }
                Item::Struct(_) => {}
            }
        }
        out.push('\n');

        // extern 包装：按声明签名构造函数指针，运行时 dlsym 取地址。
        // 分单元编译时**只有一份定义**（第一个模块拥有），其余模块只出上面的原型声明；
        // 否则每个 .c 都带一份 `lm_ext_x`，链接期 `multiple definition`。
        if self.own_wrappers {
            for item in &self.prog.items {
                if let Item::Extern(e) = item {
                    out.push_str(&ffi_wrapper(e));
                    out.push('\n');
                }
            }
        }

        // 函数体（先缓冲：生成过程中可能追加 parfor 的线程函数）
        let mut bodies = String::new();
        for item in &self.prog.items {
            if let Item::Func(f) = item {
                if let Some(only) = &self.only {
                    if !only.contains(&f.name) {
                        continue;
                    }
                }
                self.body.clear();
                self.gen_func(f)?;
                bodies.push_str(&self.body);
            }
        }
        for h in &self.helpers {
            out.push_str(h);
            out.push('\n');
        }
        out.push_str(&bodies);

        if !self.emit_main {
            return Ok(out);
        }

        // main
        let main = self.prog.items.iter().find_map(|i| match i {
            Item::Func(f) if f.name == "main" => Some(f),
            _ => None,
        });
        let main = match main {
            Some(m) => m,
            None => return Err("找不到入口函数 main（build 要求存在）".into()),
        };
        let call = if main.params.is_empty() {
            "lm_fn_main(NULL)".to_string()
        } else {
            "lm_fn_main((lm_val[]){ lm_get_args() })".to_string()
        };
        out.push_str(&format!(
            "int main(int argc, char** argv) {{\n  lm_set_args(argc > 0 ? argc - 1 : 0, argv + 1);\n  lm_val r = {};\n  fflush(stdout);\n  i64 code = (r.t == T_INT) ? r.u.i : 0;\n  return (int)(code & 0xff);\n}}\n",
            call
        ));
        Ok(out)
    }

    fn gen_func(&mut self, f: &FuncDef) -> Result<(), String> {
        self.loc_file = self.func_files.get(&f.name).cloned();
        self.mutated.clear();
        collect_mutated_block(&f.body, &mut self.mutated);
        let mut sar = std::collections::HashSet::new();
        let mut sty = HashMap::new();
        // 紧凑结构体数组（SARR 槽位布局）只在 fast 后端成立：legacy 单 TU 的
        // `P[]` 声明走 `zero_of(Type::Array(_))` → 通用装箱 `T_ARR`，若这里还把
        // 它登记成 sarr，push 就会路由到 `lm_sarr_push_slot` 并在 `T_ARR` 上错解
        // `u.sa`（v0.8.0 前 `local a: Point[] = []; push(a, ...)` 段错误的根因）。
        // 所以 legacy 一律不登记 sarr，全部退回通用装箱数组路径。
        if self.fast {
            collect_sarr_candidates(&f.body, &self.structs, &mut sar, &mut sty);
        }
        self.sarrs = sar;
        self.sarr_ty = sty;
        self.strefs.clear();
        self.vtypes.clear();
        for p in &f.params {
            self.vtypes.insert(p.name.clone(), p.ty.clone());
        }
        let mut raw: HashMap<String, Type> = HashMap::new();
        collect_decl_types(&f.body, &mut raw);
        let vt = resolve_decl_types(&f.body, &raw, &self.structs);
        self.vtypes.extend(vt);
        self.scopes = vec![HashMap::new()];
        self.kinds = vec![HashMap::new()];
        self.etypes = vec![HashMap::new()];
        let sig = self.sig.get(&f.name).cloned();
        match &sig {
            Some(sig) => {
                let ps: Vec<String> = sig
                    .params
                    .iter()
                    .enumerate()
                    .map(|(i, k)| format!("{} a{}", ctype(*k), i))
                    .collect();
                self.emit(&format!(
                    "{} lm_fn_{}({}) {{",
                    ctype(sig.ret),
                    f.name,
                    ps.join(", ")
                ));
                self.indent += 1;
                self.cur_ret = sig.ret;
                self.cur_ret_ty = f.ret.clone();
                for (i, p) in f.params.iter().enumerate() {
                    let k = sig.params[i];
                    let cn = self.declare(&p.name);
                    self.set_kind(&p.name, k);
                    if k == K::Box {
                        /* 容器/结构体形参保持值语义：进来先拷一份 */
                        self.emit(&format!("lm_val {} = lm_clone(a{});", cn, i));
                        /* 标量元素数组在调用方可能以装箱数组传入：入口归一化成紧凑表示，
                           否则下面按 u.ia->d 直读会踩到 tag/payload 错位。 */
                        if let Type::Array(inner) = &p.ty {
                            if let Some(f) = norm_fn(k_of_type(inner)) {
                                self.emit(&format!("{} = {}({});", cn, f, cn));
                            }
                        }
                    } else {
                        self.emit(&format!("{} {} = a{};", ctype(k), cn, i));
                    }
                }
            }
            None => {
                self.cur_ret = K::Box;
                self.cur_ret_ty = f.ret.clone();
                self.emit(&format!("lm_val lm_fn_{}(lm_val* a) {{", f.name));
                self.indent += 1;
                for (i, p) in f.params.iter().enumerate() {
                    let cn = self.declare(&p.name);
                    self.emit(&format!("lm_val {} = lm_clone(a[{}]);", cn, i));
                }
            }
        }
        // 参数上的容器类型也要登记：a[i] / push(a,·) / #a 靠它决定是否走原生数组
        self.etypes.push(HashMap::new());
        for p in &f.params {
            match &p.ty {
                Type::Array(inner) => {
                    let t = Type::Array(inner.clone());
                    self.set_elem_type(&p.name, Some(t));
                }
                Type::Map(k, v) => {
                    let t = Type::Map(k.clone(), v.clone());
                    self.set_elem_type(&p.name, Some(t));
                }
                _ => {}
            }
        }
        // 文件名指针全局写在热递归里会占住一个跨调用寄存器（实测 fib 因此 +11.5%），
        // 只在入口 main 的 prologue 写一次；其余函数只写行号，文件沿用入口文件名。
        if f.name == "main" {
            self.emit_loc_file();
        }
        self.gen_block_inner(&f.body);
        self.etypes.pop();
        if sig.is_some() {
            if self.cur_ret == K::Box {
                self.emit("return Vvoid();");
            } else {
                self.emit("return 0;");
            }
        } else {
            self.emit("return Vvoid();");
        }
        self.indent -= 1;
        self.emit("}");
        self.cur_ret = K::Box;
        Ok(())
    }

    /// 生成块内语句（不自带花括号，调用方负责）
    fn gen_block_inner(&mut self, b: &Block) {
        self.scopes.push(HashMap::new());
        self.kinds.push(HashMap::new());
        self.etypes.push(HashMap::new());
        for (s, pos) in b.stats.iter().zip(b.poss.iter()) {
            self.gen_stat(s, pos);
        }
        self.scopes.pop();
        self.kinds.pop();
        self.etypes.pop();
    }

    fn gen_stat(&mut self, s: &Stat, pos: &crate::token::Pos) {
        // 降级口径：纯取值/控制流语句不在热循环里写全局位置；只在可能走致命出口
        // 的语句前写行号（文件在函数 prologue 写一次）。未失败时位置无人读取。
        if stat_may_fail(s) {
            self.emit_loc_line(pos.line);
        }
        match s {
            Stat::Local { binds, init } => {
                if init.is_empty() {
                    for b in binds {
                        let ann = match &b.ty {
                            Some(t) => k_of_type(t),
                            None => K::Box,
                        };
                        let cn = self.declare(&b.name);
                        if let Some(Type::Array(inner)) = &b.ty {
                            let it = Type::Array(inner.clone());
                            self.set_elem_type(&b.name, Some(it));
                        } else if let Some(Type::Map(k, v)) = &b.ty {
                            let mv = Type::Map(k.clone(), v.clone());
                            self.set_elem_type(&b.name, Some(mv));
                        }
                        if self.fast && ann != K::Box {
                            self.set_kind(&b.name, ann);
                            self.emit(&format!("{} {} = {};", ctype(ann), cn, czero(ann)));
                        } else {
                            let z = match &b.ty {
                                Some(t) => self.zero_of(t),
                                None => "Vvoid()".to_string(),
                            };
                            self.emit(&format!("lm_val {} = {};", cn, z));
                        }
                    }
                } else {
                    for (b, e) in binds.iter().zip(init) {
                        // 闭包字面量：记下签名，后面 f(...) 才知道要走 lm_call_fn
                        if let Exp::Closure { params, ret, .. } = e {
                            let ptys: Vec<Type> = params.iter().map(|p| p.ty.clone()).collect();
                            self.vtypes
                                .insert(b.name.clone(), Type::Fn(ptys, Box::new(ret.clone())));
                        } else if let Some(Type::Fn(..)) = &b.ty {
                            self.vtypes.insert(b.name.clone(), b.ty.clone().unwrap());
                        } else if let Exp::Call(callee, _) = e {
                            // 调用返回的局部：补推被调函数的声明返回类型。
                            // 否则结构体局部查不到类型，字段 Fn 推断落空，字段闭包调用
                            // 会掉到方法分派兜底（S3 / S9）。Void 返回不登记。
                            if let Exp::Name(n) = callee.as_ref() {
                                if let Some(t) = self.fn_ret.get(n).cloned() {
                                    if !matches!(t, Type::Void) {
                                        self.vtypes.insert(b.name.clone(), t);
                                    }
                                }
                            }
                        }
                        // 结构体数组：P[] 且全标量、用法安全 → 内联布局，描述符只存一份
                        if self.fast && self.sarrs.contains(&b.name) {
                            if let Some(Type::Array(inner)) = &b.ty {
                                if let Type::Named(s) = inner.as_ref() {
                                    let cn = self.declare(&b.name);
                                    self.set_elem_type(&b.name, Some(Type::Array(inner.clone())));
                                    self.set_kind(&b.name, K::Box);
                                    self.emit(&format!(
                                        "lm_val {} = lm_Vsarr(lm_sarr_new(&lm_desc_{}));",
                                        cn, s
                                    ));
                                    continue;
                                }
                            }
                        }
                        // 借用读：local p = ps[i]（p 只读）→ 直接指向数组元素，不拷贝
                        if self.fast && !self.mutated.contains(&b.name) {
                            if let Exp::Index(base, idx) = e {
                                if let Exp::Name(ps) = base.as_ref() {
                                    if self.sarrs.contains(ps) {
                                        if let Some(sty) = self.sarr_ty.get(ps).cloned() {
                                            let arr = self.resolve(ps);
                                            let iv = self.gen_exp(idx, Some(&Type::Int));
                                            let ik = self.kind;
                                            let iv = self.coerce(&iv, ik, K::I);
                                            self.nvar += 1;
                                            let sa_n = format!("sa{}", self.nvar);
                                            self.nvar += 1;
                                            let si_n = format!("si{}", self.nvar);
                                            self.emit(&format!("lm_sarr* {} = ({}).u.sa;", sa_n, arr));
                                            self.emit(&format!("i64 {} = {};", si_n, iv));
                                            self.set_elem_type(&b.name, Some(Type::Named(sty.clone())));
                                            self.strefs
                                                .insert(b.name.clone(), (sa_n, si_n, sty, pos.line));
                                            continue;
                                        }
                                    }
                                }
                            }
                        }
                        // 先生成初值（此时同名新变量还没进作用域），再决定槽位形态
                        let v = self.gen_exp(e, b.ty.as_ref());
                        let vk = self.kind;
                        let ann = match &b.ty {
                            Some(t) => k_of_type(t),
                            None => K::Box,
                        };
                        let dk = if !self.fast {
                            K::Box
                        } else if ann != K::Box {
                            ann
                        } else {
                            vk
                        };
                        let cn = self.declare(&b.name);
                        if let Some(Type::Array(inner)) = &b.ty {
                            let it = Type::Array(inner.clone());
                            self.set_elem_type(&b.name, Some(it));
                        } else if let Some(Type::Map(k, v)) = &b.ty {
                            let mv = Type::Map(k.clone(), v.clone());
                            self.set_elem_type(&b.name, Some(mv));
                        }
                        if dk != K::Box {
                            self.set_kind(&b.name, dk);
                            let vi = self.coerce(&v, vk, dk);
                            self.emit(&format!("{} {} = {};", ctype(dk), cn, vi));
                        } else {
                            let vi = self.coerce(&v, vk, K::Box);
                            if self.mutated.contains(&b.name) {
                                self.emit(&format!("lm_val {} = lm_clone({});", cn, vi));
                            } else {
                                /* 只读局部：值语义不会被观察，省掉一次深拷贝 */
                                self.emit(&format!("lm_val {} = {};", cn, vi));
                            }
                            /* 目标静态类型是标量元素数组：把值归一化成紧凑表示。
                               初值可能来自返回装箱数组的函数、或推断不出元素类型的字面量。 */
                            let tgt = match &b.ty {
                                Some(t) => Some(t.clone()),
                                None => self.vtypes.get(&b.name).cloned(),
                            };
                            if let Some(Type::Array(inner)) = tgt {
                                if let Some(f) = norm_fn(k_of_type(&inner)) {
                                    self.emit(&format!("{} = {}({});", cn, f, cn));
                                }
                            }
                        }
                    }
                }
            }
            Stat::Assign { target, value } => {
                // m[k] = m[k] + d → 单次探测完成读改写
                if self.try_map_incr(target, value) {
                    return;
                }
                let v = self.gen_exp(value, None);
                let vk = self.kind;
                self.store_lvalue(target, &v, vk);
            }
            Stat::Call(e) => {
                let v = self.gen_exp(e, None);
                self.emit(&format!("(void){};", v));
            }
            Stat::If { arms, els } => {
                self.gen_if_chain(arms, els.as_ref());
            }
            Stat::While { cond, body } => {
                // 批量 push 特化：while i < n do push(a, e); i = i + 1 end
                // 生成「一次预留 + 局部指针推进」，让这个循环能像 memcpy 一样被向量化。
                if self.try_while_push(cond, &body.stats) {
                    return;
                }
                let saved = self.hoist_enter(body);
                // 条件里可能含短路块等语句，必须每轮重新求值，
                // 不能像简单表达式那样把它提到循环外。
                self.emit("for (;;) {");
                self.indent += 1;
                let cv = self.gen_exp(cond, Some(&Type::Bool));
                let ck = self.kind;
                let c = if ck == K::Box {
                    format!("!lm_truthy({})", cv)
                } else {
                    format!("!({})", cv)
                };
                self.emit(&format!("if ({}) break;", c));
                self.gen_block_inner(body);
                self.indent -= 1;
                self.emit("}");
                self.hoist_exit(saved);
            }
            Stat::ForNum {
                var,
                lo,
                hi,
                step,
                body,
                parallel,
            } => {
                if *parallel {
                    self.gen_parfor(var, lo, hi, step.as_ref(), body);
                    return;
                }
                let lo_v = self.gen_exp(lo, Some(&Type::Int));
                let lo_k = self.kind;
                // 循环变量在循环结束后不可见：记下原来的绑定，生成完再还原
                let prev_s = self.scopes.last().unwrap().get(var.as_str()).cloned();
                let prev_k = self.kinds.last().unwrap().get(var.as_str()).cloned();
                let hi_v = self.gen_exp(hi, Some(&Type::Int));
                let hi_k = self.kind;
                let (st_v, st_k) = match step {
                    Some(e) => {
                        let v = self.gen_exp(e, Some(&Type::Int));
                        (v, self.kind)
                    }
                    None => ("1LL".to_string(), K::I),
                };
                if self.fast && lo_k == K::I && hi_k == K::I && st_k == K::I {
                    self.emit("{");
                    self.indent += 1;
                    let hv = self.ntmp(K::I);
                    self.emit(&format!("{} = {};", hv, hi_v));
                    let saved = self.hoist_enter(body);
                    let cn = self.declare(var);
                    self.set_kind(var, K::I);
                    /* 步长为常量 1 / -1 时直接发简单的 for 条件。
                       带「正负向三元」的条件虽然语义一样，但 gcc 不认它是规范计数循环，
                       循环交换、向量化、展开全部失效（实测 matmul 6.0 ms vs 1.35 ms）。 */
                    if st_v == "1LL" {
                        self.emit(&format!("i64 {} = {};", cn, lo_v));
                        self.emit(&format!("for (; {} <= {}; {} += 1) {{", cn, hv, cn));
                        self.indent += 1;
                        self.gen_block_inner(body);
                        self.indent -= 1;
                        self.emit("}");
                        self.hoist_exit(saved.clone());
                        self.indent -= 1;
                        self.emit("}");
                        self.restore_binding(var, prev_s, prev_k);
                        return;
                    }
                    if st_v == "-1LL" {
                        self.emit(&format!("i64 {} = {};", cn, lo_v));
                        self.emit(&format!("for (; {} >= {}; {} -= 1) {{", cn, hv, cn));
                        self.indent += 1;
                        self.gen_block_inner(body);
                        self.indent -= 1;
                        self.emit("}");
                        self.hoist_exit(saved.clone());
                        self.indent -= 1;
                        self.emit("}");
                        self.restore_binding(var, prev_s, prev_k);
                        return;
                    }
                    let sv = self.ntmp(K::I);
                    self.emit(&format!("{} = {};", sv, st_v));
                    self.emit(&format!("if ({} == 0) lm_fatal(\"for 的步长不能为 0\");", sv));
                    self.emit(&format!("i64 {} = {};", cn, lo_v));
                    self.emit(&format!(
                        "for (; {} > 0 ? {} <= {} : {} >= {}; {} += {}) {{",
                        sv, cn, hv, cn, hv, cn, sv
                    ));
                    self.indent += 1;
                    self.gen_block_inner(body);
                    self.indent -= 1;
                    self.emit("}");
                    self.hoist_exit(saved.clone());
                    self.indent -= 1;
                    self.emit("}");
                    self.restore_binding(var, prev_s, prev_k);
                    return;
                }
                let lo = self.coerce(&lo_v, lo_k, K::Box);
                let hi = self.coerce(&hi_v, hi_k, K::Box);
                let st = self.coerce(&st_v, st_k, K::Box);
                self.emit("{");
                self.indent += 1;
                let hi_v = self.tmp();
                self.emit(&format!("{} = {};", hi_v, hi));
                let st_v = self.tmp();
                self.emit(&format!("{} = {};", st_v, st));
                self.emit(&format!(
                    "if (lm_numi({}) == 0) lm_fatal(\"for 的步长不能为 0\");",
                    st_v
                ));
                let cn = self.declare(var);
                self.emit(&format!("lm_val {} = {};", cn, lo));
                self.emit(&format!(
                    "for (; lm_numi({s}) > 0 ? lm_numi({v}) <= lm_numi({h}) : lm_numi({v}) >= lm_numi({h}); {v} = Vint(lm_numi({v}) + lm_numi({s}))) {{",
                    s = st_v,
                    v = cn,
                    h = hi_v
                ));
                self.indent += 1;
                self.gen_block_inner(body);
                self.indent -= 1;
                self.emit("}");
                self.indent -= 1;
                self.emit("}");
                self.restore_binding(var, prev_s, prev_k);
            }
            Stat::ForIn { vars, iter, body } => {
                let it = self.gen_exp(iter, None);
                self.emit("{");
                self.indent += 1;
                let it_v = self.tmp();
                self.emit(&format!("{} = {};", it_v, it));
                // 原生元素数组：for..in 直接取 i64/double 缓冲
                for (idx, t) in [("T_IARR", "ia", "Vint"), ("T_FARR", "fa", "Vfloat"), ("T_BARR", "ba", "Vbool")]
                    .iter()
                    .enumerate()
                {
                    let (tag, fld, wrap) = *t;
                    if idx == 0 {
                        self.emit(&format!("if ({} .t == {}) {{", it_v, tag));
                    } else {
                        self.emit(&format!("}} else if ({} .t == {}) {{", it_v, tag));
                    }
                    self.indent += 1;
                    self.emit(&format!(
                        "for (i64 _j = 0; _j < {}.u.{}->len; _j++) {{",
                        it_v, fld
                    ));
                    self.indent += 1;
                    self.scopes.push(HashMap::new());
                    let d0 = self.declare(&vars[0]);
                    let d1 = if vars.len() > 1 {
                        Some(self.declare(&vars[1]))
                    } else {
                        None
                    };
                    match &d1 {
                        None => self.emit(&format!(
                            "lm_val {} = {}({}.u.{}->d[_j]);",
                            d0, wrap, it_v, fld
                        )),
                        Some(d1) => {
                            self.emit(&format!("lm_val {} = Vint(_j);", d0));
                            self.emit(&format!(
                                "lm_val {} = {}({}.u.{}->d[_j]);",
                                d1, wrap, it_v, fld
                            ));
                        }
                    }
                    self.gen_block_inner(body);
                    self.scopes.pop();
                    self.indent -= 1;
                    self.emit("}");
                    self.indent -= 1;
                }
                self.emit(&format!("}} else if ({} .t == T_ARR) {{", it_v));
                self.indent += 1;
                self.emit(&format!(
                    "for (i64 _j = 0; _j < {}.u.a->len; _j++) {{",
                    it_v
                ));
                self.indent += 1;
                self.scopes.push(HashMap::new());
                // 先占两个槽位（保证名字解析顺序稳定）
                let c0 = self.declare(&vars[0]);
                let c1 = if vars.len() > 1 {
                    Some(self.declare(&vars[1]))
                } else {
                    None
                };
                match &c1 {
                    None => self.emit(&format!(
                        "lm_val {} = {}.u.a->items[_j];",
                        c0, it_v
                    )),
                    Some(c1) => {
                        self.emit(&format!("lm_val {} = Vint(_j);", c0));
                        self.emit(&format!("lm_val {} = {}.u.a->items[_j];", c1, it_v));
                    }
                }
                self.gen_block_inner(body);
                self.scopes.pop();
                self.indent -= 1;
                self.emit("}");
                self.indent -= 1;
                self.emit(&format!("}} else if ({} .t == T_MAP) {{", it_v));
                self.indent += 1;
                self.emit(&format!(
                    "for (i64 _j = 0; _j < {}.u.m->n; _j++) {{",
                    it_v
                ));
                self.indent += 1;
                self.scopes.push(HashMap::new());
                let c0 = self.declare(&vars[0]);
                let c1 = if vars.len() > 1 {
                    Some(self.declare(&vars[1]))
                } else {
                    None
                };
                match &c1 {
                    None => self.emit(&format!(
                        "lm_val {} = {}.u.m->vals[_j];",
                        c0, it_v
                    )),
                    Some(c1) => {
                        self.emit(&format!("lm_val {} = {}.u.m->keys[_j];", c0, it_v));
                        self.emit(&format!("lm_val {} = {}.u.m->vals[_j];", c1, it_v));
                    }
                }
                self.gen_block_inner(body);
                self.scopes.pop();
                self.indent -= 1;
                self.emit("}");
                self.indent -= 1;
                self.emit("} else {");
                self.indent += 1;
                self.emit("lm_fatal(\"for..in 不能遍历该类型\");");
                self.indent -= 1;
                self.emit("}");
                self.indent -= 1;
                self.emit("}");
            }
            Stat::Return(e) => match e {
                Some(e) => {
                    let v = self.gen_exp(e, None);
                    let vk = self.kind;
                    if self.cur_ret != K::Box {
                        let r = self.coerce(&v, vk, self.cur_ret);
                        self.emit(&format!("return {};", r));
                    } else {
                        let r = self.coerce(&v, vk, K::Box);
                        self.emit(&format!("return lm_clone({});", r));
                    }
                }
                None => {
                    if self.cur_ret != K::Box {
                        self.emit("return 0;");
                    } else {
                        self.emit("return Vvoid();");
                    }
                }
            },
            Stat::Break => self.emit("break;"),
            Stat::Continue => self.emit("continue;"),
        }
    }

    /// if / elseif / else 链。
    /// 条件表达式可能产生临时变量和语句（短路块），必须落在各自的 else 作用域里，
    /// 否则会写进上一个分支的块内而越界。
    fn gen_if_chain(&mut self, arms: &[(Exp, Block)], els: Option<&Block>) {
        if arms.is_empty() {
            if let Some(b) = els {
                self.emit("{");
                self.indent += 1;
                self.gen_block_inner(b);
                self.indent -= 1;
                self.emit("}");
            }
            return;
        }
        let (c, body) = &arms[0];
        let cv = self.gen_exp(c, Some(&Type::Bool));
        let ck = self.kind;
        if ck == K::Box {
            self.emit(&format!("if (lm_truthy({})) {{", cv));
        } else {
            self.emit(&format!("if ({}) {{", cv));
        }
        self.indent += 1;
        self.gen_block_inner(body);
        self.indent -= 1;
        if arms.len() > 1 || els.is_some() {
            self.emit("} else {");
            self.indent += 1;
            self.gen_if_chain(&arms[1..], els);
            self.indent -= 1;
        }
        self.emit("}");
    }

    /// parfor：把区间切成 N 份，每份一个线程。
    /// 循环体被提升成一个独立函数，可见变量按值拷进上下文再逐线程深拷贝一份，
    /// 所以默认隔离：体内对局部变量的修改不会传回外层（跨线程只能走 shared/chan）。
    fn gen_parfor(&mut self, var: &str, lo: &Exp, hi: &Exp, step: Option<&Exp>, body: &Block) {
        let lo_t = self.tmp();
        let e = self.gen_boxed(lo, Some(&Type::Int));
        self.emit(&format!("{} = {};", lo_t, e));
        let hi_t = self.tmp();
        let e = self.gen_boxed(hi, Some(&Type::Int));
        self.emit(&format!("{} = {};", hi_t, e));
        let st_t = self.tmp();
        match step {
            Some(s) => {
                let e = self.gen_boxed(s, Some(&Type::Int));
                self.emit(&format!("{} = {};", st_t, e));
            }
            None => self.emit(&format!("{} = Vint(1);", st_t)),
        }

        self.npar += 1;
        let id = self.npar;

        // 收集当前可见变量（内层优先，同名只取最近一层）
        let mut caps: Vec<(String, String)> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for sc in self.scopes.iter().rev() {
            let mut names: Vec<&String> = sc.keys().collect();
            names.sort();
            for n in names {
                if seen.insert(n.clone()) {
                    caps.push((n.clone(), sc[n].clone()));
                }
            }
        }

        // 切走输出缓冲，生成线程函数
        let saved_body = std::mem::take(&mut self.body);
        let saved_indent = self.indent;
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_kinds = std::mem::take(&mut self.kinds);
        let saved_ret = self.cur_ret;
        // 线程函数是独立的 C 函数，看不到外层的原生槽位：捕获变量全部按箱值处理
        self.cur_ret = K::Box;
        self.body = String::new();
        self.indent = 0;

        let mut hdr = format!("typedef struct {{ i64 lo, hi, step, tid, nth;");
        for (_, c) in &caps {
            hdr.push_str(&format!(" lm_val {};", c));
        }
        hdr.push_str(&format!(" }} lm_pf_{}_ctx;
", id));
        // pthread 启动例程必须是 void* (*)(void*)：返回 void 的函数指针在新 GCC 上
        // 是硬错误（-Wincompatible-pointer-types 升级为 error），这里按 pthread 口径生成。
        hdr.push_str(&format!("static void* lm_pf_{}(void* cp) {{
", id));
        self.body.push_str(&hdr);

        self.indent = 1;
        self.emit(&format!("lm_pf_{}_ctx* c = (lm_pf_{}_ctx*)cp;", id, id));
        let mut sc = HashMap::new();
        for (n, c) in &caps {
            self.emit(&format!("lm_val {} = lm_clone(c->{});", c, c));
            sc.insert(n.clone(), c.clone());
        }
        let cn = format!("v{}_parfor_{}", self.nvar + 1, var);
        self.nvar += 1;
        sc.insert(var.to_string(), cn.clone());
        self.scopes = vec![sc];
        let mut ksc: HashMap<String, K> = HashMap::new();
        for (n, _) in &caps {
            ksc.insert(n.clone(), K::Box);
        }
        ksc.insert(var.to_string(), K::Box);
        self.kinds = vec![ksc];

        self.emit("i64 _span = (c->hi - c->lo) / c->step + 1;");
        self.emit("if (_span <= 0) return NULL;");
        self.emit("i64 _per = (_span + c->nth - 1) / c->nth;");
        self.emit("i64 _base = c->tid * _per;");
        self.emit("if (_base >= _span) return NULL;");
        self.emit("i64 _n = _span - _base < _per ? _span - _base : _per;");
        self.emit("for (i64 _k = 0; _k < _n; _k++) {");
        self.indent += 1;
        self.emit(&format!(
            "lm_val {} = Vint(c->lo + (_base + _k) * c->step);",
            cn
        ));
        self.gen_block_inner(body);
        self.indent -= 1;
        self.emit("}");
        self.indent = 0;
        self.emit("return NULL;");
        self.emit("}");

        self.helpers.push(self.body.clone());
        self.body = saved_body;
        self.indent = saved_indent;
        self.scopes = saved_scopes;
        self.kinds = saved_kinds;
        self.cur_ret = saved_ret;

        // 调用点
        self.emit("{");
        self.indent += 1;
        self.emit(&format!("lm_pf_{}_ctx c;", id));
        self.emit(&format!("c.lo = lm_numi({});", lo_t));
        self.emit(&format!("c.hi = lm_numi({});", hi_t));
        self.emit(&format!("c.step = lm_numi({});", st_t));
        for (n, c) in &caps {
            let k = self.kind_of_var(n);
            let v = self.coerce(c, k, K::Box);
            self.emit(&format!("c.{} = {};", c, v));
        }
        self.emit(&format!(
            "lm_parfor(lm_pf_{}, &c, sizeof c, lm_parfor_threads());",
            id
        ));
        self.indent -= 1;
        self.emit("}");
    }

    fn store_lvalue(&mut self, lv: &LValue, val: &str, vk: K) {
        // 结构体数组按下标写回：整元素拷贝（元素宽度由描述符决定）
        if self.sarrs.contains(&lv.base) {
            if let Some(PathSeg::Index(e)) = lv.path.first() {
                if lv.path.len() == 1 {
                    let arr = self.resolve(&lv.base);
                    let iv = self.gen_exp(e, Some(&Type::Int));
                    let ik = self.kind;
                    let iv = self.coerce(&iv, ik, K::I);
                    let v = self.as_box(val, vk);
                    self.emit(&format!("lm_sarr_set(({}).u.sa, {}, ({}).u.st);", arr, iv, v));
                    return;
                }
            }
        }
        if lv.path.is_empty() {
            let cn = self.resolve(&lv.base);
            let tk = self.kind_of_var(&lv.base);
            if tk != K::Box {
                let v = self.coerce(val, vk, tk);
                self.emit(&format!("{} = {};", cn, v));
            } else {
                let v = self.coerce(val, vk, K::Box);
                self.emit(&format!("{} = lm_clone({});", cn, v));
            }
            return;
        }
        // 原生元素数组的单层下标：直接写 i64/double 缓冲
        if lv.path.len() == 1 {
            if let PathSeg::Index(idx) = &lv.path[0] {
                if let Some(ak) = self.typed_arr_kind(&lv.base) {
                    let arr = self.resolve(&lv.base);
                    let iv = self.gen_exp(idx, Some(&Type::Int));
                    let ik = self.kind;
                    let iv = self.coerce(&iv, ik, K::I);
                    let v = self.coerce(val, vk, ak);
                    if let Some((hl, hd, _)) = self.hoist.get(&lv.base).cloned() {
                        let f = match ak {
                            K::I => "lm_iarr_setf",
                            K::F => "lm_farr_setf",
                            _ => "lm_barr_setf",
                        };
                        self.emit(&format!("{}({}, {}, {}, {});", f, hl, hd, iv, v));
                        return;
                    }
                    let (f, fld) = match ak {
                        K::I => ("lm_iarr_set", "ia"),
                        K::F => ("lm_farr_set", "fa"),
                        _ => ("lm_barr_set", "ba"),
                    };
                    self.emit(&format!("{}(({}).u.{}, {}, {});", f, arr, fld, iv, v));
                    return;
                }
            }
        }
        // map[int,int] 的单层下标：原生读写，不装箱
        if lv.path.len() == 1 {
            if let PathSeg::Index(idx) = &lv.path[0] {
                if let Some(Type::Map(kt, vt)) = self.elem_type(&lv.base) {
                    if k_of_type(&kt) == K::I && k_of_type(&vt) == K::I {
                        let m = self.gen_boxed(&Exp::Name(lv.base.clone()), None);
                        let iv = self.gen_exp(idx, Some(&Type::Int));
                        let ik = self.kind;
                        let iv = self.coerce(&iv, ik, K::I);
                        let v = self.coerce(val, vk, K::I);
                        if self.is_intmap(&lv.base) {
                            self.emit(&format!("lm_imap_set(({}).u.im, {}, {});", m, iv, v));
                        } else {
                            self.emit(&format!("lm_map_seti(({}).u.m, {}, {});", m, iv, v));
                        }
                        return;
                    }
                }
            }
        }
        // 已知元素类型的单层下标：直接写原生值
        if lv.path.len() == 1 {
            if let PathSeg::Index(idx) = &lv.path[0] {
                let ek = match self.elem_type(&lv.base) {
                    Some(t) => k_of_type(&t),
                    None => K::Box,
                };
                if ek == K::I || ek == K::F {
                    let arr = self.gen_boxed(&Exp::Name(lv.base.clone()), None);
                    let mut cur = arr;
                    let saved = std::mem::replace(&mut cur, String::new());
                    let iv = self.gen_exp(idx, Some(&Type::Int));
                    let ik = self.kind;
                    let iv = self.coerce(&iv, ik, K::I);
                    let v = self.coerce(val, vk, ek);
                    let f = if ek == K::F { "lm_setf" } else { "lm_seti" };
                    let v = self.coerce(&v, ek, K::I);
                    self.emit(&format!("{}({}, {}, {});", f, saved, iv, v));
                    return;
                }
            }
        }
        // 单层结构体字段：编译期已知字段序时按下标写
        if lv.path.len() == 1 {
            if let PathSeg::Field(fname) = &lv.path[0] {
                if let Some((idx, fk)) = self.field_info(&Exp::Name(lv.base.clone()), fname) {
                    let cur = self.resolve(&lv.base);
                    match fk {
                        K::I => {
                            let v = self.coerce(val, vk, K::I);
                            self.emit(&format!("lm_st_seti_i({}, {}, {});", cur, idx, v));
                        }
                        K::F => {
                            let v = self.coerce(val, vk, K::F);
                            self.emit(&format!("lm_st_seti_f({}, {}, {});", cur, idx, v));
                        }
                        _ => {
                            let v = self.coerce(val, vk, K::Box);
                            self.emit(&format!("lm_st_seti({}, {}, {});", cur, idx, v));
                        }
                    }
                    return;
                }
            }
        }
        // 写进容器/结构体的一律是 lm_val
        let val = &self.coerce(val, vk, K::Box);
        let mut cur = self.resolve(&lv.base);
        for (i, seg) in lv.path.iter().enumerate() {
            let last = i + 1 == lv.path.len();
            match seg {
                PathSeg::Index(e) => {
                    let idx = self.gen_boxed(e, Some(&Type::Int));
                    if last {
                        self.emit(&format!("lm_idx_set({}, {}, {});", cur, idx, val));
                    } else {
                        let t = self.tmp();
                        self.emit(&format!("{} = lm_idx_get({}, {});", t, cur, idx));
                        cur = t;
                    }
                }
                PathSeg::Field(n) => {
                    if last {
                        self.emit(&format!("lm_st_set({}, \"{}\", {});", cur, n, val));
                    } else {
                        let t = self.tmp();
                        self.emit(&format!("{} = lm_st_get({}, \"{}\");", t, cur, n));
                        cur = t;
                    }
                }
            }
        }
    }

    fn zero_of(&mut self, t: &Type) -> String {
        match t {
            Type::Int | Type::Int32 | Type::Int64 => "Vint(0)".into(),
            Type::Float => "Vfloat(0.0)".into(),
            Type::Bool => "Vbool(0)".into(),
            Type::Str => "Vstrn(\"\", 0)".into(),
            Type::Void => "Vvoid()".into(),
            Type::Ptr(_) => "Vptr(NULL)".into(),
            Type::Array(_) => "lm_Varr(lm_arr_new(0))".into(),
            Type::Map(_, v) => {
                let z = self.zero_of(v);
                format!("lm_Vmap(lm_map_new({}))", z)
            }
            Type::Chan(_) | Type::Future(_) | Type::Shared(_) | Type::Fn(_, _) => "Vvoid()".into(),
            Type::Inst(proto, _) => self.zero_of(&Type::Named(proto.clone())),
            Type::Named(n) => {
                let fields = self.structs.field_types(n).unwrap_or_default();
                let t = self.tmp();
                // 跨模块：`lm_fld_*` / `lm_knd_*` 是拥有模块的 static 文件级表，不可见；
                // 只有 `lm_desc_*` 在拥有模块是定义、在其它模块是 extern 声明，跨模块可用。
                self.emit(&format!("{} = lm_stv(lm_st_new(&lm_desc_{}));", t, n));
                for (fname, fty) in fields {
                    let z = self.zero_of(&fty);
                    self.emit(&format!("lm_st_set({}, \"{}\", {});", t, fname, z));
                }
                t
            }
        }
    }

    /// 统一入口：生成代码，并把结果的形态记进 `self.kind`
    fn gen_exp(&mut self, e: &Exp, want: Option<&Type>) -> String {
        let k = self.kind_of_exp(e, want);
        let s = self.ge(e, want);
        self.kind = k;
        s
    }

    fn ge(&mut self, e: &Exp, want: Option<&Type>) -> String {
        match e {
            Exp::Int(i) => {
                if self.fast {
                    if matches!(want, Some(Type::Float)) {
                        format!("{:?}", *i as f64)
                    } else {
                        format!("{}LL", i)
                    }
                } else if matches!(want, Some(Type::Float)) {
                    format!("Vfloat({:?})", *i as f64)
                } else {
                    format!("Vint({}LL)", i)
                }
            }
            Exp::Float(f) => {
                if self.fast {
                    format!("{:?}", f)
                } else {
                    format!("Vfloat({:?})", f)
                }
            }
            Exp::Str(s) => format!("Vstrn({}, {})", c_lit(s), s.len()),
            Exp::Bool(b) => {
                if self.fast {
                    format!("{}", if *b { 1 } else { 0 })
                } else {
                    format!("Vbool({})", if *b { 1 } else { 0 })
                }
            }
            Exp::Name(n) => self.resolve(n),
            Exp::Closure { params, ret, body } => self.gen_closure(params, ret, body),
            Exp::Unary(op, x) => {
                if *op == UnOp::Len {
                    if let Exp::Name(n) = x.as_ref() {
                        if self.sarrs.contains(n) {
                            let arr = self.resolve(n);
                            self.kind = K::I;
                            return format!("lm_sarr_len(({}).u.sa)", arr);
                        }
                        if let Some(ak) = self.typed_arr_kind(n) {
                            let arr = self.resolve(n);
                            self.kind = K::I;
                            return match ak {
                                K::I => format!("lm_iarr_len(({}).u.ia)", arr),
                                K::F => format!("lm_farr_len(({}).u.fa)", arr),
                                _ => format!("lm_barr_len(({}).u.ba)", arr),
                            };
                        }
                        if self.is_intmap(n) {
                            let m = self.resolve(n);
                            self.kind = K::I;
                            return format!("lm_imap_len(({}).u.im)", m);
                        }
                    }
                }
                let a = self.gen_exp(x, None);
                let ak = self.kind;
                if self.fast && *op != UnOp::Len && ak != K::Box {
                    match op {
                        UnOp::Not => return format!("(!({}))", a),
                        UnOp::Neg => return format!("(-({}))", a),
                        UnOp::Len => {}
                    }
                }
                let a = self.as_box(&a, ak);
                match op {
                    UnOp::Not => format!("lm_not({})", a),
                    UnOp::Neg => format!("lm_neg({})", a),
                    UnOp::Len => format!("lm_len({})", a),
                }
            }
            Exp::Binary(op, a, b) => match op {
                BinOp::And | BinOp::Or
                    if self.fast
                        && self.kind_of_exp(a, None) != K::Box
                        && self.kind_of_exp(b, None) != K::Box =>
                {
                    let t = self.ntmp(K::B);
                    let l = self.gen_exp(a, Some(&Type::Bool));
                    self.emit(&format!("if ({}) {{", l));
                    self.indent += 1;
                    if *op == BinOp::And {
                        let r = self.gen_exp(b, Some(&Type::Bool));
                        self.emit(&format!("{} = ({} != 0);", t, r));
                    } else {
                        self.emit(&format!("{} = 1;", t));
                    }
                    self.indent -= 1;
                    self.emit("} else {");
                    self.indent += 1;
                    if *op == BinOp::And {
                        self.emit(&format!("{} = 0;", t));
                    } else {
                        let r = self.gen_exp(b, Some(&Type::Bool));
                        self.emit(&format!("{} = ({} != 0);", t, r));
                    }
                    self.indent -= 1;
                    self.emit("}");
                    return t;
                }
                BinOp::And => {
                    let t = self.tmp();
                    let l = self.gen_exp(a, Some(&Type::Bool));
                    let lk = self.kind;
                    let lc = self.truthy_c(&l, lk);
                    self.emit(&format!("if ({}) {{", lc));
                    self.indent += 1;
                    let r = self.gen_exp(b, Some(&Type::Bool));
                    let rk = self.kind;
                    let rc = self.truthy_c(&r, rk);
                    self.emit(&format!("{} = Vbool({});", t, rc));
                    self.indent -= 1;
                    self.emit("} else {");
                    self.indent += 1;
                    self.emit(&format!("{} = Vbool(0);", t));
                    self.indent -= 1;
                    self.emit("}");
                    t
                }
                BinOp::Or => {
                    let t = self.tmp();
                    let l = self.gen_exp(a, Some(&Type::Bool));
                    let lk = self.kind;
                    let lc = self.truthy_c(&l, lk);
                    self.emit(&format!("if ({}) {{", lc));
                    self.indent += 1;
                    self.emit(&format!("{} = Vbool(1);", t));
                    self.indent -= 1;
                    self.emit("} else {");
                    self.indent += 1;
                    let r = self.gen_exp(b, Some(&Type::Bool));
                    let rk = self.kind;
                    let rc = self.truthy_c(&r, rk);
                    self.emit(&format!("{} = Vbool({});", t, rc));
                    self.indent -= 1;
                    self.emit("}");
                    t
                }
                _ => {
                    let ka = self.kind_of_exp(a, None);
                    let kb = self.kind_of_exp(b, None);
                    if self.fast && ka != K::Box && kb != K::Box && *op != BinOp::Cat {
                        // 先左后右生成，各自把副作用落进临时变量，顺序与解释器一致
                        let x = self.gen_exp(a, None);
                        let kx = self.kind;
                        let y = self.gen_exp(b, None);
                        let ky = self.kind;
                        let kc = if kx == K::F || ky == K::F { K::F } else { K::I };
                        let x = self.coerce(&x, kx, kc);
                        let y = self.coerce(&y, ky, kc);
                        let cmp = match op {
                            BinOp::Eq => Some("=="),
                            BinOp::Ne => Some("!="),
                            BinOp::Lt => Some("<"),
                            BinOp::Le => Some("<="),
                            BinOp::Gt => Some(">"),
                            BinOp::Ge => Some(">="),
                            _ => None,
                        };
                        if let Some(o) = cmp {
                            return format!("(({}) {} ({}))", x, o, y);
                        }
                        let arith = match op {
                            BinOp::Add => Some("+"),
                            BinOp::Sub => Some("-"),
                            BinOp::Mul => Some("*"),
                            _ => None,
                        };
                        if let Some(o) = arith {
                            return format!("(({}) {} ({}))", x, o, y);
                        }
                        // 除法/取模保留"除零报错"的语义
                        return match (op, kc) {
                            (BinOp::Div, K::F) => format!("(({}) / ({}))", x, y),
                            (BinOp::Mod, K::F) => format!("fmod(({}), ({}))", x, y),
                            // 除数是非零字面量时不会命除零路径，直接生成 C 的除法/取模
                            (BinOp::Div, _) => match b.as_ref() {
                                Exp::Int(n) if *n != 0 => format!("(({}) / ({}))", x, y),
                                _ => format!("lm_idiv(({}), ({}))", x, y),
                            },
                            (BinOp::Mod, _) => match b.as_ref() {
                                Exp::Int(n) if *n != 0 => format!("(({}) % ({}))", x, y),
                                _ => format!("lm_imod(({}), ({}))", x, y),
                            },
                            _ => unreachable!(),
                        };
                    }
                    let x = self.gen_exp(a, None);
                    let xk = self.kind;
                    let x = self.as_box(&x, xk);
                    let y = self.gen_exp(b, None);
                    let yk = self.kind;
                    let y = self.as_box(&y, yk);
                    let f = match op {
                        BinOp::Add => "lm_add",
                        BinOp::Sub => "lm_sub",
                        BinOp::Mul => "lm_mul",
                        BinOp::Div => "lm_div",
                        BinOp::Mod => "lm_mod",
                        BinOp::Cat => "lm_cat",
                        BinOp::Eq => "lm_eq",
                        BinOp::Ne => "lm_ne",
                        BinOp::Lt => "lm_lt",
                        BinOp::Le => "lm_le",
                        BinOp::Gt => "lm_gt",
                        BinOp::Ge => "lm_ge",
                        _ => unreachable!(),
                    };
                    format!("{}({}, {})", f, x, y)
                }
            },
            Exp::Call(callee, args) => {
                // 调用结果必须落进临时变量：C 对函数实参的求值顺序是未指定的，
                // 若把带副作用的调用内联进 lm_cat/lm_add 之类，兄弟表达式就会被重排。
                let v = self.gen_call(callee, args);
                let k = self.kind_of_exp(e, want);
                let t = if k == K::Box { self.tmp() } else { self.ntmp(k) };
                self.emit(&format!("{} = {};", t, v));
                t
            }
            Exp::Index(a, i) => {
                if let Exp::Name(n) = a.as_ref() {
                    // 原生元素数组：直接索引 i64/double 缓冲，不装箱
                    if let Some(ak) = self.typed_arr_kind(n) {
                        let arr = self.resolve(n);
                        let iv = self.gen_exp(i, Some(&Type::Int));
                        let ik = self.kind;
                        let iv = self.coerce(&iv, ik, K::I);
                        self.kind = ak;
                        if let Some((hl, hd, _)) = self.hoist.get(n).cloned() {
                            return match ak {
                                K::I => format!("lm_iarr_getf({}, {}, {})", hl, hd, iv),
                                K::F => format!("lm_farr_getf({}, {}, {})", hl, hd, iv),
                                _ => format!("lm_barr_getf({}, {}, {})", hl, hd, iv),
                            };
                        }
                        return match ak {
                            K::I => format!("lm_iarr_get(({}).u.ia, {})", arr, iv),
                            K::F => format!("lm_farr_get(({}).u.fa, {})", arr, iv),
                            _ => format!("lm_barr_get(({}).u.ba, {})", arr, iv),
                        };
                    }
                    if let Some(Type::Map(kt, vt)) = self.elem_type(n) {
                        if k_of_type(&kt) == K::I && k_of_type(&vt) == K::I {
                            let m = self.gen_boxed(&Exp::Name(n.clone()), None);
                            let iv = self.gen_exp(i, Some(&Type::Int));
                            let ik = self.kind;
                            let iv = self.coerce(&iv, ik, K::I);
                            self.kind = K::I;
                            if self.is_intmap(n) {
                                return format!("lm_imap_get(({}).u.im, {})", m, iv);
                            }
                            return format!("lm_map_geti(({}).u.m, {})", m, iv);
                        }
                    }
                }
                if let Exp::Name(n) = a.as_ref() {
                    if self.sarrs.contains(n) {
                        let arr = self.resolve(n);
                        let iv = self.gen_exp(i, Some(&Type::Int));
                        let ik = self.kind;
                        let iv = self.coerce(&iv, ik, K::I);
                        self.kind = K::Box;
                        return format!("lm_stv(lm_sarr_at(({}).u.sa, {}))", arr, iv);
                    }
                }
                let ek = self.kind_of_exp(e, want);
                if ek == K::I || ek == K::F || ek == K::B {
                    let x = self.gen_boxed(a, None);
                    let y = self.gen_exp(i, Some(&Type::Int));
                    let yk = self.kind;
                    let y = self.coerce(&y, yk, K::I);
                    self.kind = ek;
                    let f = if ek == K::F { "lm_getf" } else { "lm_geti" };
                    return format!("{}({}, {})", f, x, y);
                }
                let x = self.gen_boxed(a, None);
                let y = self.gen_boxed(i, Some(&Type::Int));
                format!("lm_idx_get({}, {})", x, y)
            }
            Exp::Field(a, n) => {
                // local p = ps[i] 之后的 p.f：直接按槽位取
                if let Exp::Name(v) = a.as_ref() {
                    if let Some((sa, si, sty, bline)) = self.strefs.get(v).cloned() {
                        // 越界检查在解引用时（rt.rs 的 lm_sarr_slot）才触发；位置用绑定语句行号，
                        // 与 legacy / 解释档一致（绑定点），不用当前使用语句的行号。
                        self.emit_loc_line(bline);
                        let fdefs = self.structs.field_types(&sty).unwrap_or_default();
                        if let Some(fi) = fdefs.iter().position(|(fname, _)| fname == n) {
                            let fk = k_of_type(&fdefs[fi].1);
                            let acc = format!("lm_sarr_slot({}, {})[{}]", sa, si, fi);
                            return match fk {
                                K::I => { self.kind = K::I; format!("({}).i", acc) }
                                K::F => { self.kind = K::F; format!("({}).f", acc) }
                                _ => {
                                    self.kind = K::Box;
                                    format!("lm_st_slot_get(lm_sarr_at({}, {}), {})", sa, si, fi)
                                }
                            };
                        }
                    }
                }
                // ps[i].f：直接从数组槽位取，不把元素打包成结构体
                if let Exp::Index(base, idx) = a.as_ref() {
                    if let Exp::Name(ps) = base.as_ref() {
                        if let Some(sty) = self.sarr_ty.get(ps).cloned() {
                            let fdefs = self.structs.field_types(&sty).unwrap_or_default();
                            if let Some(fi) = fdefs.iter().position(|(fname, _)| fname == n) {
                                let fk = k_of_type(&fdefs[fi].1);
                                let arr = self.resolve(ps);
                                let iv = self.gen_exp(idx, Some(&Type::Int));
                                let ik = self.kind;
                                let iv = self.coerce(&iv, ik, K::I);
                                let acc = format!("lm_sarr_slot(({}).u.sa, {})[{}]", arr, iv, fi);
                                return match fk {
                                    K::I => { self.kind = K::I; format!("({}).i", acc) }
                                    K::F => { self.kind = K::F; format!("({}).f", acc) }
                                    _ => {
                                        self.kind = K::Box;
                                        format!("lm_st_slot_get(lm_sarr_at(({}).u.sa, {}), {})", arr, iv, fi)
                                    }
                                };
                            }
                        }
                    }
                }
                let info = self.field_info(a, n);
                let x = self.gen_boxed(a, None);
                match info {
                    Some((i, K::I)) => {
                        self.kind = K::I;
                        format!("lm_st_geti_i({}, {})", x, i)
                    }
                    Some((i, K::F)) => {
                        self.kind = K::F;
                        format!("lm_st_geti_f({}, {})", x, i)
                    }
                    Some((i, _)) => {
                        self.kind = K::Box;
                        format!("lm_st_geti({}, {})", x, i)
                    }
                    None => {
                        self.kind = K::Box;
                        format!("lm_st_get({}, \"{}\")", x, n)
                    }
                }
            }
            Exp::ArrayLit(items) => {
                let elem_ty = match want {
                    Some(Type::Array(inner)) => Some((**inner).clone()),
                    _ => None,
                };
                // want 为空时不能一律退成装箱数组：`local a = [7,8]` 之后按 int[]
                // 访问会踩到 tag/payload 错位。全整数字面量的字面量在任何强制下都是
                // int[]，直接按紧凑表示生成，与带标注的路径保持一致。
                let ek = if self.fast {
                    match elem_ty.as_ref() {
                        Some(t) => k_of_type(t),
                        None => infer_lit_kind(items),
                    }
                } else {
                    K::Box
                };
                if ek == K::I || ek == K::F || ek == K::B {
                    let t = self.tmp();
                    let (ctor, pushf, fld) = match ek {
                        K::I => ("lm_Viarr(lm_iarr_new(", "lm_iarr_push", "ia"),
                        K::F => ("lm_Vfarr(lm_farr_new(", "lm_farr_push", "fa"),
                        _ => ("lm_Vbarr(lm_barr_new(", "lm_barr_push", "ba"),
                    };
                    self.emit(&format!("{} = {}{}));", t, ctor, items.len()));
                    for it in items {
                        let v = self.gen_exp(it, elem_ty.as_ref());
                        let vk = self.kind;
                        let v = self.coerce(&v, vk, ek);
                        self.emit(&format!("{}({}.u.{}, {});", pushf, t, fld, v));
                    }
                    self.kind = K::Box;
                    return t;
                }
                let t = self.tmp();
                self.emit(&format!("{} = lm_Varr(lm_arr_new({}));", t, items.len()));
                for it in items {
                    let v = self.gen_boxed(it, elem_ty.as_ref());
                    self.emit(&format!("lm_arr_push({}.u.a, {});", t, v));
                }
                t
            }
            Exp::MapLit(entries) => {
                /* map[int,int]：专用 8 字节键值表 */
                if self.fast {
                    if let Some(Type::Map(k, v)) = want {
                        if k_of_type(k) == K::I && k_of_type(v) == K::I {
                            let t = self.tmp();
                            self.emit(&format!("{} = lm_Vimap(lm_imap_new());", t));
                            for en in entries {
                                let ke = match &en.key {
                                    MapKey::Expr(e) => e.clone(),
                                    MapKey::Name(_) => continue,
                                };
                                let kv = self.gen_exp(&ke, Some(&Type::Int));
                                let kk = self.kind;
                                let kv = self.coerce(&kv, kk, K::I);
                                let vv = self.gen_exp(&en.val, Some(&Type::Int));
                                let vk2 = self.kind;
                                let vv = self.coerce(&vv, vk2, K::I);
                                self.emit(&format!("lm_imap_set(({}).u.im, {}, {});", t, kv, vv));
                            }
                            return t;
                        }
                    }
                }
                let (vt, zt) = match want {
                    Some(Type::Map(_, v)) => (Some((**v).clone()), Some((**v).clone())),
                    _ => (None, None),
                };
                let zero = match zt {
                    Some(t) => self.zero_of(&t),
                    None => "Vvoid()".into(),
                };
                let t = self.tmp();
                self.emit(&format!("{} = lm_Vmap(lm_map_new({}));", t, zero));
                for en in entries {
                    let k = match &en.key {
                        MapKey::Name(n) => format!("Vstrn({}, {})", c_lit(n.as_bytes()), n.len()),
                        MapKey::Expr(e) => self.gen_boxed(e, None),
                    };
                    let v = self.gen_boxed(&en.val, vt.as_ref());
                    self.emit(&format!("lm_map_set({}.u.m, {}, {});", t, k, v));
                }
                t
            }
            Exp::StructLit(name, _, fields) => {
                let fdefs = self.structs.field_types(name).unwrap_or_default();
                let t = self.tmp();
                self.emit(&format!("{} = lm_stv(lm_st_new(&lm_desc_{}));", t, name));
                // 未写出的字段补零值
                for (i, (fname, fty)) in fdefs.iter().enumerate() {
                    if !fields.iter().any(|(n, _)| n == fname) {
                        let z = self.zero_of(fty);
                        self.emit(&format!("lm_st_seti({}, {}, {});", t, i, z));
                    }
                }
                for (fname, fexp) in fields {
                    let fty = fdefs
                        .iter()
                        .find(|(n, _)| n == fname)
                        .map(|(_, t)| t.clone());
                    let idx = fdefs.iter().position(|(n, _)| n == fname).unwrap();
                    let fk = fty.as_ref().map(k_of_type).unwrap_or(K::Box);
                    // 标量字段直接按原生宽度求值，不再「先装箱成 lm_val 再拆回 i64」
                    if self.fast && (fk == K::I || fk == K::F) {
                        let want = if fk == K::I { Type::Int } else { Type::Float };
                        let v = self.gen_exp(fexp, Some(&want));
                        let vk = self.kind;
                        let v = self.coerce(&v, vk, fk);
                        let f = if fk == K::I { "lm_st_seti_i" } else { "lm_st_seti_f" };
                        self.emit(&format!("{}({}, {}, {});", f, t, idx, v));
                    } else {
                        let v = self.gen_boxed(fexp, fty.as_ref());
                        self.emit(&format!("lm_st_seti({}, {}, {});", t, idx, v));
                    }
                }
                t
            }
            Exp::Spawn(name, args) => {
                // 实参在调用线程求值，再交给 lm_spawn 拷进堆
                let mut vals = Vec::new();
                for a in args {
                    vals.push(self.gen_boxed(a, None));
                }
                if vals.is_empty() {
                    format!("lm_spawn(lm_fn_{}, 0, NULL)", name)
                } else {
                    format!(
                        "lm_spawn(lm_fn_{}, {}, (lm_val[]){{ {} }})",
                        name,
                        vals.len(),
                        vals.join(", ")
                    )
                }
            }
            Exp::ChanCtor(ty, cap) => {
                let c = self.gen_boxed(cap, Some(&Type::Int));
                let z = self.zero_of(ty);
                format!("lm_chan_new(lm_numi({}), {})", c, z)
            }
            Exp::SharedCtor(_, init) => {
                let v = self.gen_boxed(init, None);
                format!("lm_shared_new({})", v)
            }
            Exp::Question(inner, _) => {
                let v = self.gen_exp(inner, want);
                let vk = self.kind;
                // 内层求值后检查错误槽：有错则按当前返回类型零值提前返回，错误槽保持原样
                let zero = if self.cur_ret != K::Box {
                    czero(self.cur_ret).to_string()
                } else {
                    let ty = self.cur_ret_ty.clone();
                    self.zero_of(&ty)
                };
                self.emit(&format!("if (lm_numi(lm_has_error())) {{ return {}; }}", zero));
                // 无错：取值即内层值
                self.as_box(&v, vk)
            }
        }
    }

    /// `m[k] = m[k] + d` / `- d` → `lm_imap_incr`，省掉一遍哈希与探测。
    fn try_map_incr(&mut self, target: &LValue, value: &Exp) -> bool {
        if !self.fast {
            return false;
        }
        let k = match target.path.as_slice() {
            [PathSeg::Index(k)] => k.clone(),
            _ => return false,
        };
        if target.base.is_empty() {
            return false;
        }
        // 必须是 map[int,int]
        let is_mm = self.etypes.iter().rev().any(|m| {
            matches!(m.get(&target.base), Some(Type::Map(a, b))
                if **a == Type::Int && **b == Type::Int)
        });
        if !is_mm || self.kind_of_var(&target.base) != K::Box {
            return false;
        }
        let (op, lhs, rhs) = match value {
            Exp::Binary(op @ (BinOp::Add | BinOp::Sub), l, r) => (*op, l.as_ref(), r.as_ref()),
            _ => return false,
        };
        let rhs2 = match lhs {
            Exp::Index(b, i2) => match b.as_ref() {
                Exp::Name(n) if *n == target.base && **i2 == k => rhs,
                _ => return false,
            },
            _ => return false,
        };
        let mv = self.resolve(&target.base);
        let kv = self.gen_exp(&k, Some(&Type::Int));
        let kk = self.kind;
        let kv = self.coerce(&kv, kk, K::I);
        let dv = self.gen_exp(rhs2, Some(&Type::Int));
        let dk = self.kind;
        let dv = self.coerce(&dv, dk, K::I);
        let dv = if op == BinOp::Sub {
            format!("-({})", dv)
        } else {
            dv
        };
        self.emit(&format!("lm_imap_incr(({}).u.im, {}, {});", mv, kv, dv));
        true
    }

    /// 扫描循环体，返回「只被下标访问」的数组变量名。
    /// 判断标准：名字只出现在 `a[i]` 的读或写里；一旦作为 push 实参、函数实参、
    /// 整体赋值目标出现，就放弃提升（那些路径可能 realloc，局部指针会失效）。
    fn hoist_candidates(&self, body: &Block) -> Vec<String> {
        let mut ok: Vec<String> = Vec::new();
        let mut bad: std::collections::HashSet<String> = std::collections::HashSet::new();
        for s in &body.stats {
            self.scan_hoist_stat(s, &mut ok, &mut bad);
        }
        ok.into_iter().filter(|n| !bad.contains(n)).collect()
    }

    fn mark_ok(ok: &mut Vec<String>, n: &str) {
        if !ok.iter().any(|x| x == n) {
            ok.push(n.to_string());
        }
    }

    fn scan_hoist_stat(
        &self,
        s: &Stat,
        ok: &mut Vec<String>,
        bad: &mut std::collections::HashSet<String>,
    ) {
        match s {
            Stat::Local { binds, init } => {
                for b in binds {
                    bad.insert(b.name.clone());
                }
                for e in init {
                    self.scan_hoist_exp(e, ok, bad);
                }
            }
            Stat::Assign { target, value } => {
                if target.path.is_empty() {
                    bad.insert(target.base.clone());
                } else {
                    for seg in &target.path {
                        if let PathSeg::Index(e) = seg {
                            self.scan_hoist_exp(e, ok, bad);
                        }
                    }
                    if target.path.len() == 1 && matches!(target.path[0], PathSeg::Index(_)) {
                        Self::mark_ok(ok, &target.base);
                    } else {
                        bad.insert(target.base.clone());
                    }
                }
                self.scan_hoist_exp(value, ok, bad);
            }
            Stat::Call(e) => self.scan_hoist_exp(e, ok, bad),
            Stat::If { arms, els } => {
                for (c, b) in arms {
                    self.scan_hoist_exp(c, ok, bad);
                    for st in &b.stats {
                        self.scan_hoist_stat(st, ok, bad);
                    }
                }
                if let Some(b) = els {
                    for st in &b.stats {
                        self.scan_hoist_stat(st, ok, bad);
                    }
                }
            }
            Stat::While { cond, body } => {
                self.scan_hoist_exp(cond, ok, bad);
                for st in &body.stats {
                    self.scan_hoist_stat(st, ok, bad);
                }
            }
            Stat::ForNum {
                lo, hi, step, body, ..
            } => {
                self.scan_hoist_exp(lo, ok, bad);
                self.scan_hoist_exp(hi, ok, bad);
                if let Some(e) = step {
                    self.scan_hoist_exp(e, ok, bad);
                }
                for st in &body.stats {
                    self.scan_hoist_stat(st, ok, bad);
                }
            }
            Stat::ForIn { iter, body, .. } => {
                self.scan_hoist_exp(iter, ok, bad);
                for st in &body.stats {
                    self.scan_hoist_stat(st, ok, bad);
                }
            }
            Stat::Return(Some(e)) => self.scan_hoist_exp(e, ok, bad),
            Stat::Return(None) | Stat::Break | Stat::Continue => {}
        }
    }

    fn scan_hoist_exp(
        &self,
        e: &Exp,
        ok: &mut Vec<String>,
        bad: &mut std::collections::HashSet<String>,
    ) {
        match e {
            Exp::Index(a, i) => {
                if let Exp::Name(n) = a.as_ref() {
                    Self::mark_ok(ok, n);
                } else {
                    self.scan_hoist_exp(a, ok, bad);
                }
                self.scan_hoist_exp(i, ok, bad);
            }
            Exp::Call(f, args) => {
                if !matches!(f.as_ref(), Exp::Name(_)) {
                    self.scan_hoist_exp(f, ok, bad);
                }
                for arg in args {
                    match arg {
                        Exp::Name(n) => {
                            bad.insert(n.clone());
                        }
                        Exp::Index(base, i) => {
                            if let Exp::Name(n) = base.as_ref() {
                                Self::mark_ok(ok, n);
                            } else {
                                self.scan_hoist_exp(base, ok, bad);
                            }
                            self.scan_hoist_exp(i, ok, bad);
                        }
                        _ => self.scan_hoist_exp(arg, ok, bad),
                    }
                }
            }
            Exp::Name(n) => {
                bad.insert(n.clone());
            }
            Exp::Unary(_, x) => self.scan_hoist_exp(x, ok, bad),
            Exp::Binary(_, x, y) => {
                self.scan_hoist_exp(x, ok, bad);
                self.scan_hoist_exp(y, ok, bad);
            }
            Exp::Field(x, _) => self.scan_hoist_exp(x, ok, bad),
            Exp::ArrayLit(v) => {
                for x in v {
                    self.scan_hoist_exp(x, ok, bad);
                }
            }
            Exp::MapLit(v) => {
                for en in v {
                    match &en.key {
                        MapKey::Name(n) => {
                            bad.insert(n.clone());
                        }
                        MapKey::Expr(k) => self.scan_hoist_exp(k, ok, bad),
                    }
                    self.scan_hoist_exp(&en.val, ok, bad);
                }
            }
            Exp::StructLit(_, _, v) => {
                for (_, x) in v {
                    self.scan_hoist_exp(x, ok, bad);
                }
            }
            Exp::Spawn(_, v) => {
                for x in v {
                    self.scan_hoist_exp(x, ok, bad);
                }
            }
            Exp::ChanCtor(_, x) | Exp::SharedCtor(_, x) => self.scan_hoist_exp(x, ok, bad),
            _ => {}
        }
    }

    /// 进入循环：为候选数组生成 len / 数据指针的局部副本，返回本次插入的名字。
    fn hoist_enter(&mut self, body: &Block) -> Vec<String> {
        let mut saved = Vec::new();
        if !self.fast {
            return saved;
        }
        for n in self.hoist_candidates(body) {
            if self.hoist.contains_key(&n) {
                continue;
            }
            let ak = match self.typed_arr_kind(&n) {
                Some(k) if k == K::I || k == K::F || k == K::B => k,
                _ => continue,
            };
            let (fld, ct) = match ak {
                K::I => ("ia", "i64"),
                K::F => ("fa", "double"),
                _ => ("ba", "unsigned char"),
            };
            let arr = self.resolve(&n);
            let id = self.nhoist;
            self.nhoist += 1;
            let lv = format!("_hl{}", id);
            let dv = format!("_hd{}", id);
            self.emit(&format!("i64 {} = ({}).u.{}->len;", lv, arr, fld));
            self.emit(&format!("{}* {} = ({}).u.{}->d;", ct, dv, arr, fld));
            saved.push(n.clone());
            self.hoist.insert(n, (lv, dv, ak));
        }
        saved
    }

    fn hoist_exit(&mut self, saved: Vec<String>) {
        for n in saved {
            self.hoist.remove(&n);
        }
    }

    /// `while i < n do push(a, e); i = i + 1 end` → 预留容量后按局部指针批量写。
    /// 只在能证明语义等价时启用：循环体恰好是这两条语句，n 不含循环变量，e 不引用数组本身。
    fn try_while_push(&mut self, cond: &Exp, body: &[Stat]) -> bool {
        if !self.fast {
            return false;
        }
        // 用户定义的同名函数遮蔽了内建 push 时，不走本快路径，按普通调用生成
        let push_declared = self.prog.items.iter().any(|i| {
            matches!(i, Item::Func(f) if &f.name == "push") || matches!(i, Item::Extern(e) if &e.name == "push")
        });
        if push_declared {
            return false;
        }
        let (var, hi) = match cond {
            Exp::Binary(BinOp::Lt, a, b) => match a.as_ref() {
                Exp::Name(n) => (n.clone(), b.as_ref()),
                _ => return false,
            },
            _ => return false,
        };
        if body.len() != 2 {
            return false;
        }
        let (arr, elem) = match &body[0] {
            Stat::Call(Exp::Call(c, args)) if args.len() == 2 => match (c.as_ref(), &args[0]) {
                (Exp::Name(f), Exp::Name(a)) if f == "push" => (a.clone(), &args[1]),
                _ => return false,
            },
            _ => return false,
        };
        let ok = match &body[1] {
            Stat::Assign { target, value } => {
                target.base == var
                    && target.path.is_empty()
                    && matches!(value, Exp::Binary(BinOp::Add, l, r)
                        if matches!(l.as_ref(), Exp::Name(x) if *x == var)
                        && matches!(r.as_ref(), Exp::Int(1)))
            }
            _ => return false,
        };
        if !ok || self.kind_of_var(&var) != K::I {
            return false;
        }
        if exp_uses_name(hi, &var) || exp_uses_name(elem, &arr) {
            return false;
        }
        let ak = match self.typed_arr_kind(&arr) {
            Some(k) => k,
            None => return false,
        };
        let iv = self.resolve(&var);
        let arrv = self.resolve(&arr);
        let hiv = self.gen_exp(hi, Some(&Type::Int));
        let hk = self.kind;
        let hiv = self.coerce(&hiv, hk, K::I);
        self.nvar += 1;
        let hn = format!("hi{}", self.nvar);
        self.emit(&format!("i64 {} = {};", hn, hiv));
        self.nvar += 1;
        let dn = format!("dp{}", self.nvar);
        self.nvar += 1;
        let ln = format!("ln{}", self.nvar);
        let (res, fld, cty, ety) = match ak {
            K::I => ("lm_iarr_reserve", "ia", "i64*", Type::Int),
            K::F => ("lm_farr_reserve", "fa", "double*", Type::Float),
            _ => ("lm_barr_reserve", "ba", "unsigned char*", Type::Bool),
        };
        self.emit(&format!("if (({}) < ({})) {{", iv, hn));
        self.indent += 1;
        self.emit(&format!(
            "{}(({}).u.{}, ({}) - ({}));",
            res, arrv, fld, hn, iv
        ));
        self.emit(&format!("{} {} = ({}).u.{}->d;", cty, dn, arrv, fld));
        self.emit(&format!("i64 {} = ({}).u.{}->len;", ln, arrv, fld));
        self.emit(&format!(
            "for (; ({}) < ({}); ({}) = ({}) + 1) {{",
            iv, hn, iv, iv
        ));
        self.indent += 1;
        let x = self.gen_exp(elem, Some(&ety));
        let xk = self.kind;
        let x = self.coerce(&x, xk, ak);
        if ak == K::B {
            self.emit(&format!(
                "{}[{}++] = (unsigned char)(({}) ? 1 : 0);",
                dn, ln, x
            ));
        } else {
            self.emit(&format!("{}[{}++] = {};", dn, ln, x));
        }
        self.indent -= 1;
        self.emit("}");
        self.emit(&format!("({}).u.{}->len = {};", arrv, fld, ln));
        self.indent -= 1;
        self.emit("}");
        true
    }

    /// 闭包字面量：生成一个 helper 函数 + env 结构体，值就是 lm_mkfn(...)。
    /// 捕获方式沿用 parfor 的 lm_pf_*_ctx 思路——把外层变量按值装进一块堆内存，
    /// helper 第一个参数拿到这块内存。区别是这里能嵌套、能作为值传来传去。
    fn gen_closure(&mut self, params: &[Param], ret: &Type, body: &Block) -> String {
        self.ncl += 1;
        let id = self.ncl;

        // 候选自由变量里，只保留当前作用域真实存在的局部变量（函数名/内建不算捕获）
        let mut caps: Vec<String> = Vec::new();
        for n in crate::ast::free_vars(params, body) {
            if self.scopes.iter().any(|s| s.contains_key(&n)) && !caps.contains(&n) {
                caps.push(n);
            }
        }
        // 捕获值要在外层作用域里取，先算出来（gen_block_inner 会切走 scopes）
        let mut cap_vals: Vec<(String, String)> = Vec::new();
        for c in &caps {
            let v = match self.kind_of_var(c) {
                K::I => format!("Vint({})", self.resolve(c)),
                K::F => format!("Vfloat({})", self.resolve(c)),
                _ => self.resolve(c),
            };
            cap_vals.push((c.clone(), v));
        }

        // 保存生成状态，切到 helper 的内部
        let saved_body = std::mem::take(&mut self.body);
        let saved_indent = self.indent;
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_kinds = std::mem::take(&mut self.kinds);
        let saved_etypes = std::mem::take(&mut self.etypes);
        let saved_ret = self.cur_ret;
        let saved_ret_ty = self.cur_ret_ty.clone();
        let saved_vtypes = std::mem::take(&mut self.vtypes);
        let saved_sarrs = std::mem::take(&mut self.sarrs);
        let saved_sarr_ty = std::mem::take(&mut self.sarr_ty);
        let saved_hoist = std::mem::take(&mut self.hoist);
        let saved_strefs = std::mem::take(&mut self.strefs);
        let saved_mutated = std::mem::take(&mut self.mutated);

        self.body = String::new();
        self.indent = 0;
        self.cur_ret = K::Box; // 闭包体内一律走装箱值，先保证正确
        self.cur_ret_ty = ret.clone();

        let mut hdr = String::from("typedef struct {");
        for c in &caps {
            // env 槽统一加 cap_ 前缀：避免捕获名撞上 helper 形参（ep / argc / a）、
            // 闭包形参局部（a0 / a1 / …）或其他槽位（S5 / S7 的 C 重定义冲突）。
            hdr.push_str(&format!(" lm_val cap_{};", c));
        }
        hdr.push_str(if caps.is_empty() { " char _unused; }" } else { " }" });
        hdr.push_str(&format!(" lm_cl_{}_env;\n", id));
        hdr.push_str(&format!(
            "static lm_val lm_cl_{}(void* ep, i64 argc, lm_val* a) {{\n",
            id
        ));
        self.body.push_str(&hdr);
        self.indent = 1;
        self.emit("(void)argc;");
        let mut sc: HashMap<String, String> = HashMap::new();
        let mut ksc: HashMap<String, K> = HashMap::new();
        if !caps.is_empty() {
            self.emit(&format!("lm_cl_{}_env* e = (lm_cl_{}_env*)ep;", id, id));
        } else {
            self.emit("(void)ep;");
        }
        for c in &caps {
            let slot = format!("cap_{}", c);
            self.emit(&format!("lm_val {} = lm_clone(e->{});", slot, slot));
            sc.insert(c.clone(), slot);
            ksc.insert(c.clone(), K::Box);
        }
        for (i, p) in params.iter().enumerate() {
            let cn = format!("a{}", i);
            self.emit(&format!("lm_val {} = lm_clone(a[{}]);", cn, i));
            sc.insert(p.name.clone(), cn);
            ksc.insert(p.name.clone(), K::Box);
            self.vtypes.insert(p.name.clone(), p.ty.clone());
        }
        self.scopes = vec![sc];
        self.kinds = vec![ksc];
        self.etypes = vec![HashMap::new()];
        self.gen_block_inner(body);
        self.emit("return Vvoid();");
        self.indent = 0;
        self.emit("}");
        self.helpers.push(self.body.clone());

        // 还原外层状态
        self.body = saved_body;
        self.indent = saved_indent;
        self.scopes = saved_scopes;
        self.kinds = saved_kinds;
        self.etypes = saved_etypes;
        self.cur_ret = saved_ret;
        self.cur_ret_ty = saved_ret_ty;
        self.vtypes = saved_vtypes;
        self.sarrs = saved_sarrs;
        self.sarr_ty = saved_sarr_ty;
        self.hoist = saved_hoist;
        self.strefs = saved_strefs;
        self.mutated = saved_mutated;
        let _ = ret;

        self.kind = K::Box;
        if caps.is_empty() {
            return format!("lm_mkfn(lm_cl_{}, NULL)", id);
        }
        self.emit(&format!(
            "lm_cl_{}_env* env{} = (lm_cl_{}_env*)malloc(sizeof(lm_cl_{}_env));",
            id, id, id, id
        ));
        for (c, v) in &cap_vals {
            self.emit(&format!("env{}->cap_{} = lm_clone({});", id, c, v));
        }
        format!("lm_mkfn(lm_cl_{}, env{})", id, id)
    }

    /// 变量持有闭包时的调用：统一走 lm_call_fn（参数打包成 lm_val 数组）
    fn gen_closure_call(&mut self, n: &str, args: &[Exp]) -> Option<String> {
        match self.vtypes.get(n) {
            Some(Type::Fn(..)) => {}
            _ => return None,
        }
        if !self.scopes.iter().any(|s| s.contains_key(n)) {
            return None;
        }
        let fv = self.resolve(n);
        let t = self.tmp();
        self.emit(&format!("{} = {};", t, fv));
        let mut vals = Vec::new();
        for a in args {
            vals.push(self.gen_boxed(a, None));
        }
        let arr = if vals.is_empty() {
            "NULL".to_string()
        } else {
            format!("(lm_val[]){{ {} }}", vals.join(", "))
        };
        self.kind = K::Box;
        Some(format!("lm_call_fn({}, {}, {})", t, args.len(), arr))
    }

    fn gen_call(&mut self, callee: &Exp, args: &[Exp]) -> String {
        if let Exp::Name(n) = callee {
            if let Some(v) = self.gen_closure_call(n, args) {
                return v;
            }
            // 用户函数 / 外部声明优先于内建：同名定义遮蔽内建，与解释档、检查器口径一致。
            let is_extern = self
                .prog
                .items
                .iter()
                .any(|i| matches!(i, Item::Extern(e) if &e.name == n));
            let is_func = self
                .prog
                .items
                .iter()
                .any(|i| matches!(i, Item::Func(f) if &f.name == n));
            let declared = is_func || is_extern;
            // 原生签名的用户函数：直接按 C 标量传参，省掉参数数组与逐参 clone
            if let Some(sig) = self.sig.get(n).cloned().filter(|_| self.fast) {
                let mut vals = Vec::new();
                // 把形参的静态类型传给实参生成：`f([7,8])` 需要知道 f 收的是 int[]
                // 才能生成紧凑数组，否则实参退成装箱表示、被形参按 i64* 直读。
                let ptys = self.fn_params.get(n).cloned();
                for (i, a) in args.iter().enumerate() {
                    let want_ty = ptys.as_ref().and_then(|v| v.get(i)).cloned();
                    let v = self.gen_exp(a, want_ty.as_ref());
                    let k = self.kind;
                    let want = sig.params.get(i).copied().unwrap_or(K::Box);
                    vals.push(self.coerce(&v, k, want));
                }
                return format!("lm_fn_{}({})", n, vals.join(", "));
            }
            // push 到原生元素数组：直写缓冲，不经 lm_val（用户定义的同名函数除外）
            if n == "push" && args.len() == 2 && !declared {
                if let Exp::Name(v) = &args[0] {
                    if self.sarrs.contains(v) {
                        let arr = self.resolve(v);
                        let sa = format!("({}).u.sa", arr);
                        if let Exp::StructLit(sname, _, fields) = &args[1] {
                            self.nvar += 1;
                            let t = format!("sel{}", self.nvar);
                            self.emit(&format!("lm_slot* {} = lm_sarr_push_slot({});", t, sa));
                            let fdefs = self.structs.field_types(sname).unwrap_or_default();
                            for (i, (fname, fty)) in fdefs.iter().enumerate() {
                                if !fields.iter().any(|(n, _)| n == fname) {
                                    let f = if k_of_type(fty) == K::F { "f" } else { "i" };
                                    let z = if f == "f" { "0.0" } else { "0" };
                                    self.emit(&format!("{}[{}].{} = {};", t, i, f, z));
                                }
                            }
                            for (fname, fexp) in fields {
                                let fty = fdefs
                                    .iter()
                                    .find(|(n, _)| n == fname)
                                    .map(|(_, ty)| ty.clone());
                                let idx = fdefs.iter().position(|(n, _)| n == fname).unwrap();
                                let fk = fty.as_ref().map(k_of_type).unwrap_or(K::Box);
                                if fk == K::I || fk == K::F {
                                    let want = if fk == K::I { Type::Int } else { Type::Float };
                                    let vv = self.gen_exp(fexp, Some(&want));
                                    let vk2 = self.kind;
                                    let vv = self.coerce(&vv, vk2, fk);
                                    let f = if fk == K::I { "i" } else { "f" };
                                    self.emit(&format!("{}[{}].{} = {};", t, idx, f, vv));
                                } else {
                                    let vv = self.gen_boxed(fexp, fty.as_ref());
                                    self.emit(&format!(
                                        "*LM_ST_SLOT({}, {}) = *(lm_slot*)&({});",
                                        t, idx, vv
                                    ));
                                }
                            }
                        } else {
                            let x = self.gen_boxed(&args[1], None);
                            self.emit(&format!("lm_sarr_push({}, ({}).u.st);", sa, x));
                        }
                        return "Vvoid()".to_string();
                    }
                    if let Some(ak) = self.typed_arr_kind(v) {
                        let arr = self.resolve(v);
                        let want = match ak {
                            K::I => Type::Int,
                            K::F => Type::Float,
                            _ => Type::Bool,
                        };
                        let x = self.gen_exp(&args[1], Some(&want));
                        let xk = self.kind;
                        let x = self.coerce(&x, xk, ak);
                        let (f, fld) = match ak {
                            K::I => ("lm_iarr_push", "ia"),
                            K::F => ("lm_farr_push", "fa"),
                            _ => ("lm_barr_push", "ba"),
                        };
                        return format!("({}(({}).u.{}, {}), Vvoid())", f, arr, fld, x);
                    }
                }
            }
            // 内建：仅当没有同名用户定义时才生成内建调用
            if !declared {
                if let Some(sig) = crate::builtins::find(n) {
                    let cname = sig.c_name;
                    if n == "print" {
                        let mut vals = Vec::new();
                        for a in args {
                            vals.push(self.gen_boxed(a, None));
                        }
                        if vals.is_empty() {
                            return "lm_print(0, NULL)".to_string();
                        }
                        return format!("lm_print({}, (lm_val[]){{ {} }})", vals.len(), vals.join(", "));
                    }
                    let mut vals = Vec::new();
                    for a in args {
                        vals.push(self.gen_boxed(a, None));
                    }
                    return format!("{}({})", cname, vals.join(", "));
                }
            }
            // 用户函数 / extern
            if is_func || is_extern {
                let mut vals = Vec::new();
                for a in args {
                    vals.push(self.gen_boxed(a, None));
                }
                let prefix = if is_extern { "lm_ext_" } else { "lm_fn_" };
                if vals.is_empty() {
                    return format!("{}{}(NULL)", prefix, n);
                }
                return format!("{}{}((lm_val[]){{ {} }})", prefix, n, vals.join(", "));
            }
        }
        // 表达式形式的可调用值：数组元素里的闭包（fs[0](x)）等
        if !matches!(callee, Exp::Field(..)) {
            let cv = self.gen_boxed(callee, None);
            let fv = self.tmp();
            self.emit(&format!("{} = {};", fv, cv));
            let mut vals = Vec::new();
            for a in args {
                vals.push(self.gen_boxed(a, None));
            }
            let arr = if vals.is_empty() {
                "NULL".to_string()
            } else {
                format!("(lm_val[]){{ {} }}", vals.join(", "))
            };
            self.kind = K::Box;
            return format!("lm_call_fn({}, {}, {})", fv, args.len(), arr);
        }
        // 结构体字段闭包调用 / 方法调用：chan / future / shared
        if let Exp::Field(recv, m) = callee {
            // 字段本身是 `fn(..) -> ..`：取字段值后统一走 lm_call_fn 调闭包。
            let ft = self.type_of_exp(recv).and_then(|rt| match rt {
                Type::Named(s) => self.structs.field_types(&s).and_then(|fd| {
                    fd.iter()
                        .find(|(n, _)| n == m)
                        .map(|(_, t)| t.clone())
                }),
                _ => None,
            });
            if let Some(Type::Fn(..)) = ft {
                let cv = self.gen_boxed(callee, None);
                let fv = self.tmp();
                self.emit(&format!("{} = {};", fv, cv));
                let mut vals = Vec::new();
                for a in args {
                    vals.push(self.gen_boxed(a, None));
                }
                let arr = if vals.is_empty() {
                    "NULL".to_string()
                } else {
                    format!("(lm_val[]){{ {} }}", vals.join(", "))
                };
                self.kind = K::Box;
                return format!("lm_call_fn({}, {}, {})", fv, args.len(), arr);
            }
            let r = self.gen_boxed(recv, None);
            let rt = self.tmp();
            self.emit(&format!("{} = {};", rt, r));
            let mut vals = vec![rt.clone()];
            for a in args {
                vals.push(self.gen_boxed(a, None));
            }
            let f = match m.as_str() {
                "send" => "lm_chan_send",
                "recv" => "lm_chan_recv",
                "close" => "lm_chan_close",
                "is_closed" => "lm_chan_is_closed",
                "len" => "lm_chan_len",
                "get" => "lm_future_get",
                "load" => "lm_shared_load",
                "store" => "lm_shared_store",
                "fetch_add" => "lm_shared_fetch_add",
                "compare_exchange" => "lm_shared_cas",
                // 认不出的形状：不再静默返回 Vvoid 吞掉调用，明确运行时报错。
                other => {
                    return format!(
                        "lm_fatal(\"codegen: 无法识别的成员调用 {}\"), Vvoid()",
                        other
                    );
                }
            };
            return format!("{}({})", f, vals.join(", "));
        }
        "Vvoid()".to_string()
    }
}

/// 字节串 → C 字符串字面量（八进制转义，避免 \x 贪婪）
fn c_lit(bytes: &[u8]) -> String {
    let mut s = String::from("\"");
    for &b in bytes {
        match b {
            b'"' => s.push_str("\\\""),
            b'\\' => s.push_str("\\\\"),
            b'\n' => s.push_str("\\n"),
            b'\t' => s.push_str("\\t"),
            b'\r' => s.push_str("\\r"),
            0x20..=0x7e => s.push(b as char),
            _ => {
                let _ = write!(s, "\\{:03o}", b);
            }
        }
    }
    s.push('"');
    s
}

/// 单个 ABI 类型的 (C 形参类型, 实参转换, 返回值转换)。
/// 返回 None 表示该类型不支持跨 FFI 边界。
fn ffi_abi(t: &Type) -> Option<(&'static str, String, String)> {
    match t {
        Type::Int => Some(("i64", "lm_ffi_i(a[0])".to_string(), "Vint((i64)lm_r)".to_string())),
        // 边界宽度标注：按 C 侧真实宽度取值，返回时再统一提升成 64 位 int
        Type::Int32 => Some((
            "int32_t",
            "lm_ffi_i32(a[0])".to_string(),
            "Vint((i64)lm_r)".to_string(),
        )),
        Type::Int64 => Some((
            "int64_t",
            "lm_ffi_i(a[0])".to_string(),
            "Vint((i64)lm_r)".to_string(),
        )),
        Type::Float => Some(("double", "lm_ffi_f(a[0])".to_string(), "Vfloat(lm_r)".to_string())),
        Type::Bool => Some(("int", "lm_ffi_b(a[0])".to_string(), "Vbool(lm_r)".to_string())),
        Type::Str => Some((
            "const char*",
            "lm_ffi_s(a[0])".to_string(),
            "lm_ffi_rs(lm_r)".to_string(),
        )),
        _ => None,
    }
}

/// 生成 extern 的包装函数文本。签名里出现 FFI 不支持的类型时退化为明确报错的桩
/// （正常情况下 checker 的 E3018 已经在前面拦住了）。
fn ffi_wrapper(e: &ExternDef) -> String {
    let lib = e
        .lib
        .as_ref()
        .map(|b| String::from_utf8_lossy(b).to_string())
        .unwrap_or_default();
    let mut out = String::new();
    let _ = writeln!(out, "lm_val lm_ext_{}(lm_val* a) {{", e.name);
    let _ = writeln!(out, "  (void)a;");

    let mut ctys = Vec::new();
    let mut casts = Vec::new();
    let mut ok = true;
    for (i, p) in e.params.iter().enumerate() {
        match ffi_abi(&p.ty) {
            Some((cty, _, _)) => {
                ctys.push(cty);
                casts.push(match &p.ty {
                    Type::Int => format!("lm_ffi_i(a[{}])", i),
                    Type::Int32 => format!("lm_ffi_i32(a[{}])", i),
                    Type::Int64 => format!("lm_ffi_i(a[{}])", i),
                    Type::Float => format!("lm_ffi_f(a[{}])", i),
                    Type::Bool => format!("lm_ffi_b(a[{}])", i),
                    _ => format!("lm_ffi_s(a[{}])", i),
                });
            }
            None => {
                ok = false;
            }
        }
    }
    let ret_conv = match &e.ret {
        Type::Void => Some(None),
        t => ffi_abi(t).map(|(_, _, c)| Some(c)),
    };
    if ret_conv.is_none() {
        ok = false;
    }

    if !ok {
        let _ = writeln!(
            out,
            "  lm_fatal(\"extern {}\" 的签名含 FFI 不支持的类型（只支持 int/float/bool/string/void）\");",
            e.name
        );
        let _ = writeln!(out, "  return Vvoid();");
        let _ = writeln!(out, "}}");
        return out;
    }

    let args = if ctys.is_empty() {
        "void".to_string()
    } else {
        ctys.join(", ")
    };
    let _ = writeln!(out, "  static void* lm_p = NULL;");
    let _ = writeln!(
        out,
        "  if (!lm_p) lm_p = lm_ffi_sym(\"{}\", \"{}\");",
        escape_c(&lib),
        e.name
    );
    match (&e.ret, ret_conv.unwrap()) {
        (Type::Void, _) => {
            let _ = writeln!(out, "  typedef void (*lm_ft)({});", args);
            let _ = writeln!(out, "  lm_ft lm_f = (lm_ft)lm_p;");
            let _ = writeln!(out, "  lm_f({});", casts.join(", "));
            let _ = writeln!(out, "  return Vvoid();");
        }
        (ret, Some(conv)) => {
            let cty = ffi_abi(ret).unwrap().0;
            let _ = writeln!(out, "  typedef {} (*lm_ft)({});", cty, args);
            let _ = writeln!(out, "  lm_ft lm_f = (lm_ft)lm_p;");
            let _ = writeln!(out, "  {} lm_r = lm_f({});", cty, casts.join(", "));
            let _ = writeln!(out, "  return {};", conv);
        }
        _ => unreachable!(),
    }
    let _ = writeln!(out, "}}");
    out
}

fn escape_c(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

// ---------- 预扫：哪些函数被 spawn 引用 ----------
// spawn 的线程入口固定是 lm_val(lm_val*)，这些函数不能改成原生签名。
fn collect_spawn(b: &Block, out: &mut std::collections::HashSet<String>) {
    for st in &b.stats {
        walk_stat(st, out);
    }
}

fn walk_stat(st: &Stat, out: &mut std::collections::HashSet<String>) {
    match st {
        Stat::Local { init, .. } => {
            for e in init {
                walk_exp(e, out);
            }
        }
        Stat::Assign { target, value } => {
            walk_exp(value, out);
            for seg in &target.path {
                if let PathSeg::Index(e) = seg {
                    walk_exp(e, out);
                }
            }
        }
        Stat::Call(e) | Stat::Return(Some(e)) => walk_exp(e, out),
        Stat::If { arms, els } => {
            for (c, b) in arms {
                walk_exp(c, out);
                collect_spawn(b, out);
            }
            if let Some(b) = els {
                collect_spawn(b, out);
            }
        }
        Stat::While { cond, body } => {
            walk_exp(cond, out);
            collect_spawn(body, out);
        }
        Stat::ForNum { lo, hi, step, body, .. } => {
            walk_exp(lo, out);
            walk_exp(hi, out);
            if let Some(s) = step {
                walk_exp(s, out);
            }
            collect_spawn(body, out);
        }
        Stat::ForIn { iter, body, .. } => {
            walk_exp(iter, out);
            collect_spawn(body, out);
        }
        _ => {}
    }
}

fn walk_exp(e: &Exp, out: &mut std::collections::HashSet<String>) {
    match e {
        Exp::Spawn(n, args) => {
            out.insert(n.clone());
            for a in args {
                walk_exp(a, out);
            }
        }
        Exp::Unary(_, x) => walk_exp(x, out),
        Exp::Binary(_, a, b) => {
            walk_exp(a, out);
            walk_exp(b, out);
        }
        Exp::Call(c, args) => {
            walk_exp(c, out);
            for a in args {
                walk_exp(a, out);
            }
        }
        Exp::Index(a, i) => {
            walk_exp(a, out);
            walk_exp(i, out);
        }
        Exp::Field(a, _) => walk_exp(a, out),
        Exp::ArrayLit(items) => {
            for i in items {
                walk_exp(i, out);
            }
        }
        Exp::MapLit(entries) => {
            for en in entries {
                if let MapKey::Expr(k) = &en.key {
                    walk_exp(k, out);
                }
                walk_exp(&en.val, out);
            }
        }
        Exp::StructLit(_, _, fs) => {
            for (_, v) in fs {
                walk_exp(v, out);
            }
        }
        Exp::ChanCtor(_, c) => walk_exp(c, out),
        Exp::SharedCtor(_, i) => walk_exp(i, out),
        _ => {}
    }
}

/// 收集「可能被写」的局部变量名。宁可多收（保守）：被写就保留深拷贝。
/* ---------- 结构体数组（内联布局）的安全启用分析 ----------
   只有「构造 → push → 按下标读」这一种用法能走 sarr；一旦出现写回、
   传参、整体赋值或 for..in 遍历，就退回通用 T_ARR，保证语义完全一致。 */
fn sarr_is_packed(structs: &StructTable, s: &str) -> bool {
    match structs.field_types(s) {
        Some(fs) => !fs.is_empty() && fs.iter().all(|(_, t)| matches!(k_of_type(t), K::I | K::F)),
        None => false,
    }
}

fn sarr_find_locals(b: &Block, structs: &StructTable, out: &mut Vec<(String, String)>) {
    for st in &b.stats {
        match st {
            Stat::Local { binds, init } => {
                for (i, bd) in binds.iter().enumerate() {
                    let ty = match &bd.ty { Some(t) => t, None => continue };
                    if let Type::Array(inner) = ty {
                        if let Type::Named(s) = inner.as_ref() {
                            if sarr_is_packed(structs, s) {
                                let ok = match init.get(i) {
                                    None => true,
                                    Some(Exp::ArrayLit(items)) => items.is_empty(),
                                    _ => false,
                                };
                                if ok { out.push((bd.name.clone(), s.clone())); }
                            }
                        }
                    }
                }
            }
            Stat::If { arms, els } => {
                for (_, bb) in arms { sarr_find_locals(bb, structs, out); }
                if let Some(bb) = els { sarr_find_locals(bb, structs, out); }
            }
            Stat::While { body, .. } => sarr_find_locals(body, structs, out),
            Stat::ForNum { body, .. } => sarr_find_locals(body, structs, out),
            Stat::ForIn { body, .. } => sarr_find_locals(body, structs, out),
            _ => {}
        }
    }
}

fn sarr_scan_block(b: &Block, cands: &std::collections::HashSet<String>, bad: &mut std::collections::HashSet<String>) {
    for st in &b.stats { sarr_scan_stat(st, cands, bad); }
}

fn sarr_scan_stat(st: &Stat, cands: &std::collections::HashSet<String>, bad: &mut std::collections::HashSet<String>) {
    match st {
        Stat::Local { init, .. } => {
            for e in init { sarr_scan_exp(e, cands, bad); }
        }
        Stat::Assign { target, value } => {
            if cands.contains(&target.base) { bad.insert(target.base.clone()); }
            for seg in &target.path {
                if let PathSeg::Index(e) = seg { sarr_scan_exp(e, cands, bad); }
            }
            sarr_scan_exp(value, cands, bad);
        }
        Stat::Call(e) => sarr_scan_exp(e, cands, bad),
        Stat::Return(Some(e)) => sarr_scan_exp(e, cands, bad),
        Stat::If { arms, els } => {
            for (c, bb) in arms { sarr_scan_exp(c, cands, bad); sarr_scan_block(bb, cands, bad); }
            if let Some(bb) = els { sarr_scan_block(bb, cands, bad); }
        }
        Stat::While { cond, body } => {
            sarr_scan_exp(cond, cands, bad);
            sarr_scan_block(body, cands, bad);
        }
        Stat::ForNum { lo, hi, step, body, .. } => {
            sarr_scan_exp(lo, cands, bad);
            sarr_scan_exp(hi, cands, bad);
            if let Some(s) = step { sarr_scan_exp(s, cands, bad); }
            sarr_scan_block(body, cands, bad);
        }
        Stat::ForIn { iter, body, .. } => {
            if let Exp::Name(n) = iter { if cands.contains(n) { bad.insert(n.clone()); } }
            sarr_scan_exp(iter, cands, bad);
            sarr_scan_block(body, cands, bad);
        }
        _ => {}
    }
}

fn sarr_scan_exp(e: &Exp, cands: &std::collections::HashSet<String>, bad: &mut std::collections::HashSet<String>) {
    match e {
        Exp::Name(n) => { if cands.contains(n) { bad.insert(n.clone()); } }
        Exp::Index(a, i) => {
            match a.as_ref() {
                Exp::Name(n) if cands.contains(n) => {}
                _ => sarr_scan_exp(a, cands, bad),
            }
            sarr_scan_exp(i, cands, bad);
        }
        Exp::Unary(UnOp::Len, x) => {
            if let Exp::Name(n) = x.as_ref() { if cands.contains(n) { return; } }
            sarr_scan_exp(x, cands, bad);
        }
        Exp::Unary(_, x) => sarr_scan_exp(x, cands, bad),
        Exp::Binary(_, a, b) => { sarr_scan_exp(a, cands, bad); sarr_scan_exp(b, cands, bad); }
        Exp::Call(c, args) => {
            let is_push = matches!(c.as_ref(), Exp::Name(n) if n == "push");
            if is_push && args.len() == 2 {
                if let Exp::Name(n) = &args[0] {
                    if cands.contains(n) { sarr_scan_exp(&args[1], cands, bad); return; }
                }
            }
            sarr_scan_exp(c, cands, bad);
            for a in args { sarr_scan_exp(a, cands, bad); }
        }
        Exp::Field(a, _) => sarr_scan_exp(a, cands, bad),
        Exp::ArrayLit(items) => for it in items { sarr_scan_exp(it, cands, bad); },
        Exp::StructLit(_, _, fields) => for (_, v) in fields { sarr_scan_exp(v, cands, bad); },
        _ => {}
    }
}

fn collect_sarr_candidates(
    b: &Block,
    structs: &StructTable,
    out: &mut std::collections::HashSet<String>,
    tys: &mut HashMap<String, String>,
) {
    let mut cands: Vec<(String, String)> = Vec::new();
    sarr_find_locals(b, structs, &mut cands);
    if cands.is_empty() { return; }
    let set: std::collections::HashSet<String> = cands.iter().map(|(n, _)| n.clone()).collect();
    let mut bad = std::collections::HashSet::new();
    sarr_scan_block(b, &set, &mut bad);
    for (n, s) in cands {
        if !bad.contains(&n) {
            out.insert(n.clone());
            tys.insert(n, s);
        }
    }
}

fn collect_mutated_block(b: &Block, out: &mut std::collections::HashSet<String>) {
    for st in &b.stats {
        collect_mutated_stat(st, out);
    }
}

fn collect_mutated_stat(st: &Stat, out: &mut std::collections::HashSet<String>) {
    match st {
        Stat::Local { init, .. } => {
            for e in init {
                collect_mutated_exp(e, out);
            }
        }
        Stat::Assign { target, value } => {
            out.insert(target.base.clone());
            collect_mutated_exp(value, out);
        }
        Stat::Call(e) => collect_mutated_exp(e, out),
        Stat::Return(Some(e)) => collect_mutated_exp(e, out),
        Stat::If { arms, els } => {
            for (c, b) in arms {
                collect_mutated_exp(c, out);
                collect_mutated_block(b, out);
            }
            if let Some(b) = els {
                collect_mutated_block(b, out);
            }
        }
        Stat::While { cond, body } => {
            collect_mutated_exp(cond, out);
            collect_mutated_block(body, out);
        }
        Stat::ForNum { lo, hi, step, body, .. } => {
            collect_mutated_exp(lo, out);
            collect_mutated_exp(hi, out);
            if let Some(s) = step {
                collect_mutated_exp(s, out);
            }
            collect_mutated_block(body, out);
        }
        Stat::ForIn { iter, body, .. } => {
            collect_mutated_exp(iter, out);
            collect_mutated_block(body, out);
        }
        _ => {}
    }
}

fn collect_mutated_exp(e: &Exp, out: &mut std::collections::HashSet<String>) {
    match e {
        Exp::Unary(_, a) => collect_mutated_exp(a, out),
        Exp::Binary(_, a, b) => {
            collect_mutated_exp(a, out);
            collect_mutated_exp(b, out);
        }
        Exp::Call(c, args) => {
            /* 实参可能被调用的函数改写，也用于 push 的值逃逸：一律按可能被写处理 */
            if let Exp::Name(_) = **c {
            } else {
                collect_mutated_exp(c, out);
            }
            for a in args {
                if let Exp::Name(n) = a {
                    out.insert(n.clone());
                }
                collect_mutated_exp(a, out);
            }
        }
        Exp::Index(a, b) => {
            collect_mutated_exp(a, out);
            collect_mutated_exp(b, out);
        }
        Exp::Field(a, _) => collect_mutated_exp(a, out),
        Exp::ArrayLit(v) => {
            for a in v {
                collect_mutated_exp(a, out);
            }
        }
        Exp::Spawn(_, v) => {
            for a in v {
                if let Exp::Name(n) = a {
                    out.insert(n.clone());
                }
                collect_mutated_exp(a, out);
            }
        }
        Exp::MapLit(entries) => {
            for en in entries {
                if let MapKey::Expr(k) = &en.key {
                    collect_mutated_exp(k, out);
                }
                collect_mutated_exp(&en.val, out);
            }
        }
        Exp::StructLit(_, _, fs) => {
            for (_, fe) in fs {
                collect_mutated_exp(fe, out);
            }
        }
        Exp::ChanCtor(_, a) | Exp::SharedCtor(_, a) => collect_mutated_exp(a, out),
        _ => {}
    }
}

/// 收集带显式类型标注的 local（同名不同类型时删除，表示不可推断）
fn collect_decl_types(b: &Block, out: &mut HashMap<String, Type>) {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    collect_decl_types_inner(b, out, &mut seen);
}

fn collect_decl_types_inner(
    b: &Block,
    out: &mut HashMap<String, Type>,
    seen: &mut std::collections::HashSet<String>,
) {
    for st in &b.stats {
        match st {
            Stat::Local { binds, .. } => {
                for bd in binds {
                    if let Some(ty) = &bd.ty {
                        /* 同名重复声明：类型不可靠，整条剔除 */
                        if !seen.insert(bd.name.clone()) {
                            out.remove(&bd.name);
                            continue;
                        }
                        out.insert(bd.name.clone(), ty.clone());
                    }
                }
            }
            Stat::If { arms, els } => {
                for (_, bb) in arms {
                    collect_decl_types_inner(bb, out, seen);
                }
                if let Some(bb) = els {
                    collect_decl_types_inner(bb, out, seen);
                }
            }
            Stat::While { body, .. }
            | Stat::ForNum { body, .. }
            | Stat::ForIn { body, .. } => collect_decl_types_inner(body, out, seen),
            _ => {}
        }
    }
}

/// 无标注的 local：按初始化表达式补推（顺序近似源码顺序）
fn exp_uses_name(e: &Exp, n: &str) -> bool {
    match e {
        Exp::Name(x) => x == n,
        Exp::Int(_) | Exp::Float(_) | Exp::Str(_) | Exp::Bool(_) => false,
        Exp::Unary(_, a) => exp_uses_name(a, n),
        Exp::Binary(_, a, b) => exp_uses_name(a, n) || exp_uses_name(b, n),
        Exp::Call(c, args) => exp_uses_name(c, n) || args.iter().any(|a| exp_uses_name(a, n)),
        Exp::Index(a, b) => exp_uses_name(a, n) || exp_uses_name(b, n),
        Exp::Field(a, _) => exp_uses_name(a, n),
        Exp::ArrayLit(v) => v.iter().any(|a| exp_uses_name(a, n)),
        Exp::StructLit(_, _, fields) => fields.iter().any(|(_, v)| exp_uses_name(v, n)),
        Exp::ChanCtor(_, a) => exp_uses_name(a, n),
        Exp::SharedCtor(_, a) => exp_uses_name(a, n),
        Exp::Spawn(_, args) => args.iter().any(|a| exp_uses_name(a, n)),
        _ => true,
    }
}

fn resolve_decl_types(
    b: &Block,
    raw: &HashMap<String, Type>,
    structs: &StructTable,
) -> HashMap<String, Type> {
    let mut env = raw.clone();
    walk_infer(b, &mut env, structs);
    env
}

fn infer_exp_type(
    e: &Exp,
    env: &HashMap<String, Type>,
    structs: &StructTable,
) -> Option<Type> {
    match e {
        Exp::Name(n) => env.get(n).cloned(),
        Exp::Field(a, f) => match infer_exp_type(a, env, structs)? {
            Type::Named(t) => structs
                .field_types(&t)?
                .iter()
                .find(|(n, _)| n == f)
                .map(|(_, ty)| ty.clone()),
            _ => None,
        },
        Exp::Index(a, _) => match infer_exp_type(a, env, structs)? {
            Type::Array(inner) => Some(*inner),
            _ => None,
        },
        Exp::StructLit(n, _, _) => Some(Type::Named(n.clone())),
        _ => None,
    }
}

fn walk_infer(b: &Block, env: &mut HashMap<String, Type>, structs: &StructTable) {
    for st in &b.stats {
        match st {
            Stat::Local { binds, init } => {
                for (i, bd) in binds.iter().enumerate() {
                    if bd.ty.is_some() {
                        continue;
                    }
                    if let Some(e) = init.get(i) {
                        if let Some(t) = infer_exp_type(e, env, structs) {
                            env.insert(bd.name.clone(), t);
                        }
                    }
                }
            }
            Stat::If { arms, els } => {
                for (_, bb) in arms {
                    walk_infer(bb, env, structs);
                }
                if let Some(bb) = els {
                    walk_infer(bb, env, structs);
                }
            }
            Stat::While { body, .. }
            | Stat::ForNum { body, .. }
            | Stat::ForIn { body, .. } => walk_infer(body, env, structs),
            _ => {}
        }
    }
}

/// 生成"一个模块"的 C：只含 `only` 里的函数体，`emit_main` 决定是否附带 C 的 main。
/// 前导部分（struct 描述表、全量函数原型）每个模块都完整输出，都是 static 或声明，
/// 链接期不会冲突；函数定义本身是外部链接（P2 之后跨 .o 互相调用）。
pub fn generate_fast_module(
    prog: &Program,
    only: Option<&std::collections::HashSet<String>>,
    emit_main: bool,
    owned_structs: Option<&[String]>,
) -> Result<String, String> {
    generate_fast_module_owning(prog, only, emit_main, owned_structs, true)
}

/// 同上，但显式指定本单元是否生成 extern 包装定义。
/// 分单元编译只有第一个模块传 true，其余传 false —— 否则 `lm_ext_x` 会重复定义。
pub fn generate_fast_module_owning(
    prog: &Program,
    only: Option<&std::collections::HashSet<String>>,
    emit_main: bool,
    owned_structs: Option<&[String]>,
    own_wrappers: bool,
) -> Result<String, String> {
    let mut cg = Cg::new(prog, true);
    cg.only = only.map(|s| s.iter().cloned().collect());
    cg.emit_main = emit_main;
    cg.owned_structs = owned_structs.map(|s| s.iter().cloned().collect());
    cg.own_wrappers = own_wrappers;
    cg.run()
}
