use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

impl Pos {
    pub fn new(line: u32, col: u32) -> Self {
        Pos { line, col }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kw {
    Local,
    Function,
    End,
    If,
    Then,
    Elseif,
    Else,
    While,
    Do,
    For,
    In,
    Parfor,
    Spawn,
    Return,
    Break,
    Continue,
    Extern,
    Type,
    Struct,
    True,
    False,
    And,
    Or,
    Not,
    Void,
    Int,
    Float,
    Bool,
    StringT,
    Map,
    Chan,
    Future,
    Shared,
    Fn,
    Import,
    Module,
    Export,
}

impl Kw {
    /// 全部关键字。LSP 补全名单从这里生成，不在别处手抄第二份。
    pub const fn all() -> &'static [Kw] {
        use Kw::*;
        &[
            Local, Function, End, If, Then, Elseif, Else, While, Do, For, In, Parfor, Spawn,
            Return, Break, Continue, Extern, Type, Struct, True, False, And, Or, Not, Void,
            Int, Float, Bool, StringT, Map, Chan, Future, Shared, Fn, Import, Module, Export,
        ]
    }

    pub fn from_str(s: &str) -> Option<Kw> {
        use Kw::*;
        Some(match s {
            "local" => Local,
            "function" => Function,
            "end" => End,
            "if" => If,
            "then" => Then,
            "elseif" => Elseif,
            "else" => Else,
            "while" => While,
            "do" => Do,
            "for" => For,
            "in" => In,
            "parfor" => Parfor,
            "spawn" => Spawn,
            "return" => Return,
            "break" => Break,
            "continue" => Continue,
            "extern" => Extern,
            "type" => Type,
            "struct" => Struct,
            "true" => True,
            "false" => False,
            "and" => And,
            "or" => Or,
            "not" => Not,
            "void" => Void,
            "int" => Int,
            "float" => Float,
            "bool" => Bool,
            "string" => StringT,
            "map" => Map,
            "chan" => Chan,
            "future" => Future,
            "shared" => Shared,
            "fn" => Fn,
            "import" => Import,
            "module" => Module,
            "export" => Export,
            _ => return None,
        })
    }

    pub fn text(self) -> &'static str {
        use Kw::*;
        match self {
            Local => "local",
            Function => "function",
            End => "end",
            If => "if",
            Then => "then",
            Elseif => "elseif",
            Else => "else",
            While => "while",
            Do => "do",
            For => "for",
            In => "in",
            Parfor => "parfor",
            Spawn => "spawn",
            Return => "return",
            Break => "break",
            Continue => "continue",
            Extern => "extern",
            Type => "type",
            Struct => "struct",
            True => "true",
            False => "false",
            And => "and",
            Or => "or",
            Not => "not",
            Void => "void",
            Int => "int",
            Float => "float",
            Bool => "bool",
            StringT => "string",
            Map => "map",
            Chan => "chan",
            Future => "future",
            Shared => "shared",
            Fn => "fn",
            Import => "import",
            Module => "module",
            Export => "export",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sym {
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Semi,
    Colon,
    Dot,
    DotDot,
    Arrow,
    Hash,
    Assign,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    /// 错误传播后缀 `?`
    Question,
}

impl Sym {
    pub fn text(self) -> &'static str {
        use Sym::*;
        match self {
            LParen => "(",
            RParen => ")",
            LBrace => "{",
            RBrace => "}",
            LBracket => "[",
            RBracket => "]",
            Comma => ",",
            Semi => ";",
            Colon => ":",
            Dot => ".",
            DotDot => "..",
            Arrow => "->",
            Hash => "#",
            Assign => "=",
            Eq => "==",
            Ne => "!=",
            Lt => "<",
            Le => "<=",
            Gt => ">",
            Ge => ">=",
            Plus => "+",
            Minus => "-",
            Star => "*",
            Slash => "/",
            Percent => "%",
            Question => "?",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Int(i64),
    Float(f64),
    Str(Vec<u8>),
    Name(String),
    Kw(Kw),
    Sym(Sym),
    Eof,
}

impl Tok {
    pub fn describe(&self) -> String {
        match self {
            Tok::Int(v) => format!("整数 `{}`", v),
            Tok::Float(v) => format!("浮点数 `{}`", v),
            Tok::Str(_) => "字符串字面量".to_string(),
            Tok::Name(n) => format!("标识符 `{}`", n),
            Tok::Kw(k) => format!("关键字 `{}`", k.text()),
            Tok::Sym(s) => format!("`{}`", s.text()),
            Tok::Eof => "文件结束".to_string(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub pos: Pos,
}

impl fmt::Display for Sym {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text())
    }
}

impl fmt::Display for Kw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text())
    }
}