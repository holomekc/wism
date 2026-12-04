//! Visibility conditions.
//!
//! The official client decides which parameters exist, and which are read-only, with about a
//! thousand small compiled C# predicates such as
//! `Busconfig.HasMK(1) && !Busconfig.HasBM(1) && This.CfgIdx() != 8`. The data generator keeps
//! their source text; this module parses it into a typed expression tree (unknown methods or
//! type errors fail at load time) and evaluates it with C# nullable ("lifted") semantics:
//!
//! - `a == b` is true when both are null or both have the same value; `!=` is its negation;
//! - `<`, `<=`, `>`, `>=` are false whenever one side is null.

use std::fmt;

use rust_decimal::Decimal;

/// Answers the questions a condition can ask about the installation.
pub trait Environment {
    fn busconfig(&self, method: BusMethod, args: &[Arg]) -> Val;
    fn this(&self, method: ThisMethod, args: &[Arg]) -> Val;
    /// The user the condition is evaluated for; `None` when evaluated by the server itself.
    fn user(&self) -> Option<User>;
    /// Current value of a parameter (by template id) of the device being evaluated.
    fn value(&self, ptid: u32) -> Option<Decimal>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct User {
    pub read_only: bool,
    pub app: bool,
    pub expert: bool,
}

/// Result of a method call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Val {
    Bool(bool),
    Number(Option<Decimal>),
}

/// An evaluated method argument.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Arg {
    Int(i64),
    Text(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArgKind {
    Int,
    Text,
}

macro_rules! methods {
    ($(#[$meta:meta])* $name:ident { $($method:ident ( $($arg:ident),* ) -> $ret:ident),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $($method),*
        }

        impl $name {
            fn from_name(name: &str) -> Option<Self> {
                match name {
                    $(stringify!($method) => Some(Self::$method),)*
                    _ => None,
                }
            }

            fn params(self) -> &'static [ArgKind] {
                match self {
                    $(Self::$method => &[$(ArgKind::$arg),*],)*
                }
            }

            /// Whether the method returns a (nullable) number rather than a boolean.
            pub fn returns_number(self) -> bool {
                match self {
                    $(Self::$method => matches!(Ty::$ret, Ty::Num),)*
                }
            }

            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$method => stringify!($method),)*
                }
            }
        }
    };
}

methods! {
    /// Questions about the whole installation (`IBusconfig`).
    BusMethod {
        GetFirmwareComputed(Text, Int) -> Num,
        GetGatewayFirmware() -> Num,
        IsHG1(Text) -> Bool,
        IsHostOfMM1(Text) -> Bool,
        IsBM0Master() -> Bool,
        HasOneSystemHotWaterStorage() -> Bool,
        HasSeveralSystemHotWaterStorage() -> Bool,
        HasOneHotWaterStorage() -> Bool,
        HasSeveralHotWaterStorage() -> Bool,
        HasNoSystemMixedCircuit() -> Bool,
        HasOneSystemMixedCircuit() -> Bool,
        HasSeveralSystemMixedCircuits() -> Bool,
        HasHK() -> Bool,
        HasMK(Int) -> Bool,
        HasOneMK() -> Bool,
        HasSeveralMK() -> Bool,
        HasBM(Int) -> Bool,
        HasBM2(Int) -> Bool,
        HasRM2(Int) -> Bool,
        HasOneHG() -> Bool,
        HasSeveralHG() -> Bool,
        HG1IsCombinedDevice() -> Bool,
        HasWWSystemspeicher(Int) -> Bool,
        HasSpeicher(Int) -> Bool,
        HasZirkHG() -> Bool,
        HasZirkSol() -> Bool,
        HasKM() -> Bool,
        HasMM(Int) -> Bool,
        HasR3() -> Bool,
        HasCWL(Int) -> Bool,
        HasCWLGen1(Int) -> Bool,
        HasCWLGen2(Int) -> Bool,
        HasDFB(Int) -> Bool,
        HasAFB(Int) -> Bool,
        HasSmartHome() -> Bool,
        HasSmartHomeAlphaEos() -> Bool,
        HasSmartHomeWibutlerPro() -> Bool,
    }
}

methods! {
    /// Questions about the device the parameter belongs to (`IThis`).
    ThisMethod {
        GetDeviceIndex() -> Num,
        GetInstallationConfigIndex() -> Num,
        CfgIdx() -> Num,
        GetFirmwareComputed() -> Num,
        IsDeviceIndex0() -> Bool,
        IsDeviceIndex1() -> Bool,
        IsDeviceIndex2() -> Bool,
        IsDeviceIndex3() -> Bool,
        IsDeviceIndex4() -> Bool,
        IsDeviceIndex5() -> Bool,
        IsDeviceIndex6() -> Bool,
        IsDeviceIndex7() -> Bool,
        IsDeviceIndex2to7() -> Bool,
        IsHG2() -> Bool,
        IsHG3() -> Bool,
        IsHG4() -> Bool,
        IsHG5() -> Bool,
        IsHK() -> Bool,
        IsHostHG() -> Bool,
        IsHostKM() -> Bool,
        IsHostMM() -> Bool,
        IsHostR3() -> Bool,
        IsHostIndex(Int) -> Bool,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UserMethod {
    HasReadOnly,
    IsApp,
    IsExpert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ty {
    Bool,
    Num,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CmpOp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, PartialEq)]
enum Expr {
    Bool(bool),
    Number(Option<Decimal>),
    Text(String),
    Not(Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Compare(CmpOp, Box<Expr>, Box<Expr>),
    HasValue(Box<Expr>),
    Value(u32),
    Bus(BusMethod, Vec<Expr>),
    This(ThisMethod, Vec<Expr>),
    UserPresent,
    User(UserMethod),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message} at byte {position}")]
pub struct ConditionError {
    pub message: String,
    pub position: usize,
}

/// A parsed condition.
#[derive(Debug, Clone, PartialEq)]
pub struct Condition(Expr);

impl Condition {
    pub fn parse(src: &str) -> Result<Self, ConditionError> {
        let tokens = tokenize(src)?;
        let mut p = Parser {
            tokens,
            pos: 0,
            end: src.len(),
        };
        let expr = p.or()?;
        if let Some((_, at)) = p.tokens.get(p.pos) {
            return Err(err("unexpected input", *at));
        }
        expect_ty(&expr, Ty::Bool, 0)?;
        Ok(Self(expr))
    }

    pub fn met(&self, env: &dyn Environment) -> bool {
        bool_of(&self.0, env)
    }

    /// Parameter template ids whose values the condition reads, sorted and deduplicated.
    pub fn value_dependencies(&self) -> Vec<u32> {
        let mut out = Vec::new();
        collect_values(&self.0, &mut out);
        out.sort_unstable();
        out.dedup();
        out
    }
}

impl fmt::Display for BusMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl fmt::Display for ThisMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

// ---------------------------------------------------------------------------------------
// Evaluation

fn bool_of(e: &Expr, env: &dyn Environment) -> bool {
    match e {
        Expr::Bool(b) => *b,
        Expr::Not(x) => !bool_of(x, env),
        Expr::And(a, b) => bool_of(a, env) && bool_of(b, env),
        Expr::Or(a, b) => bool_of(a, env) || bool_of(b, env),
        Expr::Compare(op, a, b) => compare(*op, num_of(a, env), num_of(b, env)),
        Expr::HasValue(x) => num_of(x, env).is_some(),
        Expr::UserPresent => env.user().is_some(),
        Expr::User(m) => env.user().is_some_and(|u| match m {
            UserMethod::HasReadOnly => u.read_only,
            UserMethod::IsApp => u.app,
            UserMethod::IsExpert => u.expert,
        }),
        Expr::Bus(m, args) => matches!(env.busconfig(*m, &args_of(args, env)), Val::Bool(true)),
        Expr::This(m, args) => matches!(env.this(*m, &args_of(args, env)), Val::Bool(true)),
        // Type checking at parse time rules these out.
        Expr::Number(_) | Expr::Text(_) | Expr::Value(_) => false,
    }
}

fn num_of(e: &Expr, env: &dyn Environment) -> Option<Decimal> {
    let val = match e {
        Expr::Number(n) => return *n,
        Expr::Value(ptid) => return env.value(*ptid),
        Expr::Bus(m, args) => env.busconfig(*m, &args_of(args, env)),
        Expr::This(m, args) => env.this(*m, &args_of(args, env)),
        _ => return None,
    };
    match val {
        Val::Number(n) => n,
        Val::Bool(_) => None,
    }
}

fn args_of(args: &[Expr], env: &dyn Environment) -> Vec<Arg> {
    args.iter()
        .map(|a| match a {
            Expr::Text(s) => Arg::Text(s.clone()),
            other => Arg::Int(
                num_of(other, env)
                    .and_then(|d| i64::try_from(d.trunc()).ok())
                    .unwrap_or(i64::MIN),
            ),
        })
        .collect()
}

fn compare(op: CmpOp, a: Option<Decimal>, b: Option<Decimal>) -> bool {
    match op {
        CmpOp::Eq => a == b,
        CmpOp::Ne => a != b,
        _ => match (a, b) {
            (Some(a), Some(b)) => match op {
                CmpOp::Lt => a < b,
                CmpOp::Le => a <= b,
                CmpOp::Gt => a > b,
                _ => a >= b,
            },
            _ => false,
        },
    }
}

fn collect_values(e: &Expr, out: &mut Vec<u32>) {
    match e {
        Expr::Value(ptid) => out.push(*ptid),
        Expr::Not(x) | Expr::HasValue(x) => collect_values(x, out),
        Expr::And(a, b) | Expr::Or(a, b) | Expr::Compare(_, a, b) => {
            collect_values(a, out);
            collect_values(b, out);
        }
        Expr::Bus(_, args) | Expr::This(_, args) => {
            for a in args {
                collect_values(a, out);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------------------
// Parsing

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Ident(String),
    Number(Decimal),
    Text(String),
    Not,
    And,
    Or,
    Cmp(CmpOp),
    Open,
    Close,
    Comma,
    Dot,
    Question,
}

fn err(message: impl Into<String>, position: usize) -> ConditionError {
    ConditionError {
        message: message.into(),
        position,
    }
}

/// Operators and punctuation, longest first.
const SYMBOLS: &[(&str, Tok)] = &[
    ("&&", Tok::And),
    ("||", Tok::Or),
    ("==", Tok::Cmp(CmpOp::Eq)),
    ("!=", Tok::Cmp(CmpOp::Ne)),
    ("<=", Tok::Cmp(CmpOp::Le)),
    (">=", Tok::Cmp(CmpOp::Ge)),
    ("<", Tok::Cmp(CmpOp::Lt)),
    (">", Tok::Cmp(CmpOp::Gt)),
    ("!", Tok::Not),
    ("(", Tok::Open),
    (")", Tok::Close),
    (",", Tok::Comma),
    (".", Tok::Dot),
    ("?", Tok::Question),
];

fn tokenize(src: &str) -> Result<Vec<(Tok, usize)>, ConditionError> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(c) = src[i..].chars().next() {
        let rest = &src[i..];
        let start = i;
        if c.is_ascii_whitespace() {
            i += 1;
        } else if let Some((sym, tok)) = SYMBOLS.iter().find(|(s, _)| rest.starts_with(s)) {
            out.push((tok.clone(), start));
            i += sym.len();
        } else if c == '"' {
            let len = rest[1..]
                .find('"')
                .ok_or_else(|| err("unterminated string", start))?;
            out.push((Tok::Text(rest[1..=len].to_owned()), start));
            i += len + 2;
        } else if c.is_ascii_digit() {
            let len = rest
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .unwrap_or(rest.len());
            let number = rest[..len].parse().map_err(|_| err("bad number", start))?;
            out.push((Tok::Number(number), start));
            // C# decimal literal suffix
            i += len + usize::from(rest[len..].starts_with('m'));
        } else if c.is_ascii_alphabetic() || c == '_' {
            let len = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            out.push((Tok::Ident(rest[..len].to_owned()), start));
            i += len;
        } else {
            return Err(err(format!("unexpected character {c:?}"), start));
        }
    }
    Ok(out)
}

struct Parser {
    tokens: Vec<(Tok, usize)>,
    pos: usize,
    end: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos).map(|(t, _)| t)
    }

    fn at(&self) -> usize {
        self.tokens.get(self.pos).map_or(self.end, |(_, p)| *p)
    }

    fn eat(&mut self, tok: &Tok) -> bool {
        if self.peek() == Some(tok) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, tok: &Tok) -> Result<(), ConditionError> {
        if self.eat(tok) {
            Ok(())
        } else {
            Err(err(format!("expected {tok:?}"), self.at()))
        }
    }

    fn ident(&mut self) -> Result<String, ConditionError> {
        match self.peek() {
            Some(Tok::Ident(s)) => {
                let s = s.clone();
                self.pos += 1;
                Ok(s)
            }
            _ => Err(err("expected a name", self.at())),
        }
    }

    fn or(&mut self) -> Result<Expr, ConditionError> {
        self.logical(&Tok::Or, Self::and, Expr::Or)
    }

    fn and(&mut self) -> Result<Expr, ConditionError> {
        self.logical(&Tok::And, Self::comparison, Expr::And)
    }

    /// A left-associative chain of boolean operands joined by `op`.
    fn logical(
        &mut self,
        op: &Tok,
        operand: fn(&mut Self) -> Result<Expr, ConditionError>,
        join: fn(Box<Expr>, Box<Expr>) -> Expr,
    ) -> Result<Expr, ConditionError> {
        let start = self.at();
        let mut left = operand(self)?;
        while self.eat(op) {
            expect_ty(&left, Ty::Bool, start)?;
            let at = self.at();
            let right = operand(self)?;
            expect_ty(&right, Ty::Bool, at)?;
            left = join(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn comparison(&mut self) -> Result<Expr, ConditionError> {
        // `User == null` / `User != null`
        if self.peek() == Some(&Tok::Ident("User".into()))
            && matches!(
                self.tokens.get(self.pos + 1),
                Some((Tok::Cmp(CmpOp::Eq | CmpOp::Ne), _))
            )
        {
            let at = self.at();
            self.pos += 1;
            let negate = self.eat(&Tok::Cmp(CmpOp::Eq));
            if !negate {
                self.pos += 1;
            }
            if self.ident()? != "null" {
                return Err(err("User can only be compared with null", at));
            }
            let present = Expr::UserPresent;
            return Ok(if negate {
                Expr::Not(Box::new(present))
            } else {
                present
            });
        }

        let start = self.at();
        let left = self.unary()?;
        let Some(Tok::Cmp(op)) = self.peek().cloned() else {
            return Ok(left);
        };
        self.pos += 1;
        expect_ty(&left, Ty::Num, start)?;
        let at = self.at();
        let right = self.unary()?;
        expect_ty(&right, Ty::Num, at)?;
        Ok(Expr::Compare(op, Box::new(left), Box::new(right)))
    }

    fn unary(&mut self) -> Result<Expr, ConditionError> {
        if self.eat(&Tok::Not) {
            let at = self.at();
            let inner = self.unary()?;
            expect_ty(&inner, Ty::Bool, at)?;
            return Ok(Expr::Not(Box::new(inner)));
        }
        self.primary()
    }

    fn primary(&mut self) -> Result<Expr, ConditionError> {
        let at = self.at();
        match self.peek().cloned() {
            Some(Tok::Open) => {
                // `(decimal?)` cast: numbers are decimals already
                if matches!(self.tokens.get(self.pos + 1), Some((Tok::Ident(s), _)) if s == "decimal")
                    && matches!(self.tokens.get(self.pos + 2), Some((Tok::Question, _)))
                {
                    self.pos += 3;
                    self.expect(&Tok::Close)?;
                    let inner = self.unary()?;
                    expect_ty(&inner, Ty::Num, at)?;
                    return Ok(inner);
                }
                self.pos += 1;
                let inner = self.or()?;
                self.expect(&Tok::Close)?;
                Ok(inner)
            }
            Some(Tok::Number(n)) => {
                self.pos += 1;
                Ok(Expr::Number(Some(n)))
            }
            Some(Tok::Text(s)) => {
                self.pos += 1;
                Ok(Expr::Text(s))
            }
            Some(Tok::Ident(name)) => {
                self.pos += 1;
                let expr = match name.as_str() {
                    "True" => Expr::Bool(true),
                    "False" => Expr::Bool(false),
                    "null" => Expr::Number(None),
                    "resolveValueFunc" => {
                        self.expect(&Tok::Open)?;
                        let ptid = match self.peek().cloned() {
                            Some(Tok::Number(n)) => {
                                u32::try_from(n).map_err(|_| err("bad parameter id", self.at()))?
                            }
                            _ => return Err(err("expected a parameter id", self.at())),
                        };
                        self.pos += 1;
                        self.expect(&Tok::Close)?;
                        Expr::Value(ptid)
                    }
                    "Busconfig" | "This" | "User" => {
                        self.expect(&Tok::Dot)?;
                        let method = self.ident()?;
                        self.call(&name, &method, at)?
                    }
                    _ => return Err(err(format!("unknown name {name}"), at)),
                };
                if self.eat(&Tok::Dot) {
                    let at = self.at();
                    if self.ident()? != "HasValue" {
                        return Err(err("only .HasValue is supported", at));
                    }
                    expect_ty(&expr, Ty::Num, at)?;
                    return Ok(Expr::HasValue(Box::new(expr)));
                }
                Ok(expr)
            }
            _ => Err(err("expected an expression", at)),
        }
    }

    fn call(&mut self, target: &str, method: &str, at: usize) -> Result<Expr, ConditionError> {
        self.expect(&Tok::Open)?;
        let mut args = Vec::new();
        if !self.eat(&Tok::Close) {
            loop {
                args.push((self.at(), self.or()?));
                if self.eat(&Tok::Close) {
                    break;
                }
                self.expect(&Tok::Comma)?;
            }
        }
        let unknown = || err(format!("unknown method {target}.{method}"), at);
        let (expr, params): (Expr, &[ArgKind]) = match target {
            "Busconfig" => {
                let m = BusMethod::from_name(method).ok_or_else(unknown)?;
                (Expr::Bus(m, Vec::new()), m.params())
            }
            "This" => {
                let m = ThisMethod::from_name(method).ok_or_else(unknown)?;
                (Expr::This(m, Vec::new()), m.params())
            }
            _ => {
                let m = match method {
                    "HasReadOnly" => UserMethod::HasReadOnly,
                    "IsApp" => UserMethod::IsApp,
                    "IsExpert" => UserMethod::IsExpert,
                    _ => return Err(unknown()),
                };
                (Expr::User(m), &[])
            }
        };
        if args.len() != params.len() {
            return Err(err(
                format!("{target}.{method} takes {} argument(s)", params.len()),
                at,
            ));
        }
        for ((arg_at, arg), kind) in args.iter().zip(params) {
            let ok = match kind {
                ArgKind::Text => matches!(arg, Expr::Text(_)),
                // Integer arguments are literals or integer-valued methods, never null.
                ArgKind::Int => match arg {
                    Expr::Number(n) => n.is_some(),
                    Expr::Bus(m, _) => m.returns_number(),
                    Expr::This(m, _) => m.returns_number(),
                    _ => false,
                },
            };
            if !ok {
                return Err(err(format!("bad argument for {target}.{method}"), *arg_at));
            }
        }
        let args: Vec<Expr> = args.into_iter().map(|(_, a)| a).collect();
        Ok(match expr {
            Expr::Bus(m, _) => Expr::Bus(m, args),
            Expr::This(m, _) => Expr::This(m, args),
            other => other,
        })
    }
}

fn ty_of(e: &Expr) -> Option<Ty> {
    match e {
        Expr::Bool(_)
        | Expr::Not(_)
        | Expr::And(..)
        | Expr::Or(..)
        | Expr::Compare(..)
        | Expr::HasValue(_)
        | Expr::UserPresent
        | Expr::User(_) => Some(Ty::Bool),
        Expr::Number(_) | Expr::Value(_) => Some(Ty::Num),
        Expr::Bus(m, _) => Some(if m.returns_number() {
            Ty::Num
        } else {
            Ty::Bool
        }),
        Expr::This(m, _) => Some(if m.returns_number() {
            Ty::Num
        } else {
            Ty::Bool
        }),
        Expr::Text(_) => None,
    }
}

fn expect_ty(e: &Expr, ty: Ty, at: usize) -> Result<(), ConditionError> {
    if ty_of(e) == Some(ty) {
        Ok(())
    } else {
        Err(err(format!("expected a {ty:?} expression"), at))
    }
}
