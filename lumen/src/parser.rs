//! 递归下降语法分析器，对应《Lumen 语法规格 v1.1》§3 的 44 个产生式。
//! 消歧规则见 §5；语法/检查器分界见 §6。

use crate::ast::*;
use crate::error::{PResult, SynError};
use crate::lexer;
use crate::token::{Kw, Pos, Sym, Tok, Token};

pub fn parse_program(src: &str) -> PResult<Program> {
    let toks = lexer::lex(src)?;
    let mut p = Parser { toks, i: 0, in_fn: 0 };
    p.program()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    End,
    Elseif,
    Else,
}

struct Parser {
    toks: Vec<Token>,
    i: usize,
    /// 函数/闭包嵌套深度：`?` 只允许出现在函数体内，深度为 0 时报 E2008
    in_fn: usize,
}

impl Parser {
    // ---------- 基础操作 ----------

    fn peek(&self) -> &Tok {
        &self.toks[self.i].tok
    }

    fn peek_clone(&self) -> Tok {
        self.toks[self.i].tok.clone()
    }

    fn peek_at(&self, k: usize) -> &Tok {
        let idx = (self.i + k).min(self.toks.len() - 1);
        &self.toks[idx].tok
    }

    fn pos(&self) -> Pos {
        self.toks[self.i].pos
    }

    fn bump(&mut self) -> Tok {
        let t = self.toks[self.i].tok.clone();
        if self.i + 1 < self.toks.len() {
            self.i += 1;
        }
        t
    }

    fn is_sym(&self, s: Sym) -> bool {
        matches!(self.peek(), Tok::Sym(x) if *x == s)
    }

    fn is_sym_at(&self, k: usize, s: Sym) -> bool {
        matches!(self.peek_at(k), Tok::Sym(x) if *x == s)
    }

    fn is_kw(&self, k: Kw) -> bool {
        matches!(self.peek(), Tok::Kw(x) if *x == k)
    }

    fn eat_sym(&mut self, s: Sym) -> bool {
        if self.is_sym(s) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn eat_kw(&mut self, k: Kw) -> bool {
        if self.is_kw(k) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn err<T>(&self, code: &'static str, msg: impl Into<String>) -> PResult<T> {
        Err(SynError::new(code, self.pos(), msg))
    }

    fn expect_sym(&mut self, s: Sym) -> PResult<()> {
        if self.eat_sym(s) {
            Ok(())
        } else {
            let msg = format!("期望 `{}`，实际得到 {}", s.text(), self.peek().describe());
            self.err("E2001", msg)
        }
    }

    fn expect_kw(&mut self, k: Kw) -> PResult<()> {
        if self.eat_kw(k) {
            Ok(())
        } else {
            let msg = format!("期望 `{}`，实际得到 {}", k.text(), self.peek().describe());
            self.err("E2001", msg)
        }
    }

    fn expect_name(&mut self) -> PResult<String> {
        if let Tok::Name(n) = self.peek_clone() {
            self.bump();
            Ok(n)
        } else {
            let msg = format!("期望标识符，实际得到 {}", self.peek().describe());
            self.err("E2001", msg)
        }
    }

    /// 块收尾：`end` 缺失且已到文件末尾 → E2004
    fn expect_end(&mut self) -> PResult<()> {
        if self.eat_kw(Kw::End) {
            return Ok(());
        }
        if matches!(self.peek(), Tok::Eof) {
            return self.err("E2004", "块未闭合：缺少 `end` 直到文件结束");
        }
        let msg = format!("期望 `end`，实际得到 {}", self.peek().describe());
        self.err("E2001", msg)
    }

    fn at_stop(&self, stops: &[Stop]) -> bool {
        match self.peek() {
            Tok::Eof => true,
            Tok::Kw(Kw::End) => stops.contains(&Stop::End),
            Tok::Kw(Kw::Elseif) => stops.contains(&Stop::Elseif),
            Tok::Kw(Kw::Else) => stops.contains(&Stop::Else),
            _ => false,
        }
    }

    // ---------- 顶层 ----------

    fn program(&mut self) -> PResult<Program> {
        let mut items = Vec::new();
        let mut imports = Vec::new();
        loop {
            match self.peek() {
                Tok::Eof => break,
                Tok::Kw(Kw::Function) => items.push(Item::Func(self.funcdef("", false)?)),
                Tok::Kw(Kw::Extern) => items.push(Item::Extern(self.externdef()?)),
                Tok::Kw(Kw::Type) => items.push(Item::Struct(self.typedef()?)),
                Tok::Kw(Kw::Import) => imports.push(self.importdef()?),
                Tok::Kw(Kw::Module) => {
                    let mut got = self.module_block()?;
                    items.append(&mut got);
                }
                Tok::Kw(Kw::Export) => {
                    // 顶层的 export 没有意义（本来全局可见），接受但忽略
                    self.bump();
                    if !matches!(self.peek(), Tok::Kw(Kw::Function)) {
                        return self.err("E2001", "export 之后只支持 function");
                    }
                    items.push(Item::Func(self.funcdef("", true)?));
                }
                Tok::Kw(Kw::Local) => {
                    // 顶层语句本就非法；先把初始化表达式解析掉，以便报出
                    // `?` 只能用于函数体内这类上下文错误（E2008）。
                    let _ = self.localstat()?;
                    return self.err("E2001", "顶层只允许 function / extern / type / import / module");
                }
                _ => {
                    if self.starts_exp() {
                        // 同上：顶层表达式语句先解析，供 `?` 的上下文检查定位报错
                        let _ = self.expr_stat()?;
                    }
                    let msg = format!(
                        "顶层只允许 function / extern / type / import / module，实际得到 {}",
                        self.peek().describe()
                    );
                    return self.err("E2001", msg);
                }
            }
        }
        Ok(Program { items, imports, segments: Vec::new(), source: String::new() })
    }

    /// `module NAME ... end`：块内的 `function` 默认私有，`export function` 才对外。
    fn module_block(&mut self) -> PResult<Vec<Item>> {
        self.expect_kw(Kw::Module)?;
        let name = self.expect_name()?;
        let mut items = Vec::new();
        loop {
            match self.peek() {
                Tok::Eof => {
                    let msg = format!("module {} 缺少 `end`", name);
                    return self.err("E2004", msg);
                }
                Tok::Kw(Kw::End) => {
                    self.bump();
                    break;
                }
                Tok::Kw(Kw::Function) => {
                    items.push(Item::Func(self.funcdef(&name, false)?));
                }
                Tok::Kw(Kw::Export) => {
                    self.bump();
                    if !matches!(self.peek(), Tok::Kw(Kw::Function)) {
                        let msg = format!(
                            "export 之后只支持 function，实际得到 {}",
                            self.peek().describe()
                        );
                        return self.err("E2001", msg);
                    }
                    items.push(Item::Func(self.funcdef(&name, true)?));
                }
                Tok::Kw(Kw::Type) => items.push(Item::Struct(self.typedef()?)),
                Tok::Kw(Kw::Extern) => items.push(Item::Extern(self.externdef()?)),
                _ => {
                    let msg = format!(
                        "module 块内只允许 function / export function / type / extern，实际得到 {}",
                        self.peek().describe()
                    );
                    return self.err("E2001", msg);
                }
            }
        }
        Ok(items)
    }

    /// `import "path.lm";` —— 分号可省（顶层项之间不强制分隔）
    fn importdef(&mut self) -> PResult<crate::ast::Import> {
        let pos = self.pos();
        self.expect_kw(Kw::Import)?;
        let path = match self.peek_clone() {
            Tok::Str(bytes) => {
                self.bump();
                String::from_utf8(bytes).map_err(|_| crate::error::SynError::new(
                    "E1002",
                    pos,
                    "import 的路径必须是合法 UTF-8",
                ))?
            }
            other => {
                let msg = format!("import 之后需要字符串路径，实际得到 {}", other.describe());
                return self.err("E2001", msg);
            }
        };
        let _ = self.eat_sym(Sym::Semi);
        Ok(crate::ast::Import { path, pos })
    }

    fn funcdef(&mut self, module: &str, exported: bool) -> PResult<FuncDef> {
        self.expect_kw(Kw::Function)?;
        let name = self.expect_name()?;
        let typarams = self.typarams()?;
        self.expect_sym(Sym::LParen)?;
        let params = self.params()?;
        self.expect_sym(Sym::RParen)?;
        let ret = if self.eat_sym(Sym::Colon) {
            self.parse_type()?
        } else {
            Type::Void
        };
        self.in_fn += 1;
        let body = self.block(&[Stop::End])?;
        self.expect_end()?;
        self.in_fn -= 1;
        Ok(FuncDef {
            module: module.to_string(),
            exported,
            name,
            params,
            ret,
            body,
            typarams,
        })
    }

    /// 函数名 / 结构体名后的可选类型参数列 `<T, U>`。
    /// G1 骨架：只登记类型参数名，不解析类型实参、不做实例化；
    /// `<>` 空表与未闭合都报 E2001。没有 `<` 时返回空 vec（非泛型）。
    fn typarams(&mut self) -> PResult<Vec<String>> {
        if !self.is_sym(Sym::Lt) {
            return Ok(Vec::new());
        }
        self.bump();
        let mut v = Vec::new();
        if self.is_sym(Sym::Gt) {
            return self.err("E2001", "类型参数表不能为空：`<>` 里至少需要一个类型参数名");
        }
        loop {
            let name = self.expect_name()?;
            v.push(name);
            if self.eat_sym(Sym::Comma) {
                if self.is_sym(Sym::Gt) {
                    return self.err("E2001", "类型参数表末尾多余的逗号");
                }
            } else {
                break;
            }
        }
        self.expect_sym(Sym::Gt)?;
        Ok(v)
    }

    fn externdef(&mut self) -> PResult<ExternDef> {
        self.expect_kw(Kw::Extern)?;
        let lib = if let Tok::Str(s) = self.peek_clone() {
            self.bump();
            Some(s)
        } else {
            None
        };
        self.expect_kw(Kw::Fn)?;
        let name = self.expect_name()?;
        self.expect_sym(Sym::LParen)?;
        let params = self.params()?;
        self.expect_sym(Sym::RParen)?;
        let ret = if self.eat_sym(Sym::Colon) {
            self.parse_type()?
        } else {
            Type::Void
        };
        Ok(ExternDef {
            lib,
            name,
            params,
            ret,
        })
    }

    fn typedef(&mut self) -> PResult<StructDef> {
        self.expect_kw(Kw::Type)?;
        let name = self.expect_name()?;
        let typarams = self.typarams()?;
        self.expect_sym(Sym::Assign)?;
        self.expect_kw(Kw::Struct)?;
        let mut fields = Vec::new();
        if !self.is_kw(Kw::End) {
            loop {
                let fname = self.expect_name()?;
                self.expect_sym(Sym::Colon)?;
                let ty = self.parse_type()?;
                fields.push(Field { name: fname, ty });
                if self.eat_sym(Sym::Comma) {
                    if self.is_kw(Kw::End) {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect_end()?;
        Ok(StructDef { name, fields, typarams })
    }

    fn params(&mut self) -> PResult<Vec<Param>> {
        let mut v = Vec::new();
        if self.is_sym(Sym::RParen) {
            return Ok(v);
        }
        loop {
            let name = self.expect_name()?;
            self.expect_sym(Sym::Colon)?;
            let ty = self.parse_type()?;
            v.push(Param { name, ty });
            if self.eat_sym(Sym::Comma) {
                if self.is_sym(Sym::RParen) {
                    break;
                }
            } else {
                break;
            }
        }
        Ok(v)
    }

    // ---------- 类型 ----------

    fn parse_type(&mut self) -> PResult<Type> {
        let mut t = self.base_type()?;
        while self.eat_sym(Sym::LBracket) {
            self.expect_sym(Sym::RBracket)?;
            t = Type::Array(Box::new(t));
        }
        Ok(t)
    }

    fn base_type(&mut self) -> PResult<Type> {
        let t = self.peek_clone();
        match t {
            // `(T)`：只为让 `(fn(int) -> int)[]` 这类复合类型能写出来
            Tok::Sym(Sym::LParen) => {
                self.bump();
                let inner = self.parse_type()?;
                self.expect_sym(Sym::RParen)?;
                Ok(inner)
            }
            Tok::Kw(Kw::Int) => {
                self.bump();
                Ok(Type::Int)
            }
            Tok::Kw(Kw::Float) => {
                self.bump();
                Ok(Type::Float)
            }
            Tok::Kw(Kw::Bool) => {
                self.bump();
                Ok(Type::Bool)
            }
            Tok::Kw(Kw::StringT) => {
                self.bump();
                Ok(Type::Str)
            }
            Tok::Kw(Kw::Void) => {
                self.bump();
                Ok(Type::Void)
            }
            Tok::Kw(Kw::Map) => {
                self.bump();
                self.expect_sym(Sym::LBracket)?;
                let k = self.parse_type()?;
                self.expect_sym(Sym::Comma)?;
                let v = self.parse_type()?;
                self.expect_sym(Sym::RBracket)?;
                Ok(Type::Map(Box::new(k), Box::new(v)))
            }
            Tok::Kw(Kw::Chan) => {
                self.bump();
                Ok(Type::Chan(Box::new(self.bracket_type()?)))
            }
            Tok::Kw(Kw::Future) => {
                self.bump();
                Ok(Type::Future(Box::new(self.bracket_type()?)))
            }
            Tok::Kw(Kw::Shared) => {
                self.bump();
                Ok(Type::Shared(Box::new(self.bracket_type()?)))
            }
            Tok::Kw(Kw::Fn) => self.fn_type(),
            Tok::Sym(Sym::Star) => {
                self.bump();
                if self.eat_kw(Kw::Void) {
                    Ok(Type::Ptr(Box::new(Type::Void)))
                } else if matches!(self.peek_clone(), Tok::Name(_)) {
                    let n = self.expect_name()?;
                    Ok(Type::Ptr(Box::new(Type::Named(n))))
                } else {
                    self.err("E2001", "指针类型只允许 `*void` 或 `*结构体名`")
                }
            }
            Tok::Name(n) => {
                self.bump();
                // int32 / int64 是上下文类型名：只在类型位置特殊，不占关键字
                match n.as_str() {
                    "int32" => Ok(Type::Int32),
                    "int64" => Ok(Type::Int64),
                    _ => {
                        if self.is_sym(Sym::Lt) {
                            let args = self.type_args()?;
                            Ok(Type::Inst(n, args))
                        } else {
                            Ok(Type::Named(n))
                        }
                    }
                }
            }
            _ => {
                let msg = format!("此处期望类型，实际得到 {}", self.peek().describe());
                self.err("E2001", msg)
            }
        }
    }

    fn bracket_type(&mut self) -> PResult<Type> {
        self.expect_sym(Sym::LBracket)?;
        let t = self.parse_type()?;
        self.expect_sym(Sym::RBracket)?;
        Ok(t)
    }

    /// 类型实参列 `<类型, 类型>`；调用前已确认当前 token 是 `<`。
    /// 与 [`typarams`] 同口径：空表 / 末尾逗号 / 未闭合都报 E2001。
    fn type_args(&mut self) -> PResult<Vec<Type>> {
        self.bump(); // `<`
        let mut v = Vec::new();
        if self.is_sym(Sym::Gt) {
            return self.err("E2001", "类型实参表不能为空：`<>` 里至少需要一个类型");
        }
        loop {
            v.push(self.parse_type()?);
            if self.eat_sym(Sym::Comma) {
                if self.is_sym(Sym::Gt) {
                    return self.err("E2001", "类型实参表末尾多余的逗号");
                }
            } else {
                break;
            }
        }
        self.expect_sym(Sym::Gt)?;
        Ok(v)
    }

    /// 试探当前位置是否为 `Name < 类型列 > {`（泛型结构体字面量）。
    /// 只做 token 级平衡配对，不消费任何 token；匹配不到就交回比较表达式解析。
    fn is_inst_lit_ahead(&self) -> bool {
        if !self.is_sym_at(1, Sym::Lt) {
            return false;
        }
        let mut i = self.i + 2;
        let mut depth: i32 = 1;
        let mut saw_ty = false;
        while i < self.toks.len() {
            match &self.toks[i].tok {
                Tok::Sym(Sym::Gt) => {
                    depth -= 1;
                    i += 1;
                    if depth == 0 {
                        break;
                    }
                }
                Tok::Sym(Sym::Lt) => {
                    depth += 1;
                    i += 1;
                }
                Tok::Sym(Sym::LParen) | Tok::Sym(Sym::LBracket) => {
                    depth += 1;
                    i += 1;
                }
                Tok::Sym(Sym::RParen) | Tok::Sym(Sym::RBracket) => {
                    depth -= 1;
                    i += 1;
                }
                Tok::Name(_) => {
                    saw_ty = true;
                    i += 1;
                }
                Tok::Kw(k) if Self::is_type_kw(*k) => {
                    saw_ty = true;
                    i += 1;
                }
                Tok::Sym(Sym::Star) | Tok::Sym(Sym::Comma) | Tok::Sym(Sym::Arrow) => i += 1,
                _ => return false,
            }
        }
        depth == 0
            && saw_ty
            && matches!(self.toks.get(i).map(|t| &t.tok), Some(Tok::Sym(Sym::LBrace)))
    }

    fn fn_type(&mut self) -> PResult<Type> {
        self.expect_kw(Kw::Fn)?;
        self.expect_sym(Sym::LParen)?;
        let mut ps = Vec::new();
        if !self.is_sym(Sym::RParen) {
            loop {
                ps.push(self.parse_type()?);
                if self.eat_sym(Sym::Comma) {
                    if self.is_sym(Sym::RParen) {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect_sym(Sym::RParen)?;
        let ret = if self.eat_sym(Sym::Arrow) {
            self.parse_type()?
        } else {
            Type::Void
        };
        Ok(Type::Fn(ps, Box::new(ret)))
    }

    fn is_type_kw(k: Kw) -> bool {
        matches!(
            k,
            Kw::Int | Kw::Float | Kw::Bool | Kw::StringT | Kw::Void | Kw::Map | Kw::Chan | Kw::Future | Kw::Shared | Kw::Fn
        )
    }

// ---------- 语句 ----------

    fn block(&mut self, stops: &[Stop]) -> PResult<Block> {
        let mut stats = Vec::new();
        let mut poss = Vec::new();
        if self.at_stop(stops) {
            return Ok(Block { stats, poss });
        }
        if self.is_sym(Sym::Semi) {
            return self.err("E2003", "空语句不合法");
        }
        loop {
            poss.push(self.toks[self.i].pos);
            stats.push(self.stat()?);
            if self.at_stop(stops) {
                break;
            }
            if !self.eat_sym(Sym::Semi) {
                let msg = format!("缺少 `;`，实际得到 {}", self.peek().describe());
                return self.err("E2002", msg);
            }
            if self.at_stop(stops) {
                break;
            }
            if self.is_sym(Sym::Semi) {
                return self.err("E2003", "空语句不合法");
            }
        }
        Ok(Block { stats, poss })
    }

    fn stat(&mut self) -> PResult<Stat> {
        match self.peek() {
            Tok::Kw(Kw::Local) => self.localstat(),
            Tok::Kw(Kw::If) => self.ifstat(),
            Tok::Kw(Kw::While) => self.whilestat(),
            Tok::Kw(Kw::For) => self.forstat(),
            Tok::Kw(Kw::Parfor) => self.parforstat(),
            Tok::Kw(Kw::Return) => {
                self.bump();
                let v = if self.starts_exp() {
                    Some(self.exp()?)
                } else {
                    None
                };
                Ok(Stat::Return(v))
            }
            Tok::Kw(Kw::Break) => {
                self.bump();
                Ok(Stat::Break)
            }
            Tok::Kw(Kw::Continue) => {
                self.bump();
                Ok(Stat::Continue)
            }
            _ => self.expr_stat(),
        }
    }

    fn starts_exp(&self) -> bool {
        match self.peek() {
            Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Name(_) => true,
            Tok::Sym(s) => matches!(
                s,
                Sym::LParen | Sym::LBracket | Sym::LBrace | Sym::Hash | Sym::Minus
            ),
            Tok::Kw(k) => matches!(
                k,
                Kw::True | Kw::False | Kw::Not | Kw::Spawn | Kw::Chan | Kw::Shared | Kw::Function
            ),
            _ => false,
        }
    }

    fn localstat(&mut self) -> PResult<Stat> {
        self.expect_kw(Kw::Local)?;
        let mut binds = Vec::new();
        loop {
            let name = self.expect_name()?;
            let ty = if self.eat_sym(Sym::Colon) {
                Some(self.parse_type()?)
            } else {
                None
            };
            binds.push(Bind { name, ty });
            if !self.eat_sym(Sym::Comma) {
                break;
            }
        }
        let mut init = Vec::new();
        if self.eat_sym(Sym::Assign) {
            loop {
                init.push(self.exp()?);
                if !self.eat_sym(Sym::Comma) {
                    break;
                }
            }
        }
        Ok(Stat::Local { binds, init })
    }

    fn expr_stat(&mut self) -> PResult<Stat> {
        let e = self.postfix()?;
        if self.eat_sym(Sym::Assign) {
            let target = self.to_lvalue(e)?;
            let value = self.exp()?;
            return Ok(Stat::Assign { target, value });
        }
        match &e {
            Exp::Call(..) => Ok(Stat::Call(e)),
            // `f()?;`：语句形态的错误传播，内层仍必须是调用
            Exp::Question(inner, _) => {
                if matches!(**inner, Exp::Call(..)) {
                    Ok(Stat::Call(e))
                } else {
                    self.err("E2005", "表达式语句必须是函数或方法调用")
                }
            }
            _ => self.err("E2005", "表达式语句必须是函数或方法调用"),
        }
    }

    fn to_lvalue(&mut self, e: Exp) -> PResult<LValue> {
        let mut segs: Vec<PathSeg> = Vec::new();
        let mut cur = e;
        loop {
            match cur {
                Exp::Name(n) => {
                    segs.reverse();
                    return Ok(LValue { base: n, path: segs });
                }
                Exp::Index(b, idx) => {
                    segs.push(PathSeg::Index(*idx));
                    cur = *b;
                }
                Exp::Field(b, f) => {
                    segs.push(PathSeg::Field(f));
                    cur = *b;
                }
                _ => return self.err("E2006", "赋值目标必须是变量、数组元素或结构体字段"),
            }
        }
    }

    fn ifstat(&mut self) -> PResult<Stat> {
        self.expect_kw(Kw::If)?;
        let cond = self.exp()?;
        self.expect_kw(Kw::Then)?;
        let body = self.block(&[Stop::End, Stop::Elseif, Stop::Else])?;
        let mut arms = vec![(cond, body)];
        let mut els = None;
        loop {
            if self.eat_kw(Kw::Elseif) {
                let c = self.exp()?;
                self.expect_kw(Kw::Then)?;
                let b = self.block(&[Stop::End, Stop::Elseif, Stop::Else])?;
                arms.push((c, b));
            } else if self.eat_kw(Kw::Else) {
                els = Some(self.block(&[Stop::End])?);
                self.expect_end()?;
                break;
            } else {
                self.expect_end()?;
                break;
            }
        }
        Ok(Stat::If { arms, els })
    }

    fn whilestat(&mut self) -> PResult<Stat> {
        self.expect_kw(Kw::While)?;
        let cond = self.exp()?;
        self.expect_kw(Kw::Do)?;
        let body = self.block(&[Stop::End])?;
        self.expect_end()?;
        Ok(Stat::While { cond, body })
    }

    fn forstat(&mut self) -> PResult<Stat> {
        self.expect_kw(Kw::For)?;
        let first = self.expect_name()?;
        if self.is_sym(Sym::Comma) || self.is_kw(Kw::In) {
            let mut vars = vec![first];
            while self.eat_sym(Sym::Comma) {
                vars.push(self.expect_name()?);
            }
            self.expect_kw(Kw::In)?;
            let iter = self.exp()?;
            self.expect_kw(Kw::Do)?;
            let body = self.block(&[Stop::End])?;
            self.expect_end()?;
            return Ok(Stat::ForIn { vars, iter, body });
        }
        if self.eat_sym(Sym::Assign) {
            let (lo, hi, step) = self.for_range()?;
            let body = self.block(&[Stop::End])?;
            self.expect_end()?;
            return Ok(Stat::ForNum {
                var: first,
                lo,
                hi,
                step,
                body,
                parallel: false,
            });
        }
        let msg = format!(
            "`for` 之后期望 `=` 或 `in`（循环变量不带类型标注），实际得到 {}",
            self.peek().describe()
        );
        self.err("E2001", msg)
    }

    fn for_range(&mut self) -> PResult<(Exp, Exp, Option<Exp>)> {
        let lo = self.exp()?;
        self.expect_sym(Sym::Comma)?;
        let hi = self.exp()?;
        let step = if self.eat_sym(Sym::Comma) {
            Some(self.exp()?)
        } else {
            None
        };
        self.expect_kw(Kw::Do)?;
        Ok((lo, hi, step))
    }

    fn parforstat(&mut self) -> PResult<Stat> {
        self.expect_kw(Kw::Parfor)?;
        let var = self.expect_name()?;
        self.expect_sym(Sym::Assign)?;
        let (lo, hi, step) = self.for_range()?;
        let body = self.block(&[Stop::End])?;
        self.expect_end()?;
        Ok(Stat::ForNum {
            var,
            lo,
            hi,
            step,
            body,
            parallel: true,
        })
    }

    // ---------- 表达式 ----------

    fn exp(&mut self) -> PResult<Exp> {
        self.or_exp()
    }

    fn or_exp(&mut self) -> PResult<Exp> {
        let mut l = self.and_exp()?;
        while self.eat_kw(Kw::Or) {
            let r = self.and_exp()?;
            l = Exp::Binary(BinOp::Or, Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn and_exp(&mut self) -> PResult<Exp> {
        let mut l = self.cmp_exp()?;
        while self.eat_kw(Kw::And) {
            let r = self.cmp_exp()?;
            l = Exp::Binary(BinOp::And, Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn cmp_exp(&mut self) -> PResult<Exp> {
        let mut l = self.cat_exp()?;
        loop {
            let op = match self.peek() {
                Tok::Sym(Sym::Eq) => BinOp::Eq,
                Tok::Sym(Sym::Ne) => BinOp::Ne,
                Tok::Sym(Sym::Lt) => BinOp::Lt,
                Tok::Sym(Sym::Le) => BinOp::Le,
                Tok::Sym(Sym::Gt) => BinOp::Gt,
                Tok::Sym(Sym::Ge) => BinOp::Ge,
                _ => break,
            };
            self.bump();
            let r = self.cat_exp()?;
            l = Exp::Binary(op, Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn cat_exp(&mut self) -> PResult<Exp> {
        let l = self.add_exp()?;
        if self.eat_sym(Sym::DotDot) {
            let r = self.cat_exp()?; // 右结合
            return Ok(Exp::Binary(BinOp::Cat, Box::new(l), Box::new(r)));
        }
        Ok(l)
    }

    fn add_exp(&mut self) -> PResult<Exp> {
        let mut l = self.mul_exp()?;
        loop {
            let op = match self.peek() {
                Tok::Sym(Sym::Plus) => BinOp::Add,
                Tok::Sym(Sym::Minus) => BinOp::Sub,
                _ => break,
            };
            self.bump();
            let r = self.mul_exp()?;
            l = Exp::Binary(op, Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn mul_exp(&mut self) -> PResult<Exp> {
        let mut l = self.unary()?;
        loop {
            let op = match self.peek() {
                Tok::Sym(Sym::Star) => BinOp::Mul,
                Tok::Sym(Sym::Slash) => BinOp::Div,
                Tok::Sym(Sym::Percent) => BinOp::Mod,
                _ => break,
            };
            self.bump();
            let r = self.unary()?;
            l = Exp::Binary(op, Box::new(l), Box::new(r));
        }
        Ok(l)
    }

    fn unary(&mut self) -> PResult<Exp> {
        if self.eat_kw(Kw::Not) {
            return Ok(Exp::Unary(UnOp::Not, Box::new(self.unary()?)));
        }
        if self.eat_sym(Sym::Minus) {
            return Ok(Exp::Unary(UnOp::Neg, Box::new(self.unary()?)));
        }
        if self.eat_sym(Sym::Hash) {
            return Ok(Exp::Unary(UnOp::Len, Box::new(self.unary()?)));
        }
        self.postfix()
    }

    fn postfix(&mut self) -> PResult<Exp> {
        let mut e = self.primary()?;
        // G2 不支持显式类型实参调用 `f<T>(...)`：识别 `Name < 类型列表 > (` 形状，
        // 明确报 E3024，不把它静默当成 `f < T` 比较表达式继续解析。
        if matches!(e, Exp::Name(_)) {
            self.reject_explicit_targs()?;
        }
        loop {
            if self.eat_sym(Sym::LParen) {
                let args = self.args()?;
                self.expect_sym(Sym::RParen)?;
                e = Exp::Call(Box::new(e), args);
            } else if self.eat_sym(Sym::LBracket) {
                let idx = self.exp()?;
                self.expect_sym(Sym::RBracket)?;
                e = Exp::Index(Box::new(e), Box::new(idx));
            } else if self.eat_sym(Sym::Dot) {
                let n = self.expect_name()?;
                e = Exp::Field(Box::new(e), n);
            } else if self.eat_sym(Sym::Question) {
                if self.in_fn == 0 {
                    return self.err(
                        "E2008",
                        "`?` 只能出现在函数体内（顶层、module 体、type 体内禁止使用）",
                    );
                }
                let pos = self.pos();
                e = Exp::Question(Box::new(e), pos);
            } else {
                break;
            }
        }
        Ok(e)
    }

    /// 识别 `Name < 类型列表 > (` 形状的显式类型实参调用；不是就还原位置，
    /// 交回比较表达式解析。
    fn reject_explicit_targs(&mut self) -> PResult<()> {
        if !self.is_sym(Sym::Lt) {
            return Ok(());
        }
        let save = self.i;
        self.bump(); // `<`
        let mut depth: i32 = 1;
        let mut saw_ty = false;
        loop {
            match self.peek_clone() {
                Tok::Sym(Sym::Gt) => {
                    depth -= 1;
                    self.bump();
                    if depth == 0 {
                        break;
                    }
                }
                Tok::Sym(Sym::Lt) => {
                    depth += 1;
                    self.bump();
                }
                Tok::Sym(Sym::LParen) | Tok::Sym(Sym::LBracket) => {
                    depth += 1;
                    self.bump();
                }
                Tok::Sym(Sym::RParen) | Tok::Sym(Sym::RBracket) => {
                    depth -= 1;
                    self.bump();
                }
                Tok::Name(_) => {
                    saw_ty = true;
                    self.bump();
                }
                Tok::Kw(k) if Self::is_type_kw(k) => {
                    saw_ty = true;
                    self.bump();
                }
                Tok::Sym(Sym::Star) | Tok::Sym(Sym::Comma) | Tok::Sym(Sym::Arrow) => {
                    self.bump();
                }
                Tok::Eof => break,
                _ => break,
            }
            if depth <= 0 {
                break;
            }
        }
        if depth == 0 && saw_ty && self.is_sym(Sym::LParen) {
            return self.err(
                "E3024",
                "显式类型实参 `f<T>(...)` 暂不支持（G2 由实参类型推断实例化，去掉 `<...>`）",
            );
        }
        self.i = save;
        Ok(())
    }

    fn primary(&mut self) -> PResult<Exp> {
        match self.peek_clone() {
            Tok::Int(v) => {
                self.bump();
                Ok(Exp::Int(v))
            }
            Tok::Float(v) => {
                self.bump();
                Ok(Exp::Float(v))
            }
            Tok::Str(s) => {
                self.bump();
                Ok(Exp::Str(s))
            }
            Tok::Name(n) => {
                // 2-token lookahead：NAME { → 结构体字面量；NAME <类型列> { → 泛型结构体字面量
                if self.is_sym_at(1, Sym::LBrace) {
                    self.bump();
                    self.structlit(n, Vec::new())
                } else if self.is_sym_at(1, Sym::Lt) && self.is_inst_lit_ahead() {
                    self.bump();
                    let args = self.type_args()?;
                    self.structlit(n, args)
                } else {
                    self.bump();
                    Ok(Exp::Name(n))
                }
            }
            Tok::Sym(Sym::LParen) => {
                self.bump();
                let e = self.exp()?;
                self.expect_sym(Sym::RParen)?;
                Ok(e)
            }
            Tok::Sym(Sym::LBracket) => self.arraylit(),
            Tok::Sym(Sym::LBrace) => self.maplit(),
            Tok::Kw(Kw::True) => {
                self.bump();
                Ok(Exp::Bool(true))
            }
            Tok::Kw(Kw::False) => {
                self.bump();
                Ok(Exp::Bool(false))
            }
            Tok::Kw(Kw::Spawn) => self.spawncall(),
            Tok::Kw(Kw::Function) => self.closurelit(),
            Tok::Kw(Kw::Chan) => self.typector(true),
            Tok::Kw(Kw::Shared) => self.typector(false),
            other => {
                let msg = format!("此处期望表达式，实际得到 {}", other.describe());
                self.err("E2001", msg)
            }
        }
    }

    /// 表达式位置的 `function (params): T ... end` —— 闭包字面量
    fn closurelit(&mut self) -> PResult<Exp> {
        self.expect_kw(Kw::Function)?;
        self.expect_sym(Sym::LParen)?;
        let params = self.params()?;
        self.expect_sym(Sym::RParen)?;
        let ret = if self.eat_sym(Sym::Colon) {
            self.parse_type()?
        } else {
            Type::Void
        };
        self.in_fn += 1;
        let body = self.block(&[Stop::End])?;
        self.expect_end()?;
        self.in_fn -= 1;
        Ok(Exp::Closure { params, ret, body })
    }

    fn arraylit(&mut self) -> PResult<Exp> {
        self.expect_sym(Sym::LBracket)?;
        let mut elems = Vec::new();
        if !self.is_sym(Sym::RBracket) {
            loop {
                elems.push(self.exp()?);
                if self.eat_sym(Sym::Comma) {
                    if self.is_sym(Sym::RBracket) {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect_sym(Sym::RBracket)?;
        Ok(Exp::ArrayLit(elems))
    }

    fn maplit(&mut self) -> PResult<Exp> {
        self.expect_sym(Sym::LBrace)?;
        let mut entries = Vec::new();
        if !self.is_sym(Sym::RBrace) {
            loop {
                let key = if self.eat_sym(Sym::LBracket) {
                    let k = self.exp()?;
                    self.expect_sym(Sym::RBracket)?;
                    MapKey::Expr(k)
                } else if matches!(self.peek_clone(), Tok::Name(_)) && self.is_sym_at(1, Sym::Assign) {
                    MapKey::Name(self.expect_name()?)
                } else {
                    return self.err(
                        "E2001",
                        "映射字面量只允许 `{键 = 值}` 或 `{[表达式] = 值}`；数组请用 `[...]`",
                    );
                };
                self.expect_sym(Sym::Assign)?;
                let val = self.exp()?;
                entries.push(MapEntry { key, val });
                if self.eat_sym(Sym::Comma) {
                    if self.is_sym(Sym::RBrace) {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect_sym(Sym::RBrace)?;
        Ok(Exp::MapLit(entries))
    }

    fn structlit(&mut self, tyname: String, args: Vec<Type>) -> PResult<Exp> {
        self.expect_sym(Sym::LBrace)?;
        let mut fields = Vec::new();
        if !self.is_sym(Sym::RBrace) {
            loop {
                let fname = self.expect_name()?;
                self.expect_sym(Sym::Assign)?;
                let v = self.exp()?;
                fields.push((fname, v));
                if self.eat_sym(Sym::Comma) {
                    if self.is_sym(Sym::RBrace) {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect_sym(Sym::RBrace)?;
        Ok(Exp::StructLit(tyname, args, fields))
    }

    fn spawncall(&mut self) -> PResult<Exp> {
        self.expect_kw(Kw::Spawn)?;
        let name = self.expect_name()?;
        self.expect_sym(Sym::LParen)?;
        let args = self.args()?;
        self.expect_sym(Sym::RParen)?;
        Ok(Exp::Spawn(name, args))
    }

    fn typector(&mut self, is_chan: bool) -> PResult<Exp> {
        self.bump(); // chan / shared
        let ty = self.bracket_type()?;
        self.expect_sym(Sym::LParen)?;
        let arg = self.exp()?;
        self.expect_sym(Sym::RParen)?;
        if is_chan {
            Ok(Exp::ChanCtor(ty, Box::new(arg)))
        } else {
            Ok(Exp::SharedCtor(ty, Box::new(arg)))
        }
    }

    fn args(&mut self) -> PResult<Vec<Exp>> {
        let mut v = Vec::new();
        if self.is_sym(Sym::RParen) {
            return Ok(v);
        }
        loop {
            v.push(self.exp()?);
            if self.eat_sym(Sym::Comma) {
                if self.is_sym(Sym::RParen) {
                    break;
                }
            } else {
                break;
            }
        }
        Ok(v)
    }
}