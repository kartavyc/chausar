//! A small, deterministic expression language for formulas, qualification rules, guards and
//! checks. Code decides: these run in Rust, never in a model.
//!
//! `a.hours * a.rate`, `fields.days_overdue > 45 and not fields.disputed`,
//! `contains(lower(fields.notes), "dispute")`, `len(fields.invoices) >= 3`.
//!
//! Numbers are fixed-point decimals with six places, so sums of money-like values never drift.

use serde_json::Value;
use std::fmt;

pub const SCALE: i128 = 1_000_000;

/// A fixed-point decimal with six places.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Num(pub i128);
impl Num {
    pub fn int(i: i64) -> Self {
        Num(i as i128 * SCALE)
    }
    /// Divide by ten to the power `e` (minor units to major units).
    pub fn div_pow10(self, e: u32) -> Self {
        Num(self.0 / 10i128.pow(e))
    }
    /// The whole part, truncated toward zero.
    pub fn to_i64(self) -> i64 {
        (self.0 / SCALE) as i64
    }
    pub fn parse(s: &str) -> Option<Num> {
        let s = s.trim().replace(',', "");
        let (neg, s) = match s.strip_prefix('-') {
            Some(r) => (true, r.to_string()),
            None => (false, s),
        };
        let (whole, frac) = s.split_once('.').unwrap_or((&s, ""));
        if whole.is_empty() && frac.is_empty()
            || !whole.chars().all(|c| c.is_ascii_digit())
            || !frac.chars().all(|c| c.is_ascii_digit())
            || frac.len() > 6
        {
            return None;
        }
        let w: i128 = if whole.is_empty() { 0 } else { whole.parse().ok()? };
        let f: i128 = if frac.is_empty() { 0 } else { format!("{frac:0<6}").parse().ok()? };
        let v = w.checked_mul(SCALE)?.checked_add(f)?;
        Some(Num(if neg { -v } else { v }))
    }
    pub fn from_json(v: &Value) -> Option<Num> {
        match v {
            Value::Number(n) => Num::parse(&n.to_string()),
            Value::String(s) => Num::parse(s),
            _ => None,
        }
    }
    /// Rounded half away from zero to `places` decimals.
    pub fn round(self, places: u32) -> Num {
        let step = 10i128.pow(6 - places.min(6));
        let half = step / 2;
        let r = if self.0 >= 0 { (self.0 + half) / step } else { (self.0 - half) / step };
        Num(r * step)
    }
    pub fn to_json(self) -> Value {
        let s = self.to_string();
        serde_json::from_str::<serde_json::Number>(&s).map(Value::Number).unwrap_or(Value::String(s))
    }
}
impl fmt::Display for Num {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let neg = self.0 < 0;
        let a = self.0.unsigned_abs();
        let (w, fr) = (a / SCALE as u128, a % SCALE as u128);
        let mut frac = format!("{fr:06}");
        while frac.ends_with('0') {
            frac.pop();
        }
        if neg {
            f.write_str("-")?;
        }
        if frac.is_empty() { write!(f, "{w}") } else { write!(f, "{w}.{frac}") }
    }
}

/// What an expression evaluates to.
#[derive(Debug, Clone, PartialEq)]
pub enum V {
    Null,
    Bool(bool),
    Num(Num),
    Str(String),
    List(Vec<V>),
    /// An object; only usable with `len`, `empty` and field access.
    Map(serde_json::Map<String, Value>),
}
impl V {
    pub fn from_json(v: &Value) -> V {
        match v {
            Value::Null => V::Null,
            Value::Bool(b) => V::Bool(*b),
            Value::Number(_) => Num::from_json(v).map_or(V::Null, V::Num),
            Value::String(s) => V::Str(s.clone()),
            Value::Array(a) => V::List(a.iter().map(V::from_json).collect()),
            Value::Object(o) => V::Map(o.clone()),
        }
    }
    pub fn to_json(&self) -> Value {
        match self {
            V::Null => Value::Null,
            V::Bool(b) => Value::Bool(*b),
            V::Num(n) => n.to_json(),
            V::Str(s) => Value::String(s.clone()),
            V::List(l) => Value::Array(l.iter().map(V::to_json).collect()),
            V::Map(m) => Value::Object(m.clone()),
        }
    }
    pub fn truthy(&self) -> bool {
        match self {
            V::Null => false,
            V::Bool(b) => *b,
            V::Num(n) => n.0 != 0,
            V::Str(s) => !s.is_empty(),
            V::List(l) => !l.is_empty(),
            V::Map(m) => !m.is_empty(),
        }
    }
    fn kind(&self) -> &'static str {
        match self {
            V::Null => "nothing",
            V::Bool(_) => "yes/no",
            V::Num(_) => "number",
            V::Str(_) => "text",
            V::List(_) => "list",
            V::Map(_) => "record",
        }
    }
    /// Plain text for templates.
    pub fn text(&self) -> String {
        match self {
            V::Null => String::new(),
            V::Bool(b) => if *b { "yes" } else { "no" }.into(),
            V::Num(n) => n.to_string(),
            V::Str(s) => s.clone(),
            V::List(l) => l.iter().map(V::text).collect::<Vec<_>>().join(", "),
            V::Map(m) => Value::Object(m.clone()).to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Lit(V),
    Path(Vec<String>),
    Not(Box<Expr>),
    Neg(Box<Expr>),
    Bin(Op, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Or,
    And,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Add,
    Sub,
    Mul,
    Div,
}

pub const FUNCTIONS: &[(&str, &str)] = &[
    ("len", "number of items or characters"),
    ("empty", "true when nothing, empty text or an empty list"),
    ("contains", "contains(text_or_list, needle)"),
    ("any_of", "any_of(text, [\"word\", ...]): text contains any of the words, ignoring case"),
    ("lower", "lower-case text"),
    ("min", "smaller of two numbers"),
    ("max", "larger of two numbers"),
    ("round", "round(number, places)"),
    ("coalesce", "first argument that is not nothing"),
    ("in", "in(value, [list])"),
    ("sum", "sum(list, \"field\"): total of a field over a list of records"),
    ("count", "count(list, \"field\", value): records whose field equals value"),
    ("days_since", "days_since(date): whole days from the date to today (negative when it is ahead)"),
    ("days_until", "days_until(date): whole days from today to the date"),
    (
        "hours_until",
        "hours_until(moment): whole hours from now to a date and time (negative once it has passed)",
    ),
    ("time", "time(moment): the time of day where the business is, such as 10:30"),
    ("datetime", "datetime(moment): a date and time as people read them, such as 17 December 2026 at 10:30"),
    ("money", "money(amount, \"INR\"?): the amount as people read it, such as ₹1,88,000"),
    ("date", "date(day): a date as people read it, such as 19 November 2026"),
    ("month", "month(period): a month as people read it, such as December 2026, from 2026-12"),
    ("days", "days(n): a number of days in words, such as 1 day or 2 days"),
    ("number", "number(n): a whole number with its digits grouped as people read them, such as 12,40,000"),
    ("first_words", "first_words(text, n): the first n words of the text, with ... when more follow"),
];

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(Num),
    Str(String),
    Ident(String),
    Sym(&'static str),
    LBracket,
    RBracket,
}

fn lex(src: &str) -> Result<Vec<Tok>, String> {
    let cs: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < cs.len() {
        let c = cs[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() {
            let start = i;
            while i < cs.len() && (cs[i].is_ascii_digit() || cs[i] == '.' || cs[i] == '_') {
                i += 1;
            }
            let t: String = cs[start..i].iter().filter(|c| **c != '_').collect();
            out.push(Tok::Num(Num::parse(&t).ok_or(format!("\"{t}\" is not a number"))?));
        } else if c == '"' || c == '\'' {
            let mut s = String::new();
            i += 1;
            while i < cs.len() && cs[i] != c {
                s.push(cs[i]);
                i += 1;
            }
            if i >= cs.len() {
                return Err("a quote is not closed".into());
            }
            i += 1;
            out.push(Tok::Str(s));
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < cs.len() && (cs[i].is_alphanumeric() || cs[i] == '_' || cs[i] == '.') {
                i += 1;
            }
            out.push(Tok::Ident(cs[start..i].iter().collect()));
        } else {
            let two: String = cs[i..(i + 2).min(cs.len())].iter().collect();
            let sym = match two.as_str() {
                "==" => Some("=="),
                "!=" => Some("!="),
                "<=" => Some("<="),
                ">=" => Some(">="),
                "&&" => Some("and"),
                "||" => Some("or"),
                _ => None,
            };
            if let Some(s) = sym {
                out.push(Tok::Sym(s));
                i += 2;
                continue;
            }
            out.push(match c {
                '<' => Tok::Sym("<"),
                '>' => Tok::Sym(">"),
                '+' => Tok::Sym("+"),
                '-' => Tok::Sym("-"),
                '*' => Tok::Sym("*"),
                '/' => Tok::Sym("/"),
                '(' => Tok::Sym("("),
                ')' => Tok::Sym(")"),
                ',' => Tok::Sym(","),
                '!' => Tok::Sym("not"),
                '[' => Tok::LBracket,
                ']' => Tok::RBracket,
                other => return Err(format!("\"{other}\" is not understood")),
            });
            i += 1;
        }
    }
    Ok(out)
}

/// A stranger's package is parsed when somebody looks at it. These keep the parser, and everything
/// that walks the result, within the stack: how deep brackets, calls and signs may nest, and how many
/// operators there may be (each link of `a + b + c` is one level deeper in the tree). The words of a
/// list cost no depth, so there may be many.
const MAX_NESTING: usize = 32;
const MAX_OPERATORS: usize = 150;
const MAX_TOKENS: usize = 5_000;

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    deep: usize,
}
impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        self.pos += 1;
        t
    }
    fn eat_sym(&mut self, s: &str) -> bool {
        let hit = match self.peek() {
            Some(Tok::Sym(x)) => *x == s,
            Some(Tok::Ident(x)) => (s == "and" || s == "or" || s == "not") && x == s,
            _ => false,
        };
        if hit {
            self.pos += 1;
        }
        hit
    }
    fn expect(&mut self, s: &str) -> Result<(), String> {
        if self.eat_sym(s) { Ok(()) } else { Err(format!("expected \"{s}\"")) }
    }
    /// Parse something that may hold itself again.
    fn inside(&mut self, f: fn(&mut Self) -> Result<Expr, String>) -> Result<Expr, String> {
        if self.deep >= MAX_NESTING {
            return Err("the expression is nested too deeply: split it into simpler ones".into());
        }
        self.deep += 1;
        let e = f(self);
        self.deep -= 1;
        e
    }
    fn expr(&mut self) -> Result<Expr, String> {
        self.inside(Self::or)
    }
    fn or(&mut self) -> Result<Expr, String> {
        let mut l = self.and()?;
        while self.eat_sym("or") {
            l = Expr::Bin(Op::Or, Box::new(l), Box::new(self.and()?));
        }
        Ok(l)
    }
    fn and(&mut self) -> Result<Expr, String> {
        let mut l = self.not()?;
        while self.eat_sym("and") {
            l = Expr::Bin(Op::And, Box::new(l), Box::new(self.not()?));
        }
        Ok(l)
    }
    fn not(&mut self) -> Result<Expr, String> {
        if self.eat_sym("not") { Ok(Expr::Not(Box::new(self.inside(Self::not)?))) } else { self.cmp() }
    }
    fn cmp(&mut self) -> Result<Expr, String> {
        let l = self.add()?;
        for (s, op) in
            [("==", Op::Eq), ("!=", Op::Ne), ("<=", Op::Le), (">=", Op::Ge), ("<", Op::Lt), (">", Op::Gt)]
        {
            if self.eat_sym(s) {
                return Ok(Expr::Bin(op, Box::new(l), Box::new(self.add()?)));
            }
        }
        Ok(l)
    }
    fn add(&mut self) -> Result<Expr, String> {
        let mut l = self.mul()?;
        loop {
            if self.eat_sym("+") {
                l = Expr::Bin(Op::Add, Box::new(l), Box::new(self.mul()?));
            } else if self.eat_sym("-") {
                l = Expr::Bin(Op::Sub, Box::new(l), Box::new(self.mul()?));
            } else {
                return Ok(l);
            }
        }
    }
    fn mul(&mut self) -> Result<Expr, String> {
        let mut l = self.unary()?;
        loop {
            if self.eat_sym("*") {
                l = Expr::Bin(Op::Mul, Box::new(l), Box::new(self.unary()?));
            } else if self.eat_sym("/") {
                l = Expr::Bin(Op::Div, Box::new(l), Box::new(self.unary()?));
            } else {
                return Ok(l);
            }
        }
    }
    fn unary(&mut self) -> Result<Expr, String> {
        if self.eat_sym("-") { Ok(Expr::Neg(Box::new(self.inside(Self::unary)?))) } else { self.atom() }
    }
    fn atom(&mut self) -> Result<Expr, String> {
        match self.next() {
            Some(Tok::Num(n)) => Ok(Expr::Lit(V::Num(n))),
            Some(Tok::Str(s)) => Ok(Expr::Lit(V::Str(s))),
            Some(Tok::Sym("(")) => {
                let e = self.expr()?;
                self.expect(")")?;
                Ok(e)
            }
            Some(Tok::LBracket) => {
                let mut items = Vec::new();
                if self.peek() != Some(&Tok::RBracket) {
                    loop {
                        match self.expr()? {
                            Expr::Lit(v) => items.push(v),
                            _ => return Err("lists may only hold plain values".into()),
                        }
                        if !self.eat_sym(",") {
                            break;
                        }
                    }
                }
                if self.next() != Some(Tok::RBracket) {
                    return Err("a list is not closed with ]".into());
                }
                Ok(Expr::Lit(V::List(items)))
            }
            Some(Tok::Ident(id)) => match id.as_str() {
                "true" => Ok(Expr::Lit(V::Bool(true))),
                "false" => Ok(Expr::Lit(V::Bool(false))),
                "null" | "nothing" => Ok(Expr::Lit(V::Null)),
                _ if self.eat_sym("(") => {
                    if !FUNCTIONS.iter().any(|(f, _)| *f == id) {
                        return Err(format!("there is no function called {id}"));
                    }
                    let mut args = Vec::new();
                    if !self.eat_sym(")") {
                        loop {
                            args.push(self.expr()?);
                            if self.eat_sym(")") {
                                break;
                            }
                            self.expect(",")?;
                        }
                    }
                    Ok(Expr::Call(id, args))
                }
                _ => {
                    if id.ends_with('.') || id.contains("..") {
                        return Err(format!("\"{id}\" is not a complete name"));
                    }
                    Ok(Expr::Path(id.split('.').map(str::to_string).collect()))
                }
            },
            Some(t) => Err(format!("unexpected {t:?}")),
            None => Err("the expression ends too early".into()),
        }
    }
}

/// Parse an expression, with an error a person can act on.
pub fn parse(src: &str) -> Result<Expr, String> {
    let toks = lex(src)?;
    if toks.is_empty() {
        return Err("the expression is empty".into());
    }
    let operator = |t: &&Tok| match t {
        Tok::Sym(s) => !matches!(*s, "(" | ")" | ","),
        Tok::Ident(s) => matches!(s.as_str(), "and" | "or" | "not"),
        _ => false,
    };
    if toks.len() > MAX_TOKENS || toks.iter().filter(operator).count() > MAX_OPERATORS {
        return Err("the expression is too long: split it into simpler ones".into());
    }
    let mut p = Parser { toks, pos: 0, deep: 0 };
    let e = p.expr()?;
    if p.pos < p.toks.len() {
        return Err(format!("unexpected {:?} after a complete expression", p.toks[p.pos]));
    }
    Ok(e)
}

/// Every name the expression reads, as dotted paths.
pub fn paths(e: &Expr) -> Vec<String> {
    let mut out = Vec::new();
    fn walk(e: &Expr, out: &mut Vec<String>) {
        match e {
            Expr::Path(p) => out.push(p.join(".")),
            Expr::Not(x) | Expr::Neg(x) => walk(x, out),
            Expr::Bin(_, a, b) => {
                walk(a, out);
                walk(b, out);
            }
            Expr::Call(_, args) => args.iter().for_each(|a| walk(a, out)),
            Expr::Lit(_) => {}
        }
    }
    walk(e, &mut out);
    out
}

/// Look a dotted path up in a JSON context. Missing is `Null`.
pub fn lookup(ctx: &Value, path: &[String]) -> V {
    let mut cur = ctx;
    for p in path {
        cur = match cur {
            Value::Object(m) => match m.get(p) {
                Some(v) => v,
                None => return V::Null,
            },
            Value::Array(a) => match p.parse::<usize>().ok().and_then(|i| a.get(i)) {
                Some(v) => v,
                None => return V::Null,
            },
            _ => return V::Null,
        };
    }
    V::from_json(cur)
}

pub fn eval(e: &Expr, ctx: &Value) -> Result<V, String> {
    Ok(match e {
        Expr::Lit(v) => v.clone(),
        Expr::Path(p) => lookup(ctx, p),
        Expr::Not(x) => V::Bool(!eval(x, ctx)?.truthy()),
        Expr::Neg(x) => match eval(x, ctx)? {
            V::Num(n) => V::Num(Num(-n.0)),
            other => return Err(format!("cannot make {} negative", other.kind())),
        },
        Expr::Bin(Op::And, a, b) => V::Bool(eval(a, ctx)?.truthy() && eval(b, ctx)?.truthy()),
        Expr::Bin(Op::Or, a, b) => V::Bool(eval(a, ctx)?.truthy() || eval(b, ctx)?.truthy()),
        Expr::Bin(op, a, b) => binary(*op, eval(a, ctx)?, eval(b, ctx)?)?,
        Expr::Call(f, args) => {
            let a: Vec<V> = args.iter().map(|x| eval(x, ctx)).collect::<Result<_, _>>()?;
            match f.as_str() {
                "days_since" | "days_until" | "money" | "date" | "month" | "hours_until" | "time"
                | "datetime" => contextual(f, a, ctx)?,
                _ => call(f, a)?,
            }
        }
    })
}

fn num(v: &V, what: &str) -> Result<Num, String> {
    match v {
        V::Num(n) => Ok(*n),
        V::Str(s) => Num::parse(s).ok_or(format!("{what}: \"{s}\" is not a number")),
        V::Null => Err(format!("{what}: a value is missing")),
        other => Err(format!("{what}: expected a number, found {}", other.kind())),
    }
}
fn binary(op: Op, a: V, b: V) -> Result<V, String> {
    Ok(match op {
        Op::Eq => V::Bool(equal(&a, &b)),
        Op::Ne => V::Bool(!equal(&a, &b)),
        Op::Lt | Op::Le | Op::Gt | Op::Ge => {
            if matches!(a, V::Null) || matches!(b, V::Null) {
                return Ok(V::Bool(false));
            }
            let ord = match (&a, &b) {
                (V::Str(x), V::Str(y)) if Num::parse(x).is_none() || Num::parse(y).is_none() => x.cmp(y),
                _ => num(&a, "compare")?.cmp(&num(&b, "compare")?),
            };
            V::Bool(match op {
                Op::Lt => ord.is_lt(),
                Op::Le => ord.is_le(),
                Op::Gt => ord.is_gt(),
                _ => ord.is_ge(),
            })
        }
        Op::Add => match (&a, &b) {
            (V::Str(x), V::Str(y)) if Num::parse(x).is_none() => V::Str(format!("{x}{y}")),
            _ => V::Num(Num(num(&a, "add")?.0.checked_add(num(&b, "add")?.0).ok_or("too large")?)),
        },
        Op::Sub => V::Num(Num(num(&a, "subtract")?.0 - num(&b, "subtract")?.0)),
        Op::Mul => {
            let p = num(&a, "multiply")?.0.checked_mul(num(&b, "multiply")?.0).ok_or("too large")?;
            V::Num(Num(p / SCALE))
        }
        Op::Div => {
            let d = num(&b, "divide")?;
            if d.0 == 0 {
                return Err("division by zero".into());
            }
            V::Num(Num(num(&a, "divide")?.0.checked_mul(SCALE).ok_or("too large")? / d.0))
        }
        Op::And | Op::Or => unreachable!("handled before"),
    })
}
fn equal(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::Num(_), V::Str(s)) | (V::Str(s), V::Num(_)) => {
            Num::parse(s).is_some_and(|n| V::Num(n) == *a || V::Num(n) == *b)
        }
        _ => a == b,
    }
}
/// `today` comes from the context (a fixed day in scenarios, the workspace's day when live).
fn contextual(f: &str, a: Vec<V>, ctx: &Value) -> Result<V, String> {
    let today = || -> Result<i64, String> {
        ctx.get("today")
            .and_then(Value::as_str)
            .and_then(crate::show::day)
            .ok_or_else(|| "today is not known here".to_string())
    };
    // A moment is a date and time kept as milliseconds, as datetime fields are.
    let moment = |v: &V| -> Result<i64, String> {
        match v {
            V::Num(n) => Ok(n.to_i64()),
            V::Str(s) if s.trim().parse::<i64>().is_ok() => Ok(s.trim().parse::<i64>().unwrap_or_default()),
            other => Err(format!("{f} needs a date and time, not {}", other.kind())),
        }
    };
    let local = |ms: i64| -> Result<chrono::DateTime<chrono_tz::Tz>, String> {
        let tz: chrono_tz::Tz = ctx
            .get("timezone")
            .and_then(Value::as_str)
            .and_then(|t| t.parse().ok())
            .ok_or_else(|| "the business's time zone is not known here".to_string())?;
        chrono::DateTime::from_timestamp_millis(ms)
            .map(|t| t.with_timezone(&tz))
            .ok_or_else(|| format!("{ms} is not a date and time"))
    };
    Ok(match (f, a.as_slice()) {
        (_, [V::Null, ..]) => V::Null,
        ("hours_until", [m]) => {
            let now = ctx.get("now").and_then(Value::as_i64).ok_or("now is not known here")?;
            V::Num(Num::int((moment(m)? - now).div_euclid(3_600_000)))
        }
        ("time", [m]) => V::Str(local(moment(m)?)?.format("%H:%M").to_string()),
        ("datetime", [m]) => {
            let t = local(moment(m)?)?;
            let day = crate::show::date(&t.format("%Y-%m-%d").to_string()).unwrap_or_default();
            V::Str(format!("{day} at {}", t.format("%H:%M")))
        }
        ("days_since", [V::Str(d)]) => {
            V::Num(Num::int(today()? - crate::show::day(d).ok_or(format!("{d} is not a date"))?))
        }
        ("days_until", [V::Str(d)]) => {
            V::Num(Num::int(crate::show::day(d).ok_or(format!("{d} is not a date"))? - today()?))
        }
        ("date", [V::Str(d)]) => V::Str(crate::show::date(d).ok_or(format!("{d} is not a date"))?),
        ("month", [V::Str(p)]) if p.len() >= 7 && crate::show::day(&format!("{}-01", &p[..7])).is_some() => {
            V::Str(crate::show::month_name(&p[..7]))
        }
        ("money", [V::Num(n)]) | ("money", [V::Num(n), V::Null]) => {
            let cur = ctx.get("currency").and_then(Value::as_str).unwrap_or("INR");
            V::Str(crate::show::money(*n, cur))
        }
        ("money", [V::Num(n), V::Str(c)]) => V::Str(crate::show::money(*n, c)),
        // Answers arrive as text, such as "4000".
        ("money", [V::Str(t), rest @ ..]) if Num::parse(t.trim()).is_some() => {
            let mut a = vec![V::Num(Num::parse(t.trim()).unwrap_or(Num::int(0)))];
            a.extend(rest.iter().cloned());
            return contextual(f, a, ctx);
        }
        _ => return Err(format!("{f} was given the wrong kind of value")),
    })
}

fn call(f: &str, a: Vec<V>) -> Result<V, String> {
    let arity = |n: usize| {
        if a.len() == n { Ok(()) } else { Err(format!("{f} takes {n} value(s), not {}", a.len())) }
    };
    Ok(match f {
        "len" => {
            arity(1)?;
            V::Num(Num::int(match &a[0] {
                V::Null => 0,
                V::Str(s) => s.chars().count() as i64,
                V::List(l) => l.len() as i64,
                V::Map(m) => m.len() as i64,
                other => return Err(format!("len of {} has no meaning", other.kind())),
            }))
        }
        "empty" => {
            arity(1)?;
            V::Bool(!a[0].truthy() && !matches!(a[0], V::Num(_) | V::Bool(_)))
        }
        "contains" => {
            arity(2)?;
            V::Bool(match (&a[0], &a[1]) {
                (V::Str(h), n) => h.contains(&n.text()),
                (V::List(l), n) => l.iter().any(|x| equal(x, n)),
                (V::Null, _) => false,
                (other, _) => return Err(format!("contains needs text or a list, not {}", other.kind())),
            })
        }
        "any_of" => {
            arity(2)?;
            let h = a[0].text().to_lowercase();
            match &a[1] {
                V::List(words) => V::Bool(words.iter().any(|w| h.contains(&w.text().to_lowercase()))),
                _ => return Err("any_of needs a list of words".into()),
            }
        }
        "lower" => {
            arity(1)?;
            V::Str(a[0].text().to_lowercase())
        }
        "days" => {
            arity(1)?;
            let n = num(&a[0], "days")?.round(0).to_i64();
            V::Str(format!("{n} {}", if n == 1 { "day" } else { "days" }))
        }
        "number" => {
            arity(1)?;
            // A figure nobody gave reads as nothing, not as an error, so `{{ number(x)? }}` can leave it out.
            if matches!(a[0], V::Null) {
                return Ok(V::Str(String::new()));
            }
            let n = num(&a[0], "number")?.round(0).to_i64();
            let s = crate::show::group(&n.abs().to_string(), true);
            V::Str(if n < 0 { format!("-{s}") } else { s })
        }
        "first_words" => {
            arity(2)?;
            let n = num(&a[1], "first_words")?.to_i64();
            let text = a[0].text();
            let words: Vec<&str> = text.split_whitespace().collect();
            let n = n.max(1) as usize;
            V::Str(if words.len() > n { format!("{}...", words[..n].join(" ")) } else { words.join(" ") })
        }
        "min" | "max" => {
            arity(2)?;
            let (x, y) = (num(&a[0], f)?, num(&a[1], f)?);
            V::Num(if (f == "min") == (x <= y) { x } else { y })
        }
        "round" => {
            arity(2)?;
            let places = num(&a[1], "round")?.0 / SCALE;
            V::Num(num(&a[0], "round")?.round(places.clamp(0, 6) as u32))
        }
        "coalesce" => a.into_iter().find(|v| !matches!(v, V::Null)).unwrap_or(V::Null),
        "in" => {
            arity(2)?;
            match &a[1] {
                V::List(l) => V::Bool(l.iter().any(|x| equal(x, &a[0]))),
                _ => return Err("in needs a list".into()),
            }
        }
        "sum" | "count" => {
            if a.len() < 2 {
                return Err(format!("{f} needs a list and a field name"));
            }
            let field = a[1].text();
            let rows = match &a[0] {
                V::List(l) => l.clone(),
                V::Null => vec![],
                other => return Err(format!("{f} needs a list, not {}", other.kind())),
            };
            // A field name, or a path into each record such as `fields.amount`.
            let get = |r: &V| match r {
                V::Map(m) => {
                    let mut parts = field.split('.');
                    let first = parts.next().unwrap_or_default();
                    let mut v = m.get(first).cloned();
                    for p in parts {
                        v = v.and_then(|x| x.get(p).cloned());
                    }
                    v.as_ref().map(V::from_json).unwrap_or(V::Null)
                }
                _ => V::Null,
            };
            if f == "sum" {
                let mut t = Num(0);
                for r in &rows {
                    if let V::Num(n) = get(r) {
                        t = Num(t.0 + n.0);
                    } else if let V::Str(s) = get(r) {
                        t = Num(t.0 + Num::parse(&s).ok_or(format!("sum: \"{s}\" is not a number"))?.0);
                    }
                }
                V::Num(t)
            } else {
                let want = a.get(2).cloned().unwrap_or(V::Bool(true));
                V::Num(Num::int(rows.iter().filter(|r| equal(&get(r), &want)).count() as i64))
            }
        }
        _ => return Err(format!("there is no function called {f}")),
    })
}

/// Parse and evaluate in one go.
pub fn run(src: &str, ctx: &Value) -> Result<V, String> {
    eval(&parse(src)?, ctx)
}

#[cfg(test)]
mod t {
    use super::*;
    use serde_json::json;

    /// Each of these once ended the whole engine (fourth safety review, finding 26).
    #[test]
    fn nothing_anybody_writes_can_exhaust_the_stack() {
        let n = 300_000;
        let deep = [
            format!("{}1{}", "(".repeat(n), ")".repeat(n)),
            format!("{}1{}", "lower(".repeat(n), ")".repeat(n)),
            format!("{}1", "not ".repeat(n)),
            format!("{}1", "-".repeat(n)),
            format!("{}1{}", "[".repeat(n), "]".repeat(n)),
            "(".repeat(n),
            vec!["1"; n].join(" + "),
            vec!["a"; n].join(" and "),
        ];
        for src in &deep {
            assert!(parse(src).is_err_and(|e| e.contains("simpler")), "{}...", &src[..12]);
        }
        // Within the limits it is read and worked out, on the small stack that requests run on.
        let chain = vec!["1"; 150].join(" + ");
        let nested = format!("{}{chain}{}", "(".repeat(30), ")".repeat(30));
        let words = format!("any_of('a b', [{}'b'])", "'word', ".repeat(2_000));
        std::thread::Builder::new()
            .stack_size(1 << 20)
            .spawn(move || {
                assert_eq!(run(&nested, &json!({})).unwrap(), V::Num(Num::int(150)));
                assert_eq!(run(&words, &json!({})).unwrap(), V::Bool(true));
            })
            .unwrap()
            .join()
            .unwrap();
    }
    #[test]
    fn decimals_do_not_drift() {
        let v = run("a.x * 3 / 3 + 0.1 + 0.2", &json!({"a": {"x": "10"}})).unwrap();
        assert_eq!(v, V::Num(Num::parse("10.3").unwrap()));
        assert_eq!(Num::parse("1500.5").unwrap().to_string(), "1500.5");
        assert_eq!(Num::parse("2.345").unwrap().round(2).to_string(), "2.35");
    }
    #[test]
    fn logic_and_functions() {
        let ctx = json!({"fields": {"days": 50, "notes": "Customer DISPUTES the bill", "inv": [{"amt": 2}, {"amt": "3.5"}]}});
        assert_eq!(
            run("fields.days > 45 and not contains(lower(fields.notes), 'dispute')", &ctx),
            Ok(V::Bool(false))
        );
        assert_eq!(run("any_of(fields.notes, ['refund', 'dispute'])", &ctx), Ok(V::Bool(true)));
        assert_eq!(run("sum(fields.inv, 'amt')", &ctx), Ok(V::Num(Num::parse("5.5").unwrap())));
        assert_eq!(run("empty(fields.missing)", &ctx), Ok(V::Bool(true)));
        assert_eq!(run("fields.missing > 3", &ctx), Ok(V::Bool(false)));
        assert!(run("1 / 0", &ctx).is_err());
        assert!(parse("fields.days >").is_err());
        assert!(parse("nope(1)").is_err());
        assert_eq!(paths(&parse("a.b + min(c.d, 2)").unwrap()), vec!["a.b", "c.d"]);
    }
}
