//! 词法分析器，对应《Lumen 语法规格 v1.1》§1。

use crate::error::{PResult, SynError};
use crate::token::{Kw, Pos, Sym, Tok, Token};

pub fn lex(src: &str) -> PResult<Vec<Token>> {
    let mut lx = Lexer {
        chars: src.chars().collect(),
        i: 0,
        line: 1,
        col: 1,
        out: Vec::new(),
    };
    lx.run()?;
    Ok(lx.out)
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_continue(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

struct Lexer {
    chars: Vec<char>,
    i: usize,
    line: u32,
    col: u32,
    out: Vec<Token>,
}

impl Lexer {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.i).copied()
    }

    fn peek2(&self) -> Option<char> {
        self.chars.get(self.i + 1).copied()
    }

    fn pos(&self) -> Pos {
        Pos::new(self.line, self.col)
    }

    fn bump(&mut self) -> Option<char> {
        let c = *self.chars.get(self.i)?;
        self.i += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            // 列号按 UTF-8 字节计，与 string 的字节语义、自举版词法器保持一致
            self.col += c.len_utf8() as u32;
        }
        Some(c)
    }

    fn push(&mut self, tok: Tok, pos: Pos) {
        self.out.push(Token { tok, pos });
    }

    fn run(&mut self) -> PResult<()> {
        loop {
            while let Some(c) = self.peek() {
                if c == ' ' || c == '\t' || c == '\r' || c == '\n' {
                    self.bump();
                } else {
                    break;
                }
            }
            let pos = self.pos();
            let c = match self.peek() {
                Some(c) => c,
                None => {
                    self.push(Tok::Eof, pos);
                    return Ok(());
                }
            };
            if c.is_ascii_digit() {
                let t = self.number(pos)?;
                self.push(t, pos);
            } else if c == '"' || c == '\'' {
                let t = self.string(c, pos)?;
                self.push(t, pos);
            } else if is_ident_start(c) {
                let t = self.ident();
                self.push(t, pos);
            } else if c == '-' && self.peek2() == Some('-') {
                self.comment(pos)?;
            } else {
                let t = self.symbol(pos)?;
                self.push(t, pos);
            }
        }
    }

    fn number(&mut self, pos: Pos) -> PResult<Tok> {
        if self.peek() == Some('0') && self.peek2() == Some('x') {
            self.bump();
            self.bump();
            let mut hex = String::new();
            while let Some(c) = self.peek() {
                if c.is_ascii_hexdigit() {
                    hex.push(c);
                    self.bump();
                } else {
                    break;
                }
            }
            if hex.is_empty() {
                return Err(SynError::new("E1004", pos, "十六进制字面量缺少数字"));
            }
            let v = i64::from_str_radix(&hex, 16)
                .map_err(|_| SynError::new("E1004", pos, "整数字面量超出 int64 范围"))?;
            self.check_number_tail(pos)?;
            return Ok(Tok::Int(v));
        }

        let mut digits = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() {
                digits.push(c);
                self.bump();
            } else {
                break;
            }
        }

        let mut is_float = false;
        if self.peek() == Some('.') {
            match self.peek2() {
                // 1..5：数字在第一个点处终止，留给 `..` 运算符
                Some('.') => {}
                Some(d) if d.is_ascii_digit() => {
                    is_float = true;
                    digits.push('.');
                    self.bump();
                    while let Some(c) = self.peek() {
                        if c.is_ascii_digit() {
                            digits.push(c);
                            self.bump();
                        } else {
                            break;
                        }
                    }
                }
                _ => {
                    return Err(SynError::new(
                        "E1004",
                        pos,
                        "小数点后必须有数字（写 1.0 而不是 1.）",
                    ))
                }
            }
        }

        if matches!(self.peek(), Some('e') | Some('E')) {
            is_float = true;
            digits.push('e');
            self.bump();
            if matches!(self.peek(), Some('+') | Some('-')) {
                let sign = self.bump().unwrap();
                digits.push(sign);
            }
            let mut n = 0;
            while let Some(c) = self.peek() {
                if c.is_ascii_digit() {
                    digits.push(c);
                    self.bump();
                    n += 1;
                } else {
                    break;
                }
            }
            if n == 0 {
                return Err(SynError::new("E1004", pos, "指数部分缺少数字"));
            }
        }

        self.check_number_tail(pos)?;

        if is_float {
            digits
                .parse::<f64>()
                .map(Tok::Float)
                .map_err(|_| SynError::new("E1004", pos, "浮点字面量非法"))
        } else {
            digits
                .parse::<i64>()
                .map(Tok::Int)
                .map_err(|_| SynError::new("E1004", pos, "整数字面量超出 int64 范围"))
        }
    }

    fn check_number_tail(&mut self, pos: Pos) -> PResult<()> {
        if let Some(c) = self.peek() {
            if is_ident_continue(c) {
                return Err(SynError::new("E1004", pos, "数字后不能紧跟标识符字符"));
            }
        }
        Ok(())
    }

    fn string(&mut self, quote: char, pos: Pos) -> PResult<Tok> {
        self.bump();
        let mut buf: Vec<u8> = Vec::new();
        loop {
            match self.peek() {
                None => return Err(SynError::new("E1001", pos, "字符串字面量未终止")),
                Some('\n') | Some('\r') => {
                    return Err(SynError::new("E1001", pos, "字符串字面量不能跨行"))
                }
                Some(c) if c == quote => {
                    self.bump();
                    break;
                }
                Some('\\') => {
                    self.bump();
                    match self.peek() {
                        None | Some('\n') | Some('\r') => {
                            return Err(SynError::new("E1001", pos, "字符串字面量未终止"))
                        }
                        Some(e) => {
                            self.bump();
                            match e {
                                'n' => buf.push(b'\n'),
                                't' => buf.push(b'\t'),
                                'r' => buf.push(b'\r'),
                                '\\' => buf.push(b'\\'),
                                '"' => buf.push(b'"'),
                                '\'' => buf.push(b'\''),
                                '0' => buf.push(0),
                                _ => {
                                    return Err(SynError::new(
                                        "E1002",
                                        pos,
                                        format!("非法转义 \\{}", e),
                                    ))
                                }
                            }
                        }
                    }
                }
                Some(c) => {
                    self.bump();
                    let mut tmp = [0u8; 4];
                    buf.extend_from_slice(c.encode_utf8(&mut tmp).as_bytes());
                }
            }
        }
        Ok(Tok::Str(buf))
    }

    fn comment(&mut self, pos: Pos) -> PResult<()> {
        self.bump();
        self.bump();
        if self.peek() == Some('[') && self.peek2() == Some('[') {
            self.bump();
            self.bump();
            loop {
                match self.peek() {
                    None => return Err(SynError::new("E1003", pos, "块注释未终止")),
                    Some(']') if self.peek2() == Some(']') => {
                        self.bump();
                        self.bump();
                        return Ok(());
                    }
                    _ => {
                        self.bump();
                    }
                }
            }
        }
        while let Some(c) = self.peek() {
            if c == '\n' {
                break;
            }
            self.bump();
        }
        Ok(())
    }

    fn ident(&mut self) -> Tok {
        let mut s = String::new();
        while let Some(c) = self.peek() {
            if is_ident_continue(c) {
                s.push(c);
                self.bump();
            } else {
                break;
            }
        }
        match Kw::from_str(&s) {
            Some(k) => Tok::Kw(k),
            None => Tok::Name(s),
        }
    }

    fn symbol(&mut self, pos: Pos) -> PResult<Tok> {
        let c = self.peek().unwrap();
        let two = match (c, self.peek2()) {
            ('-', Some('>')) => Some(Sym::Arrow),
            ('.', Some('.')) => Some(Sym::DotDot),
            ('=', Some('=')) => Some(Sym::Eq),
            ('!', Some('=')) => Some(Sym::Ne),
            ('~', Some('=')) => Some(Sym::Ne),
            ('<', Some('=')) => Some(Sym::Le),
            ('>', Some('=')) => Some(Sym::Ge),
            _ => None,
        };
        if let Some(s) = two {
            self.bump();
            self.bump();
            return Ok(Tok::Sym(s));
        }
        let one = match c {
            '(' => Sym::LParen,
            ')' => Sym::RParen,
            '{' => Sym::LBrace,
            '}' => Sym::RBrace,
            '[' => Sym::LBracket,
            ']' => Sym::RBracket,
            ',' => Sym::Comma,
            ';' => Sym::Semi,
            ':' => Sym::Colon,
            '.' => Sym::Dot,
            '#' => Sym::Hash,
            '=' => Sym::Assign,
            '<' => Sym::Lt,
            '>' => Sym::Gt,
            '+' => Sym::Plus,
            '-' => Sym::Minus,
            '*' => Sym::Star,
            '/' => Sym::Slash,
            '%' => Sym::Percent,
            '?' => Sym::Question,
            _ => {
                return Err(SynError::new(
                    "E1005",
                    pos,
                    format!("非法字符 `{}`", c),
                ))
            }
        };
        self.bump();
        Ok(Tok::Sym(one))
    }
}