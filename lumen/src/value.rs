//! 运行时值模型，严格对齐 DESIGN §5.3：
//! - int/float/bool 拷贝
//! - string 共享不可变存储
//! - 数组/映射 = 引用（Rc 共享同一缓冲）
//! - 结构体 = 值类型（赋值/传参深拷贝），但其中数组/映射字段拷的是句柄

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

#[derive(Clone, Debug)]
pub enum Value {
    Void,
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(Rc<Vec<u8>>),
    Arr(Rc<RefCell<Vec<Value>>>),
    Map(Rc<RefCell<MapVal>>),
    Struct(Rc<StructVal>),
    Ptr(usize),
    Func(String),
    Chan(Rc<ChanVal>),
    Future(Rc<FutureVal>),
    Shared(Rc<SharedVal>),
    /// 闭包：形参/返回类型/函数体 + 创建时按值快照的捕获变量
    Closure(Rc<ClosureVal>),
}

#[derive(Clone, Debug)]
pub struct ClosureVal {
    pub params: Vec<crate::ast::Param>,
    pub ret: crate::ast::Type,
    pub body: crate::ast::Block,
    /// 捕获变量（按值，与 C 后端的 env 结构体一一对应）
    pub caps: Vec<(String, Value)>,
}

#[derive(Debug)]
pub struct StructVal {
    pub name: String,
    /// 字段顺序与声明一致，便于打印与 C 后端对齐
    pub fields: Vec<String>,
    pub vals: RefCell<Vec<Value>>,
}

impl StructVal {
    pub fn get(&self, field: &str) -> Option<Value> {
        let i = self.fields.iter().position(|f| f == field)?;
        Some(self.vals.borrow()[i].clone())
    }
    pub fn set(&self, field: &str, v: Value) {
        if let Some(i) = self.fields.iter().position(|f| f == field) {
            self.vals.borrow_mut()[i] = v;
        }
    }
}

/// 映射的键：只允许 int / float / bool / string（DESIGN §5.1）
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Key {
    Int(i64),
    Float(u64),
    Bool(bool),
    Str(Vec<u8>),
}

#[derive(Debug)]
pub struct MapVal {
    /// 插入顺序，保证遍历可复现
    pub order: Vec<Key>,
    pub map: HashMap<Key, Value>,
    /// 值类型 V 的零值；读缺失键时返回它（DESIGN §7.3）
    pub zero: Value,
}

impl Default for MapVal {
    fn default() -> Self {
        MapVal {
            order: Vec::new(),
            map: HashMap::new(),
            zero: Value::Void,
        }
    }
}

impl MapVal {
    pub fn set(&mut self, k: Key, v: Value) {
        if !self.map.contains_key(&k) {
            self.order.push(k.clone());
        }
        self.map.insert(k, v);
    }
    pub fn get(&self, k: &Key) -> Option<&Value> {
        self.map.get(k)
    }
}

#[derive(Debug)]
pub struct ChanVal {
    pub inner: RefCell<Vec<Value>>,
    pub closed: std::cell::Cell<bool>,
    pub zero: Value,
}

#[derive(Debug)]
pub struct FutureVal {
    pub state: RefCell<Option<Value>>,
}

#[derive(Debug)]
pub struct SharedVal {
    pub v: RefCell<Value>,
}

impl Value {
    pub fn str(s: impl Into<Vec<u8>>) -> Value {
        Value::Str(Rc::new(s.into()))
    }
    pub fn arr() -> Value {
        Value::Arr(Rc::new(RefCell::new(Vec::new())))
    }
    pub fn emptymap() -> Value {
        Value::Map(Rc::new(RefCell::new(MapVal::default())))
    }

    pub fn as_bytes(&self) -> Vec<u8> {
        match self {
            Value::Str(s) => (**s).clone(),
            _ => Vec::new(),
        }
    }

    pub fn is_void(&self) -> bool {
        matches!(self, Value::Void)
    }

    /// 深拷贝：用于结构体赋值/传参/返回，以及跨线程传参。
    /// 按 §5.3：数组/映射是引用类型，**只拷句柄**（共享同一缓冲）；
    /// 结构体逐字段递归拷贝。若把数组缓冲也克隆，就违反了"同 Lua table"的语义。
    pub fn deep_copy(&self) -> Value {
        match self {
            Value::Struct(s) => {
                let vals: Vec<Value> = s.vals.borrow().iter().map(|v| v.deep_copy()).collect();
                Value::Struct(Rc::new(StructVal {
                    name: s.name.clone(),
                    fields: s.fields.clone(),
                    vals: RefCell::new(vals),
                }))
            }
            other => other.clone(),
        }
    }

    /// 零值（DESIGN §9）
    pub fn zero_of(ty: &crate::ast::Type, structs: &StructTable) -> Value {
        use crate::ast::Type::*;
        match ty {
            Int | Int32 | Int64 => Value::Int(0),
            Float => Value::Float(0.0),
            Bool => Value::Bool(false),
            Str => Value::str(Vec::new()),
            Void => Value::Void,
            Ptr(_) => Value::Ptr(0),
            Array(_) => Value::arr(),
            Map(_, _) => Value::emptymap(),
            Chan(_) => Value::Void,
            Future(_) => Value::Void,
            Shared(_) => Value::Void,
            Fn(_, _) => Value::Void,
            Inst(n, _) => Value::zero_of(&Named(n.clone()), structs),
            Named(n) => match structs.field_types(n) {
                Some(fields) => Value::Struct(Rc::new(StructVal {
                    name: n.clone(),
                    fields: fields.iter().map(|(f, _)| f.clone()).collect(),
                    // 与 C 后端 zero_of 对齐：每个字段递归补对应类型的零值，
                    // 而不是一律填 Void（否则嵌套结构体字段取成员会报错）。
                    vals: RefCell::new(
                        fields
                            .iter()
                            .map(|(_, fty)| Value::zero_of(fty, structs))
                            .collect(),
                    ),
                })),
                None => Value::Void,
            },
        }
    }
}

/// 结构体名 → 字段名列表 / 字段类型
#[derive(Debug, Default)]
pub struct StructTable {
    pub names: HashMap<String, Vec<String>>,
    pub types: HashMap<String, Vec<(String, crate::ast::Type)>>,
}

impl StructTable {
    pub fn get(&self, n: &str) -> Option<Vec<String>> {
        self.names.get(n).cloned()
    }
    pub fn field_types(&self, n: &str) -> Option<Vec<(String, crate::ast::Type)>> {
        self.types.get(n).cloned()
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Void => write!(f, ""),
            Value::Int(i) => write!(f, "{}", i),
            Value::Float(x) => write!(f, "{}", fmt_float(*x)),
            Value::Bool(b) => write!(f, "{}", if *b { "true" } else { "false" }),
            Value::Str(s) => write!(f, "{}", String::from_utf8_lossy(s)),
            Value::Ptr(p) => write!(f, "0x{:x}", p),
            Value::Func(n) => write!(f, "<fn {}>", n),
            Value::Closure(_) => write!(f, "<closure>"),
            Value::Arr(a) => {
                let a = a.borrow();
                write!(f, "[")?;
                for (i, v) in a.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{}", v)?;
                }
                write!(f, "]")
            }
            Value::Map(m) => {
                let m = m.borrow();
                write!(f, "{{")?;
                for (i, k) in m.order.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    match k {
                        Key::Str(s) => write!(f, "{}", String::from_utf8_lossy(s))?,
                        Key::Int(n) => write!(f, "{}", n)?,
                        Key::Float(x) => write!(f, "{}", x)?,
                        Key::Bool(b) => write!(f, "{}", b)?,
                    }
                    write!(f, " = {}", m.map.get(k).unwrap())?;
                }
                write!(f, "}}")
            }
            Value::Struct(s) => {
                write!(f, "{} {{", s.name)?;
                let vals = s.vals.borrow();
                for (i, n) in s.fields.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{} = {}", n, vals[i])?;
                }
                write!(f, "}}")
            }
            Value::Chan(_) => write!(f, "<chan>"),
            Value::Future(_) => write!(f, "<future>"),
            Value::Shared(_) => write!(f, "<shared>"),
        }
    }
}

/// 模拟 C 的 %.14g：14 位有效数字，去掉尾随零
pub fn fmt_float(x: f64) -> String {
    if x == 0.0 {
        return "0".to_string();
    }
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    let exp = x.abs().log10().floor() as i32;
    if exp < -4 || exp >= 14 {
        // 科学计数法，指数至少两位
        let s = format!("{:.13e}", x);
        let (mant, e) = s.split_once('e').unwrap();
        let mant = trim_zeros(mant);
        let ev: i32 = e.parse().unwrap_or(0);
        format!("{}e{}{:02}", mant, if ev < 0 { '-' } else { '+' }, ev.abs())
    } else {
        let prec = (13 - exp).max(0) as usize;
        trim_zeros(&format!("{:.*}", prec, x))
    }
}

fn trim_zeros(s: &str) -> String {
    if !s.contains('.') {
        return s.to_string();
    }
    let t = s.trim_end_matches('0');
    let t = t.trim_end_matches('.');
    if t.is_empty() || t == "-" {
        "0".to_string()
    } else {
        t.to_string()
    }
}
