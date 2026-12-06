//! نظام تسجيل الطلبات / Orders registration system.
//!
//! * No external crates: only the Rust standard library.
//! * Starts a small web server (the "phone interface" is a browser page) and
//!   opens it on this computer. Phones on the same Wi-Fi open the printed address.
//! * Data (accounts, sessions, orders) is stored in the ./data folder.

use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The whole web interface is compiled into the program.
const INDEX_HTML: &str = include_str!("../web/index.html");
const MAX_BODY: usize = 256 * 1024;

// ───────────────────────── SHA-256 (for password hashing) ─────────────────────────

const K256: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let mut msg: Vec<u8> = data.to_vec();
    let bit_len: u64 = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut a = h[0];
        let mut b = h[1];
        let mut c = h[2];
        let mut d = h[3];
        let mut e = h[4];
        let mut f = h[5];
        let mut g = h[6];
        let mut hh = h[7];
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K256[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = [0u8; 32];
    for i in 0..8 {
        out[4 * i..4 * i + 4].copy_from_slice(&h[i].to_be_bytes());
    }
    out
}

fn to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

/// Random hex string. Uses the OS-seeded RandomState plus the clock.
fn random_hex(len_bytes: usize) -> String {
    let mut seed: Vec<u8> = Vec::new();
    for i in 0..4u32 {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u32(i);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        hasher.write_u128(nanos);
        seed.extend_from_slice(&hasher.finish().to_le_bytes());
    }
    let digest = sha256(&seed);
    let n = if len_bytes > 32 { 32 } else { len_bytes };
    to_hex(&digest[..n])
}

/// Salted, iterated SHA-256. The password itself is never stored.
fn hash_password(salt: &str, password: &str) -> String {
    let mut cur = sha256(format!("{}:{}", salt, password).as_bytes());
    for _ in 0..20000 {
        let mut buf: Vec<u8> = Vec::with_capacity(32 + salt.len());
        buf.extend_from_slice(&cur);
        buf.extend_from_slice(salt.as_bytes());
        cur = sha256(&buf);
    }
    to_hex(&cur)
}

fn safe_eq(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    let mut diff: u8 = 0;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

// ───────────────────────── text escaping ─────────────────────────

/// Escape for the tab-separated storage files.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out
}

fn unesc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Quote a string as JSON.
fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ───────────────────────── tiny JSON reader (flat objects) ─────────────────────────

#[derive(Clone, Debug)]
enum Jv {
    Str(String),
    Num(f64),
    Bool(bool),
    Null,
}

struct Parser {
    c: Vec<char>,
    i: usize,
}

impl Parser {
    fn ws(&mut self) {
        while self.i < self.c.len() && self.c[self.i].is_whitespace() {
            self.i += 1;
        }
    }

    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }

    fn hex4(&mut self) -> Option<u32> {
        let mut v: u32 = 0;
        for _ in 0..4 {
            let d = self.peek()?.to_digit(16)?;
            self.i += 1;
            v = v * 16 + d;
        }
        Some(v)
    }

    fn string(&mut self) -> Option<String> {
        if self.peek()? != '"' {
            return None;
        }
        self.i += 1;
        let mut out = String::new();
        loop {
            let ch = self.peek()?;
            self.i += 1;
            if ch == '"' {
                return Some(out);
            }
            if ch != '\\' {
                out.push(ch);
                continue;
            }
            let e = self.peek()?;
            self.i += 1;
            match e {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                'u' => {
                    let mut cp = self.hex4()?;
                    if cp >= 0xD800 && cp < 0xDC00 {
                        if self.peek()? == '\\' && self.c.get(self.i + 1) == Some(&'u') {
                            self.i += 2;
                            let lo = self.hex4()?;
                            if lo < 0xDC00 || lo > 0xDFFF {
                                return None;
                            }
                            cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                        } else {
                            return None;
                        }
                    }
                    out.push(char::from_u32(cp)?);
                }
                _ => return None,
            }
        }
    }

    fn lit(&mut self, word: &str, v: Jv) -> Option<Jv> {
        let n = word.chars().count();
        let got: String = self.c.get(self.i..self.i + n)?.iter().collect();
        if got == word {
            self.i += n;
            Some(v)
        } else {
            None
        }
    }

    fn value(&mut self) -> Option<Jv> {
        match self.peek()? {
            '"' => {
                let s = self.string()?;
                Some(Jv::Str(s))
            }
            't' => self.lit("true", Jv::Bool(true)),
            'f' => self.lit("false", Jv::Bool(false)),
            'n' => self.lit("null", Jv::Null),
            _ => {
                let start = self.i;
                while self.i < self.c.len()
                    && (self.c[self.i].is_ascii_digit() || "+-.eE".contains(self.c[self.i]))
                {
                    self.i += 1;
                }
                let s: String = self.c[start..self.i].iter().collect();
                let n = s.parse::<f64>().ok()?;
                Some(Jv::Num(n))
            }
        }
    }
}

fn parse_object(text: &str) -> Option<HashMap<String, Jv>> {
    let mut p = Parser { c: text.chars().collect(), i: 0 };
    let mut map: HashMap<String, Jv> = HashMap::new();
    p.ws();
    if p.peek()? != '{' {
        return None;
    }
    p.i += 1;
    p.ws();
    if p.peek()? == '}' {
        return Some(map);
    }
    loop {
        p.ws();
        let key = p.string()?;
        p.ws();
        if p.peek()? != ':' {
            return None;
        }
        p.i += 1;
        p.ws();
        let val = p.value()?;
        map.insert(key, val);
        p.ws();
        match p.peek()? {
            ',' => {
                p.i += 1;
            }
            '}' => return Some(map),
            _ => return None,
        }
    }
}

fn get_str(m: &HashMap<String, Jv>, k: &str) -> String {
    match m.get(k) {
        Some(Jv::Str(s)) => s.trim().to_string(),
        _ => String::new(),
    }
}

fn get_int(m: &HashMap<String, Jv>, k: &str) -> Option<i64> {
    match m.get(k) {
        Some(Jv::Num(n)) => {
            if n.is_finite() && n.fract() == 0.0 && n.abs() < 1e12 {
                Some(*n as i64)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn get_bool(m: &HashMap<String, Jv>, k: &str) -> bool {
    matches!(m.get(k), Some(Jv::Bool(true)))
}

// ───────────────────────── data model ─────────────────────────

#[derive(Clone)]
struct User {
    name: String,
    salt: String,
    hash: String,
}

#[derive(Clone)]
struct Order {
    id: u64,
    name: String,
    phone: String,
    item: String,
    qty: i64,
    address: String,
    delivery: String, // "delivery" | "pickup"
    price: i64,
    fee: i64,
    paid: i64,
    created_at: String, // "YYYY-MM-DD HH:MM" (24h)
    due_at: String,     // "YYYY-MM-DD HH:MM" (24h)
    done: bool,
}

impl Order {
    fn to_json(&self) -> String {
        format!(
            "{{\"id\":{},\"name\":{},\"phone\":{},\"item\":{},\"qty\":{},\"address\":{},\"delivery\":{},\"price\":{},\"fee\":{},\"paid\":{},\"created_at\":{},\"due_at\":{},\"done\":{}}}",
            self.id,
            json_str(&self.name),
            json_str(&self.phone),
            json_str(&self.item),
            self.qty,
            json_str(&self.address),
            json_str(&self.delivery),
            self.price,
            self.fee,
            self.paid,
            json_str(&self.created_at),
            json_str(&self.due_at),
            if self.done { "true" } else { "false" }
        )
    }

    fn to_line(&self) -> String {
        let parts: Vec<String> = vec![
            self.id.to_string(),
            esc(&self.name),
            esc(&self.phone),
            esc(&self.item),
            self.qty.to_string(),
            esc(&self.address),
            esc(&self.delivery),
            self.price.to_string(),
            self.fee.to_string(),
            self.paid.to_string(),
            esc(&self.created_at),
            esc(&self.due_at),
            if self.done { "1".to_string() } else { "0".to_string() },
        ];
        parts.join("\t")
    }

    fn from_line(line: &str) -> Option<Order> {
        let p: Vec<&str> = line.split('\t').collect();
        if p.len() != 13 {
            return None;
        }
        Some(Order {
            id: p[0].parse().ok()?,
            name: unesc(p[1]),
            phone: unesc(p[2]),
            item: unesc(p[3]),
            qty: p[4].parse().ok()?,
            address: unesc(p[5]),
            delivery: unesc(p[6]),
            price: p[7].parse().ok()?,
            fee: p[8].parse().ok()?,
            paid: p[9].parse().ok()?,
            created_at: unesc(p[10]),
            due_at: unesc(p[11]),
            done: p[12] == "1",
        })
    }
}

fn valid_dt(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 16 {
        return false;
    }
    for (i, ch) in b.iter().enumerate() {
        let ok = match i {
            4 | 7 => *ch == b'-',
            10 => *ch == b' ',
            13 => *ch == b':',
            _ => ch.is_ascii_digit(),
        };
        if !ok {
            return false;
        }
    }
    let num = |a: usize, z: usize| -> u32 { s[a..z].parse::<u32>().unwrap_or(99) };
    let mo = num(5, 7);
    let d = num(8, 10);
    let h = num(11, 13);
    let mi = num(14, 16);
    mo >= 1 && mo <= 12 && d >= 1 && d <= 31 && h <= 23 && mi <= 59
}

/// Validate the JSON sent by the browser and build an Order.
fn order_from_json(m: &HashMap<String, Jv>, id: u64) -> Result<Order, String> {
    let name = get_str(m, "name");
    let phone = get_str(m, "phone");
    let item = get_str(m, "item");
    let address = get_str(m, "address");
    let delivery = get_str(m, "delivery");
    let created_at = get_str(m, "created_at");
    let due_at = get_str(m, "due_at");

    if name.is_empty() {
        return Err("اسم العميل مطلوب".to_string());
    }
    if name.chars().count() > 100 {
        return Err("الاسم طويل جداً".to_string());
    }
    let digits = phone.chars().filter(|c| c.is_ascii_digit()).count();
    if digits < 10 || digits > 15 || phone.chars().count() > 20 {
        return Err("رقم الهاتف غير صحيح".to_string());
    }
    if item.is_empty() {
        return Err("تفاصيل الطلب مطلوبة".to_string());
    }
    if item.chars().count() > 2000 || address.chars().count() > 1000 {
        return Err("النص طويل جداً".to_string());
    }
    if delivery != "delivery" && delivery != "pickup" {
        return Err("طريقة الاستلام غير صحيحة".to_string());
    }
    if delivery == "delivery" && address.is_empty() {
        return Err("العنوان مطلوب عند التوصيل".to_string());
    }
    let qty = get_int(m, "qty").ok_or("العدد غير صحيح")?;
    if qty < 1 || qty > 1_000_000 {
        return Err("العدد غير صحيح".to_string());
    }
    let price = get_int(m, "price").ok_or("سعر الطلب غير صحيح")?;
    let paid = get_int(m, "paid").ok_or("المبلغ الواصل غير صحيح")?;
    let mut fee = get_int(m, "fee").ok_or("أجور التوصيل غير صحيحة")?;
    let limit: i64 = 100_000_000_000;
    if price < 0 || paid < 0 || fee < 0 || price > limit || paid > limit || fee > limit {
        return Err("المبلغ غير صحيح".to_string());
    }
    if delivery == "pickup" {
        fee = 0;
    }
    if !valid_dt(&created_at) || !valid_dt(&due_at) {
        return Err("التاريخ أو الوقت غير صحيح".to_string());
    }
    Ok(Order {
        id,
        name,
        phone,
        item,
        qty,
        address,
        delivery,
        price,
        fee,
        paid,
        created_at,
        due_at,
        done: get_bool(m, "done"),
    })
}

// ───────────────────────── persistent state ─────────────────────────

struct State {
    dir: PathBuf,
    users: Vec<User>,
    sessions: HashMap<String, String>, // token -> username
    orders: Vec<Order>,
    next_id: u64,
}

fn write_atomic(path: &Path, text: &str) {
    let tmp = path.with_extension("tmp");
    if fs::write(&tmp, text).is_ok() {
        let _ = fs::rename(&tmp, path);
    }
}

impl State {
    fn load(dir: PathBuf) -> State {
        let _ = fs::create_dir_all(&dir);

        let mut users: Vec<User> = Vec::new();
        if let Ok(text) = fs::read_to_string(dir.join("users.tsv")) {
            for line in text.lines() {
                let p: Vec<&str> = line.split('\t').collect();
                if p.len() == 3 {
                    users.push(User {
                        name: unesc(p[0]),
                        salt: p[1].to_string(),
                        hash: p[2].to_string(),
                    });
                }
            }
        }

        let mut sessions: HashMap<String, String> = HashMap::new();
        if let Ok(text) = fs::read_to_string(dir.join("sessions.tsv")) {
            for line in text.lines() {
                let p: Vec<&str> = line.split('\t').collect();
                if p.len() == 2 {
                    let uname = unesc(p[1]);
                    if users.iter().any(|u| u.name == uname) {
                        sessions.insert(p[0].to_string(), uname);
                    }
                }
            }
        }

        let mut orders: Vec<Order> = Vec::new();
        if let Ok(text) = fs::read_to_string(dir.join("orders.tsv")) {
            for line in text.lines() {
                if let Some(o) = Order::from_line(line) {
                    orders.push(o);
                }
            }
        }
        let next_id = orders.iter().map(|o| o.id).max().unwrap_or(0) + 1;

        State { dir, users, sessions, orders, next_id }
    }

    fn save_users(&self) {
        let mut text = String::new();
        for u in &self.users {
            text.push_str(&format!("{}\t{}\t{}\n", esc(&u.name), u.salt, u.hash));
        }
        write_atomic(&self.dir.join("users.tsv"), &text);
    }

    fn save_sessions(&self) {
        let mut text = String::new();
        for (t, u) in &self.sessions {
            text.push_str(&format!("{}\t{}\n", t, esc(u)));
        }
        write_atomic(&self.dir.join("sessions.tsv"), &text);
    }

    fn save_orders(&self) {
        let mut text = String::new();
        for o in &self.orders {
            text.push_str(&o.to_line());
            text.push('\n');
        }
        write_atomic(&self.dir.join("orders.tsv"), &text);
    }

    fn new_session(&mut self, username: &str) -> String {
        if self.sessions.len() >= 50 {
            self.sessions.clear();
        }
        let token = random_hex(24);
        self.sessions.insert(token.clone(), username.to_string());
        self.save_sessions();
        token
    }
}

type Shared = Arc<Mutex<State>>;

fn lock(s: &Shared) -> MutexGuard<'_, State> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

// ───────────────────────── HTTP ─────────────────────────

struct Request {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn find_sub(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn read_request(stream: &mut TcpStream) -> Option<Request> {
    let mut buf: Vec<u8> = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        if let Some(pos) = find_sub(&buf, b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > 16 * 1024 {
            return None;
        }
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
    };

    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let path = target.split('?').next().unwrap_or("/").to_string();

    let mut headers: HashMap<String, String> = HashMap::new();
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            headers.insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }

    let len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if len > MAX_BODY {
        return None;
    }
    let mut body: Vec<u8> = buf[header_end + 4..].to_vec();
    while body.len() < len {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(len);

    Some(Request { method, path, headers, body })
}

fn respond(stream: &mut TcpStream, status: u16, ctype: &str, body: &[u8]) {
    let text = match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        status,
        text,
        ctype,
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn respond_json(stream: &mut TcpStream, status: u16, json: &str) {
    respond(stream, status, "application/json; charset=utf-8", json.as_bytes());
}

fn err_json(stream: &mut TcpStream, status: u16, msg: &str) {
    let body = format!("{{\"error\":{}}}", json_str(msg));
    respond_json(stream, status, &body);
}

fn session_json(token: &str, username: &str) -> String {
    format!("{{\"token\":{},\"username\":{}}}", json_str(token), json_str(username))
}

type Failure = (u16, String);

fn do_setup(state: &Shared, username: &str, password: &str) -> Result<String, Failure> {
    let mut st = lock(state);
    if !st.users.is_empty() {
        return Err((403, "الحساب موجود مسبقاً".to_string()));
    }
    let ulen = username.chars().count();
    if ulen < 2 || ulen > 32 {
        return Err((400, "الرمز يجب أن يكون بين 2 و 32 حرفاً".to_string()));
    }
    if password.chars().count() < 4 {
        return Err((400, "كلمة المرور قصيرة (4 أحرف على الأقل)".to_string()));
    }
    let salt = random_hex(16);
    let hash = hash_password(&salt, password);
    st.users.push(User { name: username.to_string(), salt, hash });
    st.save_users();
    let token = st.new_session(username);
    Ok(session_json(&token, username))
}

fn do_login(state: &Shared, username: &str, password: &str) -> Result<String, Failure> {
    let user: Option<User> = {
        let st = lock(state);
        st.users.iter().find(|u| u.name == username).cloned()
    };
    let ok = match &user {
        Some(u) => safe_eq(&hash_password(&u.salt, password), &u.hash),
        None => {
            let _ = hash_password("00", password);
            false
        }
    };
    if !ok {
        thread::sleep(Duration::from_millis(600));
        return Err((401, "الرمز أو كلمة المرور غير صحيحة".to_string()));
    }
    let mut st = lock(state);
    let token = st.new_session(username);
    Ok(session_json(&token, username))
}

fn handle(mut stream: TcpStream, state: Shared) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let req = match read_request(&mut stream) {
        Some(r) => r,
        None => return,
    };
    route(&mut stream, &req, &state);
}

fn route(stream: &mut TcpStream, req: &Request, state: &Shared) {
    let method = req.method.as_str();
    let path = req.path.as_str();

    // --- the web page ---
    if method == "GET" && (path == "/" || path == "/index.html") {
        respond(stream, 200, "text/html; charset=utf-8", INDEX_HTML.as_bytes());
        return;
    }
    if method == "GET" && path == "/favicon.ico" {
        respond(stream, 204, "image/x-icon", b"");
        return;
    }
    if !path.starts_with("/api/") {
        err_json(stream, 404, "الصفحة غير موجودة");
        return;
    }

    // --- public API ---
    if method == "GET" && path == "/api/status" {
        let has_user = !lock(state).users.is_empty();
        respond_json(stream, 200, &format!("{{\"has_user\":{}}}", has_user));
        return;
    }
    if method == "POST" && (path == "/api/setup" || path == "/api/login") {
        let body = String::from_utf8_lossy(&req.body).to_string();
        let m = match parse_object(&body) {
            Some(m) => m,
            None => {
                err_json(stream, 400, "طلب غير صالح");
                return;
            }
        };
        let username = get_str(&m, "username");
        let password = match m.get("password") {
            Some(Jv::Str(s)) => s.clone(),
            _ => String::new(),
        };
        let result = if path == "/api/setup" {
            do_setup(state, &username, &password)
        } else {
            do_login(state, &username, &password)
        };
        match result {
            Ok(json) => respond_json(stream, 200, &json),
            Err((code, msg)) => err_json(stream, code, &msg),
        }
        return;
    }

    // --- everything below needs a valid session token ---
    let token = req.headers.get("x-token").cloned().unwrap_or_default();
    let authed = !token.is_empty() && lock(state).sessions.contains_key(&token);
    if !authed {
        err_json(stream, 401, "غير مصرح، سجّل الدخول");
        return;
    }

    if method == "POST" && path == "/api/logout" {
        {
            let mut st = lock(state);
            st.sessions.remove(&token);
            st.save_sessions();
        }
        respond_json(stream, 200, "{\"ok\":true}");
        return;
    }

    if path == "/api/orders" && method == "GET" {
        let json = {
            let st = lock(state);
            let items: Vec<String> = st.orders.iter().map(|o| o.to_json()).collect();
            format!("[{}]", items.join(","))
        };
        respond_json(stream, 200, &json);
        return;
    }

    if path == "/api/orders" && method == "POST" {
        let body = String::from_utf8_lossy(&req.body).to_string();
        let m = match parse_object(&body) {
            Some(m) => m,
            None => {
                err_json(stream, 400, "طلب غير صالح");
                return;
            }
        };
        let mut st = lock(state);
        let id = st.next_id;
        match order_from_json(&m, id) {
            Ok(order) => {
                let json = order.to_json();
                st.next_id += 1;
                st.orders.push(order);
                st.save_orders();
                drop(st);
                respond_json(stream, 201, &json);
            }
            Err(msg) => {
                drop(st);
                err_json(stream, 400, &msg);
            }
        }
        return;
    }

    if let Some(rest) = path.strip_prefix("/api/orders/") {
        let id: u64 = match rest.parse() {
            Ok(v) => v,
            Err(_) => {
                err_json(stream, 404, "الطلب غير موجود");
                return;
            }
        };

        if method == "PUT" {
            let body = String::from_utf8_lossy(&req.body).to_string();
            let m = match parse_object(&body) {
                Some(m) => m,
                None => {
                    err_json(stream, 400, "طلب غير صالح");
                    return;
                }
            };
            let order = match order_from_json(&m, id) {
                Ok(o) => o,
                Err(msg) => {
                    err_json(stream, 400, &msg);
                    return;
                }
            };
            let mut st = lock(state);
            let pos = st.orders.iter().position(|o| o.id == id);
            match pos {
                Some(i) => {
                    let json = order.to_json();
                    st.orders[i] = order;
                    st.save_orders();
                    drop(st);
                    respond_json(stream, 200, &json);
                }
                None => {
                    drop(st);
                    err_json(stream, 404, "الطلب غير موجود");
                }
            }
            return;
        }

        if method == "DELETE" {
            let mut st = lock(state);
            let before = st.orders.len();
            st.orders.retain(|o| o.id != id);
            let removed = st.orders.len() != before;
            if removed {
                st.save_orders();
            }
            drop(st);
            if removed {
                respond_json(stream, 200, "{\"ok\":true}");
            } else {
                err_json(stream, 404, "الطلب غير موجود");
            }
            return;
        }
    }

    err_json(stream, 404, "غير موجود");
}

// ───────────────────────── startup ─────────────────────────

fn local_ip() -> Option<String> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("8.8.8.8:80").ok()?; // no packet is sent, this only picks the network card
    let addr = s.local_addr().ok()?;
    Some(addr.ip().to_string())
}

fn open_browser(url: &str) {
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("cmd").args(["/C", "start", "", url]).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(url).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(url).spawn();
    }
}

fn main() {
    let start_port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8080);
    let data_dir: PathBuf = match std::env::var("ORDERS_DATA") {
        Ok(p) => PathBuf::from(p),
        // default: a "data" folder next to the program file, wherever it is moved to
        Err(_) => std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("data")))
            .unwrap_or_else(|| PathBuf::from("data")),
    };

    let state: Shared = Arc::new(Mutex::new(State::load(data_dir.clone())));

    let mut bound: Option<(TcpListener, u16)> = None;
    for p in start_port..start_port.saturating_add(20) {
        if let Ok(l) = TcpListener::bind(("0.0.0.0", p)) {
            bound = Some((l, p));
            break;
        }
    }
    let (listener, port) = match bound {
        Some(b) => b,
        None => {
            eprintln!("Could not open a network port (tried {} to {}).", start_port, start_port + 19);
            return;
        }
    };

    println!("==============================================");
    println!(" Orders system is running");
    println!(" On this computer : http://localhost:{}", port);
    match local_ip() {
        Some(ip) => println!(" On your phone    : http://{}:{}   (same Wi-Fi)", ip, port),
        None => println!(" On your phone    : connect to Wi-Fi to get a network address"),
    }
    println!(" Data folder      : {}", data_dir.display());
    println!(" Press Ctrl+C to stop.");
    println!("==============================================");

    if std::env::var("NO_BROWSER").is_err() {
        open_browser(&format!("http://localhost:{}", port));
    }

    for conn in listener.incoming() {
        match conn {
            Ok(stream) => {
                let st = Arc::clone(&state);
                thread::spawn(move || handle(stream, st));
            }
            Err(_) => continue,
        }
    }
}
