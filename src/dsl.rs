//! DSL 表达式求值器。
//!
//! 对标模板里的 `matchers.dsl` / `extractors.dsl` 以及 `{{...}}` 插值。
//! 纯手写 tokenizer + 递归下降 + AST 求值，不使用任何代码执行，避免第三方
//! POC 触发任意代码。
//!
//! 运算符：`|| && ! == != > < >= <= + - * / %` 与括号、数组字面量。
//! 缺失变量返回空字符串而不是报错，单个写错的模板不该打断整轮扫描。

use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Num(f64),
    Str(String),
    Bool(bool),
    List(Vec<Value>),
}

impl Value {
    pub fn text(&self) -> String {
        match self {
            Value::Null => String::new(),
            Value::Num(n) => {
                if n.fract() == 0.0 && n.abs() < 1e15 {
                    format!("{}", *n as i64)
                } else {
                    format!("{n}")
                }
            }
            Value::Str(s) => s.clone(),
            Value::Bool(b) => {
                if *b {
                    "true".into()
                } else {
                    "false".into()
                }
            }
            Value::List(items) => items.iter().map(|v| v.text()).collect::<Vec<_>>().join(", "),
        }
    }

    pub fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Num(n) => *n != 0.0,
            Value::Str(s) => !s.is_empty(),
            Value::Bool(b) => *b,
            Value::List(l) => !l.is_empty(),
        }
    }

    pub fn num(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            Value::Str(s) => {
                let t = s.trim();
                t.parse::<f64>().ok()
            }
            _ => None,
        }
    }

    fn list(&self) -> Vec<Value> {
        match self {
            Value::List(l) => l.clone(),
            Value::Null => vec![],
            other => vec![other.clone()],
        }
    }
}

/// 求值上下文：变量名（大小写不敏感，原版统一 lower）。
#[derive(Clone, Debug, Default)]
pub struct Context {
    map: HashMap<String, Value>,
}

impl Context {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn insert(&mut self, key: &str, value: Value) {
        self.map.insert(key.to_lowercase(), value);
    }
    pub fn insert_str(&mut self, key: &str, value: impl Into<String>) {
        self.insert(key, Value::Str(value.into()));
    }
    pub fn insert_num(&mut self, key: &str, value: f64) {
        self.insert(key, Value::Num(value));
    }
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.map.get(&key.to_lowercase())
    }
    pub fn extend(&mut self, other: &Context) {
        for (k, v) in &other.map {
            self.map.insert(k.clone(), v.clone());
        }
    }
}

// ---------- tokenizer ----------

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Op(String),
    Eof,
}

fn tokenize(src: &str) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        // 字符串字面量
        if c == '\'' || c == '"' {
            let quote = c;
            let mut s = String::new();
            i += 1;
            while i < chars.len() && chars[i] != quote {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    let e = chars[i + 1];
                    match e {
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        'r' => s.push('\r'),
                        '0' => s.push('\0'),
                        'x' => {
                            let mut hex = String::new();
                            let mut j = i + 2;
                            while j < chars.len() && j < i + 4 && chars[j].is_ascii_hexdigit() {
                                hex.push(chars[j]);
                                j += 1;
                            }
                            if let Ok(b) = u8::from_str_radix(&hex, 16) {
                                s.push(b as char);
                            }
                            i = j;
                            continue;
                        }
                        other => s.push(other),
                    }
                    i += 2;
                    continue;
                }
                s.push(chars[i]);
                i += 1;
            }
            i += 1; // 跳过收尾引号
            out.push(Tok::Str(s));
            continue;
        }
        // 数字
        if c.is_ascii_digit() || (c == '.' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit()) {
            let mut num = String::new();
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                num.push(chars[i]);
                i += 1;
            }
            match num.parse::<f64>() {
                Ok(n) => out.push(Tok::Num(n)),
                Err(_) => return Err(format!("无法解析数字：{num}")),
            }
            continue;
        }
        // 标识符
        if c.is_alphabetic() || c == '_' {
            let mut id = String::new();
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                id.push(chars[i]);
                i += 1;
            }
            out.push(Tok::Ident(id));
            continue;
        }
        // 多字符运算符
        let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
        if ["==", "!=", ">=", "<=", "&&", "||"].contains(&two.as_str()) {
            out.push(Tok::Op(two));
            i += 2;
            continue;
        }
        if "!<>+-*/%()[],".contains(c) {
            out.push(Tok::Op(c.to_string()));
            i += 1;
            continue;
        }
        return Err(format!("第 {} 个字符处出现无法识别的符号: {c}", i + 1));
    }
    out.push(Tok::Eof);
    Ok(out)
}

// ---------- AST ----------

#[derive(Debug, Clone)]
enum Node {
    Num(f64),
    Str(String),
    Var(String),
    Arr(Vec<Node>),
    Not(Box<Node>),
    Neg(Box<Node>),
    Bin(String, Box<Node>, Box<Node>),
    Call(String, Vec<Node>),
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        self.toks.get(self.pos).unwrap_or(&Tok::Eof)
    }
    fn next(&mut self) -> Tok {
        let t = self.toks.get(self.pos).cloned().unwrap_or(Tok::Eof);
        self.pos += 1;
        t
    }
    fn accept_op(&mut self, op: &str) -> bool {
        if let Tok::Op(o) = self.peek() {
            if o == op {
                self.pos += 1;
                return true;
            }
        }
        false
    }
    fn expect_op(&mut self, op: &str) -> Result<(), String> {
        if self.accept_op(op) {
            Ok(())
        } else {
            Err(format!("语法错误：期望 {op}，实际得到 {:?}", self.peek()))
        }
    }

    fn parse(&mut self) -> Result<Node, String> {
        let node = self.parse_or()?;
        if !matches!(self.peek(), Tok::Eof) {
            return Err(format!("表达式尾部存在多余内容: {:?}", self.peek()));
        }
        Ok(node)
    }

    fn parse_or(&mut self) -> Result<Node, String> {
        let mut left = self.parse_and()?;
        while self.accept_op("||") {
            let right = self.parse_and()?;
            left = Node::Bin("||".into(), Box::new(left), Box::new(right));
        }
        Ok(left)
    }
    fn parse_and(&mut self) -> Result<Node, String> {
        let mut left = self.parse_not()?;
        while self.accept_op("&&") {
            let right = self.parse_not()?;
            left = Node::Bin("&&".into(), Box::new(left), Box::new(right));
        }
        Ok(left)
    }
    fn parse_not(&mut self) -> Result<Node, String> {
        if self.accept_op("!") {
            let inner = self.parse_not()?;
            return Ok(Node::Not(Box::new(inner)));
        }
        self.parse_cmp()
    }
    fn parse_cmp(&mut self) -> Result<Node, String> {
        let mut left = self.parse_add()?;
        loop {
            let op = match self.peek() {
                Tok::Op(o) if ["==", "!=", ">", "<", ">=", "<="].contains(&o.as_str()) => o.clone(),
                _ => break,
            };
            self.pos += 1;
            let right = self.parse_add()?;
            left = Node::Bin(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }
    fn parse_add(&mut self) -> Result<Node, String> {
        let mut left = self.parse_mul()?;
        loop {
            let op = match self.peek() {
                Tok::Op(o) if ["+", "-"].contains(&o.as_str()) => o.clone(),
                _ => break,
            };
            self.pos += 1;
            let right = self.parse_mul()?;
            left = Node::Bin(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }
    fn parse_mul(&mut self) -> Result<Node, String> {
        let mut left = self.parse_unary()?;
        loop {
            let op = match self.peek() {
                Tok::Op(o) if ["*", "/", "%"].contains(&o.as_str()) => o.clone(),
                _ => break,
            };
            self.pos += 1;
            let right = self.parse_unary()?;
            left = Node::Bin(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }
    fn parse_unary(&mut self) -> Result<Node, String> {
        if self.accept_op("-") {
            let inner = self.parse_unary()?;
            return Ok(Node::Neg(Box::new(inner)));
        }
        if self.accept_op("+") {
            return self.parse_unary();
        }
        self.parse_primary()
    }
    fn parse_primary(&mut self) -> Result<Node, String> {
        match self.next() {
            Tok::Num(n) => Ok(Node::Num(n)),
            Tok::Str(s) => Ok(Node::Str(s)),
            Tok::Op(o) if o == "(" => {
                let node = self.parse_or()?;
                self.expect_op(")")?;
                Ok(node)
            }
            Tok::Op(o) if o == "[" => {
                let mut items = Vec::new();
                if !self.accept_op("]") {
                    loop {
                        items.push(self.parse_or()?);
                        if self.accept_op(",") {
                            continue;
                        }
                        self.expect_op("]")?;
                        break;
                    }
                }
                Ok(Node::Arr(items))
            }
            Tok::Ident(name) => {
                if self.accept_op("(") {
                    let mut args = Vec::new();
                    if !self.accept_op(")") {
                        loop {
                            args.push(self.parse_or()?);
                            if self.accept_op(",") {
                                continue;
                            }
                            self.expect_op(")")?;
                            break;
                        }
                    }
                    Ok(Node::Call(name, args))
                } else {
                    Ok(Node::Var(name))
                }
            }
            other => Err(format!("语法错误：意外的符号 {other:?}")),
        }
    }
}

thread_local! {
    static CACHE: std::cell::RefCell<HashMap<String, std::rc::Rc<Node>>> =
        std::cell::RefCell::new(HashMap::new());
}

fn compile(expr: &str) -> Result<std::rc::Rc<Node>, String> {
    if let Some(node) = CACHE.with(|c| c.borrow().get(expr).cloned()) {
        return Ok(node);
    }
    let mut p = Parser { toks: tokenize(expr)?, pos: 0 };
    let node = std::rc::Rc::new(p.parse()?);
    CACHE.with(|c| {
        let mut cache = c.borrow_mut();
        if cache.len() > 512 {
            cache.clear();
        }
        cache.insert(expr.to_string(), node.clone());
    });
    Ok(node)
}

// ---------- 求值 ----------

static MISSING: Value = Value::Null;

fn eval(node: &Node, ctx: &Context) -> Result<Value, String> {
    match node {
        Node::Num(n) => Ok(Value::Num(*n)),
        Node::Str(s) => Ok(Value::Str(s.clone())),
        Node::Var(name) => Ok(ctx.get(name).cloned().unwrap_or_else(|| MISSING.clone())),
        Node::Arr(items) => {
            let mut out = Vec::new();
            for i in items {
                out.push(eval(i, ctx)?);
            }
            Ok(Value::List(out))
        }
        Node::Neg(inner) => {
            let v = eval(inner, ctx)?;
            Ok(Value::Num(-v.num().unwrap_or(0.0)))
        }
        Node::Not(inner) => {
            let v = eval(inner, ctx)?;
            Ok(Value::Bool(!v.truthy()))
        }
        Node::Bin(op, l, r) => match op.as_str() {
            "&&" => {
                let lv = eval(l, ctx)?;
                if !lv.truthy() {
                    return Ok(Value::Bool(false));
                }
                Ok(Value::Bool(eval(r, ctx)?.truthy()))
            }
            "||" => {
                let lv = eval(l, ctx)?;
                if lv.truthy() {
                    return Ok(Value::Bool(true));
                }
                Ok(Value::Bool(eval(r, ctx)?.truthy()))
            }
            "+" | "-" | "*" | "/" | "%" => {
                let lv = eval(l, ctx)?;
                let rv = eval(r, ctx)?;
                let (a, b) = match (lv.num(), rv.num()) {
                    (Some(a), Some(b)) => (a, b),
                    _ => return Err("算术运算的操作数不是数字".into()),
                };
                let v = match op.as_str() {
                    "+" => a + b,
                    "-" => a - b,
                    "*" => a * b,
                    "/" => {
                        if b == 0.0 {
                            return Err("除数不能为 0".into());
                        }
                        a / b
                    }
                    _ => {
                        if b == 0.0 {
                            return Err("除数不能为 0".into());
                        }
                        a % b
                    }
                };
                Ok(Value::Num(v))
            }
            _ => {
                let lv = eval(l, ctx)?;
                let rv = eval(r, ctx)?;
                let res = compare(op, &lv, &rv)?;
                Ok(Value::Bool(res))
            }
        },
        Node::Call(name, args) => {
            let mut values = Vec::new();
            for a in args {
                values.push(eval(a, ctx)?);
            }
            call(name, &values)
        }
    }
}

fn compare(op: &str, l: &Value, r: &Value) -> Result<bool, String> {
    // 两边都能当数字时按数值比，否则按文本比
    if let (Some(a), Some(b)) = (l.num(), r.num()) {
        return Ok(match op {
            "==" => (a - b).abs() < f64::EPSILON,
            "!=" => (a - b).abs() >= f64::EPSILON,
            ">" => a > b,
            "<" => a < b,
            ">=" => a >= b,
            "<=" => a <= b,
            _ => return Err(format!("不支持的比较运算符: {op}")),
        });
    }
    let (a, b) = (l.text(), r.text());
    Ok(match op {
        "==" => a == b,
        "!=" => a != b,
        ">" => a > b,
        "<" => a < b,
        ">=" => a >= b,
        "<=" => a <= b,
        _ => return Err(format!("不支持的比较运算符: {op}")),
    })
}

fn contains(haystack: &Value, needle: &Value) -> bool {
    match haystack {
        Value::List(items) => items.iter().any(|v| v.text() == needle.text()),
        other => other.text().contains(&needle.text()),
    }
}

fn flatten(values: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    for v in values {
        match v {
            Value::List(items) => out.extend(items.clone()),
            other => out.push(other.clone()),
        }
    }
    out
}

fn arg(values: &[Value], i: usize) -> Value {
    values.get(i).cloned().unwrap_or(Value::Null)
}

fn arg_text(values: &[Value], i: usize) -> String {
    arg(values, i).text()
}

fn arg_num(values: &[Value], i: usize) -> f64 {
    arg(values, i).num().unwrap_or(0.0)
}

fn random_text(alphabet: &str, len: usize) -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64)
        .unwrap_or(12345);
    let mut state = seed ^ 0x9e3779b97f4a7c15;
    let chars: Vec<char> = alphabet.chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for _ in 0..len.min(4096) {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.push(chars[(state as usize) % chars.len()]);
    }
    out
}

fn hex_encode(s: &str) -> String {
    s.as_bytes().iter().map(|b| format!("{b:02x}")).collect()
}

fn hex_decode(s: &str) -> String {
    let cleaned: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    let bytes: Vec<u8> = (0..cleaned.len() / 2)
        .filter_map(|i| u8::from_str_radix(&cleaned[i * 2..i * 2 + 2], 16).ok())
        .collect();
    String::from_utf8_lossy(&bytes).to_string()
}

fn percent_encode(s: &str, unreserved_extra: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        let c = *b as char;
        if c.is_ascii_alphanumeric() || "-_.~".contains(c) || unreserved_extra.contains(c) {
            out.push(c);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

mod hash_impl {
    pub fn digest(algorithm: &str, data: &[u8]) -> String {
        use std::fmt::Write as _;
        let bytes: Vec<u8> = match algorithm {
            "md5" => md5_bytes(data).to_vec(),
            "sha1" => sha1_bytes(data).to_vec(),
            "sha256" => sha256_bytes(data).to_vec(),
            _ => sha512_bytes(data).to_vec(),
        };
        let mut s = String::new();
        for b in bytes {
            let _ = write!(s, "{b:02x}");
        }
        s
    }

    // ---- MD5 ----
    pub fn md5_bytes(input: &[u8]) -> [u8; 16] {
        let (mut a0, mut b0, mut c0, mut d0) = (0x67452301u32, 0xefcdab89, 0x98badcfe, 0x10325476);
        let mut msg = input.to_vec();
        let bit_len = (input.len() as u64) * 8;
        msg.push(0x80);
        while msg.len() % 64 != 56 {
            msg.push(0);
        }
        msg.extend_from_slice(&bit_len.to_le_bytes());

        const S: [u32; 64] = [
            7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20,
            5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
            6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
        ];
        let mut k = [0u32; 64];
        for (i, item) in k.iter_mut().enumerate() {
            *item = ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32;
        }

        for chunk in msg.chunks(64) {
            let mut m = [0u32; 16];
            for (i, slot) in m.iter_mut().enumerate() {
                *slot = u32::from_le_bytes([
                    chunk[i * 4],
                    chunk[i * 4 + 1],
                    chunk[i * 4 + 2],
                    chunk[i * 4 + 3],
                ]);
            }
            let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
            for i in 0..64 {
                let (f, g) = match i {
                    0..=15 => ((b & c) | (!b & d), i),
                    16..=31 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                    32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                    _ => (c ^ (b | !d), (7 * i) % 16),
                };
                let tmp = d;
                d = c;
                c = b;
                let sum = a.wrapping_add(f).wrapping_add(k[i]).wrapping_add(m[g]);
                b = b.wrapping_add(sum.rotate_left(S[i]));
                a = tmp;
            }
            a0 = a0.wrapping_add(a);
            b0 = b0.wrapping_add(b);
            c0 = c0.wrapping_add(c);
            d0 = d0.wrapping_add(d);
        }
        let mut out = [0u8; 16];
        out[0..4].copy_from_slice(&a0.to_le_bytes());
        out[4..8].copy_from_slice(&b0.to_le_bytes());
        out[8..12].copy_from_slice(&c0.to_le_bytes());
        out[12..16].copy_from_slice(&d0.to_le_bytes());
        out
    }

    // ---- SHA-1 ----
    pub fn sha1_bytes(data: &[u8]) -> [u8; 20] {
        let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
        let mut msg = data.to_vec();
        let bit_len = (data.len() as u64) * 8;
        msg.push(0x80);
        while msg.len() % 64 != 56 {
            msg.push(0);
        }
        msg.extend_from_slice(&bit_len.to_be_bytes());
        for chunk in msg.chunks(64) {
            let mut w = [0u32; 80];
            for i in 0..16 {
                w[i] = u32::from_be_bytes([
                    chunk[i * 4],
                    chunk[i * 4 + 1],
                    chunk[i * 4 + 2],
                    chunk[i * 4 + 3],
                ]);
            }
            for i in 16..80 {
                w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
            }
            let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
            for (i, wi) in w.iter().enumerate() {
                let (f, k) = match i {
                    0..=19 => ((b & c) | (!b & d), 0x5A827999u32),
                    20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                    40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                    _ => (b ^ c ^ d, 0xCA62C1D6),
                };
                let temp = a
                    .rotate_left(5)
                    .wrapping_add(f)
                    .wrapping_add(e)
                    .wrapping_add(k)
                    .wrapping_add(*wi);
                e = d;
                d = c;
                c = b.rotate_left(30);
                b = a;
                a = temp;
            }
            h[0] = h[0].wrapping_add(a);
            h[1] = h[1].wrapping_add(b);
            h[2] = h[2].wrapping_add(c);
            h[3] = h[3].wrapping_add(d);
            h[4] = h[4].wrapping_add(e);
        }
        let mut out = [0u8; 20];
        for (i, v) in h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
        }
        out
    }

    // ---- SHA-256 ----
    const K256: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    fn sha256_core(data: &[u8], h: &mut [u32; 8]) {
        let mut msg = data.to_vec();
        let bit_len = (data.len() as u64) * 8;
        msg.push(0x80);
        while msg.len() % 64 != 56 {
            msg.push(0);
        }
        msg.extend_from_slice(&bit_len.to_be_bytes());
        for chunk in msg.chunks(64) {
            let mut w = [0u32; 64];
            for i in 0..16 {
                w[i] = u32::from_be_bytes([
                    chunk[i * 4],
                    chunk[i * 4 + 1],
                    chunk[i * 4 + 2],
                    chunk[i * 4 + 3],
                ]);
            }
            for i in 16..64 {
                let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
                let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
                w[i] = w[i - 16]
                    .wrapping_add(s0)
                    .wrapping_add(w[i - 7])
                    .wrapping_add(s1);
            }
            let mut v = *h;
            for i in 0..64 {
                let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
                let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
                let t1 = v[7]
                    .wrapping_add(s1)
                    .wrapping_add(ch)
                    .wrapping_add(K256[i])
                    .wrapping_add(w[i]);
                let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
                let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
                let t2 = s0.wrapping_add(maj);
                v[7] = v[6];
                v[6] = v[5];
                v[5] = v[4];
                v[4] = v[3].wrapping_add(t1);
                v[3] = v[2];
                v[2] = v[1];
                v[1] = v[0];
                v[0] = t1.wrapping_add(t2);
            }
            for i in 0..8 {
                h[i] = h[i].wrapping_add(v[i]);
            }
        }
    }

    pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
        let mut h: [u32; 8] = [
            0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
            0x5be0cd19,
        ];
        sha256_core(data, &mut h);
        let mut out = [0u8; 32];
        for (i, v) in h.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
        }
        out
    }

    pub fn sha512_bytes(data: &[u8]) -> [u8; 64] {
        const K: [u64; 80] = [
            0x428a2f98d728ae22, 0x7137449123ef65cd, 0xb5c0fbcfec4d3b2f, 0xe9b5dba58189dbbc,
            0x3956c25bf348b538, 0x59f111f1b605d019, 0x923f82a4af194f9b, 0xab1c5ed5da6d8118,
            0xd807aa98a3030242, 0x12835b0145706fbe, 0x243185be4ee4b28c, 0x550c7dc3d5ffb4e2,
            0x72be5d74f27b896f, 0x80deb1fe3b1696b1, 0x9bdc06a725c71235, 0xc19bf174cf692694,
            0xe49b69c19ef14ad2, 0xefbe4786384f25e3, 0x0fc19dc68b8cd5b5, 0x240ca1cc77ac9c65,
            0x2de92c6f592b0275, 0x4a7484aa6ea6e483, 0x5cb0a9dcbd41fbd4, 0x76f988da831153b5,
            0x983e5152ee66dfab, 0xa831c66d2db43210, 0xb00327c898fb213f, 0xbf597fc7beef0ee4,
            0xc6e00bf33da88fc2, 0xd5a79147930aa725, 0x06ca6351e003826f, 0x142929670a0e6e70,
            0x27b70a8546d22ffc, 0x2e1b21385c26c926, 0x4d2c6dfc5ac42aed, 0x53380d139d95b3df,
            0x650a73548baf63de, 0x766a0abb3c77b2a8, 0x81c2c92e47edaee6, 0x92722c851482353b,
            0xa2bfe8a14cf10364, 0xa81a664bbc423001, 0xc24b8b70d0f89791, 0xc76c51a30654be30,
            0xd192e819d6ef5218, 0xd69906245565a910, 0xf40e35855771202a, 0x106aa07032bbd1b8,
            0x19a4c116b8d2d0c8, 0x1e376c085141ab53, 0x2748774cdf8eeb99, 0x34b0bcb5e19b48a8,
            0x391c0cb3c5c95a63, 0x4ed8aa4ae3418acb, 0x5b9cca4f7763e373, 0x682e6ff3d6b2b8a3,
            0x748f82ee5defb2fc, 0x78a5636f43172f60, 0x84c87814a1f0ab72, 0x8cc702081a6439ec,
            0x90befffa23631e28, 0xa4506cebde82bde9, 0xbef9a3f7b2c67915, 0xc67178f2e372532b,
            0xca273eceea26619c, 0xd186b8c721c0c207, 0xeada7dd6cde0eb1e, 0xf57d4f7fee6ed178,
            0x06f067aa72176fba, 0x0a637dc5a2c898a6, 0x113f9804bef90dae, 0x1b710b35131c471b,
            0x28db77f523047d84, 0x32caab7b40c72493, 0x3c9ebe0a15c9bebc, 0x431d67c49c100d4c,
            0x4cc5d4becb3e42b6, 0x597f299cfc657e2a, 0x5fcb6fab3ad6faec, 0x6c44198c4a475817,
        ];
        let mut h: [u64; 8] = [
            0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1,
            0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179,
        ];
        let mut msg = data.to_vec();
        let bit_len = (data.len() as u128) * 8;
        msg.push(0x80);
        while msg.len() % 128 != 112 {
            msg.push(0);
        }
        msg.extend_from_slice(&bit_len.to_be_bytes());
        for chunk in msg.chunks(128) {
            let mut w = [0u64; 80];
            for i in 0..16 {
                let mut b = [0u8; 8];
                b.copy_from_slice(&chunk[i * 8..i * 8 + 8]);
                w[i] = u64::from_be_bytes(b);
            }
            for i in 16..80 {
                let s0 = w[i - 15].rotate_right(1) ^ w[i - 15].rotate_right(8) ^ (w[i - 15] >> 7);
                let s1 = w[i - 2].rotate_right(19) ^ w[i - 2].rotate_right(61) ^ (w[i - 2] >> 6);
                w[i] = w[i - 16]
                    .wrapping_add(s0)
                    .wrapping_add(w[i - 7])
                    .wrapping_add(s1);
            }
            let mut v = h;
            for i in 0..80 {
                let s1 = v[4].rotate_right(14) ^ v[4].rotate_right(18) ^ v[4].rotate_right(41);
                let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
                let t1 = v[7]
                    .wrapping_add(s1)
                    .wrapping_add(ch)
                    .wrapping_add(K[i])
                    .wrapping_add(w[i]);
                let s0 = v[0].rotate_right(28) ^ v[0].rotate_right(34) ^ v[0].rotate_right(39);
                let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
                let t2 = s0.wrapping_add(maj);
                v[7] = v[6];
                v[6] = v[5];
                v[5] = v[4];
                v[4] = v[3].wrapping_add(t1);
                v[3] = v[2];
                v[2] = v[1];
                v[1] = v[0];
                v[0] = t1.wrapping_add(t2);
            }
            for i in 0..8 {
                h[i] = h[i].wrapping_add(v[i]);
            }
        }
        let mut out = [0u8; 64];
        for (i, v) in h.iter().enumerate() {
            out[i * 8..i * 8 + 8].copy_from_slice(&v.to_be_bytes());
        }
        out
    }
}

const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_encode(data: &[u8]) -> String {
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

fn b64_decode(s: &str) -> String {
    let cleaned: Vec<u8> = s.bytes().filter(|b| *b != b'=' && !b.is_ascii_whitespace()).collect();
    let mut out: Vec<u8> = Vec::new();
    let mut buf: u32 = 0;
    let mut bits = 0;
    for c in cleaned {
        let idx = match B64.iter().position(|x| *x == c) {
            Some(i) => i as u32,
            None => continue,
        };
        buf = (buf << 6) | idx;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn b64url_encode(data: &[u8]) -> String {
    b64_encode(data).replace('+', "-").replace('/', "_").trim_end_matches('=').to_string()
}

fn b64url_decode(s: &str) -> String {
    b64_decode(&s.replace('-', "+").replace('_', "/"))
}

fn call(name: &str, a: &[Value]) -> Result<Value, String> {
    let v = match name.to_lowercase().as_str() {
        // 比较
        "eq" => Value::Bool(compare("==", &arg(a, 0), &arg(a, 1))?),
        "ne" => Value::Bool(compare("!=", &arg(a, 0), &arg(a, 1))?),
        "gt" => Value::Bool(compare(">", &arg(a, 0), &arg(a, 1))?),
        "lt" => Value::Bool(compare("<", &arg(a, 0), &arg(a, 1))?),
        "gte" => Value::Bool(compare(">=", &arg(a, 0), &arg(a, 1))?),
        "lte" => Value::Bool(compare("<=", &arg(a, 0), &arg(a, 1))?),
        "equals_any" => {
            let needle = arg(a, 0).text();
            Value::Bool(arg(a, 1).list().iter().any(|v| v.text() == needle))
        }
        // 字符串
        "contains" => Value::Bool(contains(&arg(a, 0), &arg(a, 1))),
        "contains_all" => {
            let needle = arg(a, 0);
            Value::Bool(arg(a, 1).list().iter().all(|x| contains(&needle, x)))
        }
        "contains_any" => {
            let needle = arg(a, 0);
            Value::Bool(arg(a, 1).list().iter().any(|x| contains(&needle, x)))
        }
        "starts_with" => Value::Bool(arg_text(a, 0).starts_with(&arg_text(a, 1))),
        "ends_with" => Value::Bool(arg_text(a, 0).ends_with(&arg_text(a, 1))),
        "len" | "length" => Value::Num(arg_text(a, 0).chars().count() as f64),
        "count" => Value::Num(arg_text(a, 0).matches(&arg_text(a, 1)).count() as f64),
        "index_of" => {
            let hay = arg_text(a, 0);
            let needle = arg_text(a, 1);
            Value::Num(hay.find(&needle).map(|i| i as f64).unwrap_or(-1.0))
        }
        "to_lower" | "tolower" => Value::Str(arg_text(a, 0).to_lowercase()),
        "to_upper" | "toupper" => Value::Str(arg_text(a, 0).to_uppercase()),
        "trim" | "trim_space" => Value::Str(arg_text(a, 0).trim().to_string()),
        "trim_left" => Value::Str(arg_text(a, 0).trim_start().to_string()),
        "trim_right" => Value::Str(arg_text(a, 0).trim_end().to_string()),
        "reverse" => Value::Str(arg_text(a, 0).chars().rev().collect()),
        "to_string" => Value::Str(arg_text(a, 0)),
        "to_number" => Value::Num(arg_num(a, 0)),
        "is_empty" => Value::Bool(arg_text(a, 0).is_empty()),
        "concat" => Value::Str(a.iter().map(|v| v.text()).collect::<Vec<_>>().join("")),
        "substr" => {
            let s: Vec<char> = arg_text(a, 0).chars().collect();
            let mut start = arg_num(a, 1) as isize;
            let mut end = a.get(2).map(|v| v.num().unwrap_or(s.len() as f64)).unwrap_or(s.len() as f64) as isize;
            if start < 0 {
                start = 0;
            }
            if end > s.len() as isize {
                end = s.len() as isize;
            }
            if end < start {
                end = start;
            }
            Value::Str(s[start as usize..end as usize].iter().collect())
        }
        "split" => {
            let sep = arg_text(a, 1);
            let sep = if sep.is_empty() { " " } else { &sep };
            Value::List(
                arg_text(a, 0)
                    .split(sep)
                    .map(|s| Value::Str(s.to_string()))
                    .collect(),
            )
        }
        "replace" => Value::Str(arg_text(a, 0).replace(&arg_text(a, 1), &arg_text(a, 2))),
        "regex" => Value::Bool(match regex::Regex::new(&arg_text(a, 0)) {
            Ok(re) => re.is_match(&arg_text(a, 1)),
            Err(_) => false,
        }),
        "replace_regex" => {
            let out = match regex::Regex::new(&arg_text(a, 1)) {
                Ok(re) => re.replace_all(&arg_text(a, 0), arg_text(a, 2).as_str()).to_string(),
                Err(_) => arg_text(a, 0),
            };
            Value::Str(out)
        }
        // 集合
        "any" => Value::Bool(flatten(a).iter().any(|v| v.truthy())),
        "all" => Value::Bool(flatten(a).iter().all(|v| v.truthy())),
        // 编码
        "md5" => Value::Str(hash_impl::digest("md5", arg_text(a, 0).as_bytes())),
        "sha1" => Value::Str(hash_impl::digest("sha1", arg_text(a, 0).as_bytes())),
        "sha256" => Value::Str(hash_impl::digest("sha256", arg_text(a, 0).as_bytes())),
        "sha512" => Value::Str(hash_impl::digest("sha512", arg_text(a, 0).as_bytes())),
        "base64" | "base64_encode" => Value::Str(b64_encode(arg_text(a, 0).as_bytes())),
        "base64_decode" => Value::Str(b64_decode(&arg_text(a, 0))),
        "base64url" | "base64url_encode" => Value::Str(b64url_encode(arg_text(a, 0).as_bytes())),
        "base64url_decode" => Value::Str(b64url_decode(&arg_text(a, 0))),
        "hex_encode" => Value::Str(hex_encode(&arg_text(a, 0))),
        "hex_decode" => Value::Str(hex_decode(&arg_text(a, 0))),
        "url_encode" => Value::Str(percent_encode(&arg_text(a, 0), "")),
        "url_decode" => Value::Str(percent_decode(&arg_text(a, 0))),
        // 随机 / 时间
        "rand_base" | "rand_text_alphanumeric" => Value::Str(random_text(
            "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789",
            a.first().map(|v| v.num().unwrap_or(8.0)).unwrap_or(8.0) as usize,
        )),
        "rand_text_alpha" => Value::Str(random_text(
            "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ",
            a.first().map(|v| v.num().unwrap_or(8.0)).unwrap_or(8.0) as usize,
        )),
        "rand_text_numeric" => Value::Str(random_text(
            "0123456789",
            a.first().map(|v| v.num().unwrap_or(8.0)).unwrap_or(8.0) as usize,
        )),
        "rand_int" => {
            let lo = a.first().map(|v| v.num().unwrap_or(0.0)).unwrap_or(0.0) as i64;
            let hi = a.get(1).map(|v| v.num().unwrap_or(100.0)).unwrap_or(100.0) as i64;
            let span = (hi - lo).max(1);
            let seed = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos() as i64)
                .unwrap_or(7);
            Value::Num((lo + seed.rem_euclid(span)) as f64)
        }
        "unix_time" => Value::Num(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as f64)
                .unwrap_or(0.0),
        ),
        "date_time" => {
            let fmt = arg_text(a, 0);
            let fmt = if fmt.is_empty() { "%Y-%m-%d %H:%M:%S".to_string() } else { go_time_to_strftime(&fmt) };
            Value::Str(chrono::Local::now().format(&fmt).to_string())
        }
        "print_debug" => Value::Str(a.iter().map(|v| v.text()).collect::<Vec<_>>().join("")),
        other => return Err(format!("未知函数: {other}")),
    };
    Ok(v)
}

/// Go 风格时间格式 → chrono 格式（覆盖常见占位符）。
fn go_time_to_strftime(fmt: &str) -> String {
    // 先整体替换长串，避免 "05" 被 "5" 抢先替换
    let mut out = fmt.to_string();
    for (go, chrono_fmt) in [
        ("2006", "%Y"),
        ("01", "%m"),
        ("02", "%d"),
        ("15", "%H"),
        ("04", "%M"),
        ("05", "%S"),
        ("Jan", "%b"),
        ("Mon", "%a"),
        ("MST", "%Z"),
        ("-0700", "%z"),
    ] {
        out = out.replace(go, chrono_fmt);
    }
    out
}

// ---------- 对外接口 ----------

/// 求值一条 DSL 表达式，容错版本：出错返回 false。
pub fn evaluate(expression: &str, ctx: &Context) -> bool {
    evaluate_safe(expression, ctx).map(|v| v.truthy()).unwrap_or(false)
}

pub fn evaluate_safe(expression: &str, ctx: &Context) -> Result<Value, String> {
    let node = compile(expression)?;
    eval(&node, ctx)
}

/// 把 `{{表达式}}` 替换为求值结果。
pub fn render(text: &str, ctx: &Context) -> String {
    if !text.contains("{{") {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let bytes: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == '{' && i + 1 < bytes.len() && bytes[i + 1] == '{' {
            // 找配对的 }}
            let mut j = i + 2;
            let mut depth = 1;
            while j + 1 < bytes.len() {
                if bytes[j] == '{' && bytes[j + 1] == '{' {
                    depth += 1;
                    j += 2;
                    continue;
                }
                if bytes[j] == '}' && bytes[j + 1] == '}' {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    j += 2;
                    continue;
                }
                j += 1;
            }
            if j + 1 >= bytes.len() {
                out.extend(&bytes[i..]);
                break;
            }
            let expr: String = bytes[i + 2..j].iter().collect();
            let expr = expr.trim();
            // 先按变量名精确查表：像 interactsh-url 这种带连字符的名字
            // 不是合法标识符，走表达式求值会被拆成减法。
            if !expr.is_empty()
                && expr
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
            {
                if let Some(v) = ctx.get(expr) {
                    out.push_str(&v.text());
                    i = j + 2;
                    continue;
                }
            }
            match evaluate_safe(expr, ctx) {
                Ok(v) => out.push_str(&v.text()),
                Err(_) => out.push_str(&format!("{{{{{expr}}}}}")),
            }
            i = j + 2;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

/// 递归渲染嵌套结构。
#[allow(dead_code)]
pub fn render_value(value: &Value, ctx: &Context) -> Value {
    match value {
        Value::Str(s) => Value::Str(render(s, ctx)),
        Value::List(items) => Value::List(items.iter().map(|v| render_value(v, ctx)).collect()),
        other => other.clone(),
    }
}

/// 列出文本中引用到的 `{{...}}` 表达式。
#[allow(dead_code)]
pub fn find_variables(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        if let Some(end) = after.find("}}") {
            let expr = after[..end].trim().to_string();
            if !expr.is_empty() {
                out.push(expr);
            }
            rest = &after[end + 2..];
        } else {
            break;
        }
    }
    out
}

/// 全局互斥量只用于让编译器确认 Context 可跨线程传递（引擎里每线程独立构造）。
static _CTX_GUARD: Mutex<()> = Mutex::new(());
