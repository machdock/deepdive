//! Small JSON reader and writer, enough for the MCP protocol.
use crate::R;

#[derive(Debug, Clone, PartialEq)]
pub enum J { Null, Bool(bool), Num(f64), Str(String), Arr(Vec<J>), Obj(Vec<(String, J)>) }

impl J {
    pub fn get(&self, k: &str) -> Option<&J> {
        match self { J::Obj(o) => o.iter().find(|p| p.0 == k).map(|p| &p.1), _ => None }
    }
    pub fn str(&self) -> Option<&str> { match self { J::Str(s) => Some(s), _ => None } }
    pub fn parse(s: &str) -> R<J> {
        let mut p = P { s: s.as_bytes(), i: 0 };
        let v = p.value(0)?;
        p.ws();
        if p.i == p.s.len() { Ok(v) } else { Err("text after JSON".into()) }
    }
}

pub fn quote(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 32 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o + "\""
}

pub fn b64(d: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(d.len() / 3 * 4 + 4);
    for c in d.chunks(3) {
        let at = |i: usize| *c.get(i).unwrap_or(&0) as u32;
        let n = at(0) << 16 | at(1) << 8 | at(2);
        for i in 0..4 { o.push(if i <= c.len() { T[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' }); }
    }
    o
}

impl std::fmt::Display for J {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            J::Null => write!(f, "null"),
            J::Bool(b) => write!(f, "{b}"),
            J::Num(n) => write!(f, "{n}"),
            J::Str(s) => write!(f, "{}", quote(s)),
            J::Arr(a) => write!(f, "[{}]", a.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",")),
            J::Obj(o) => write!(f, "{{{}}}", o.iter().map(|(k, v)| format!("{}:{v}", quote(k))).collect::<Vec<_>>().join(",")),
        }
    }
}

struct P<'a> { s: &'a [u8], i: usize }
impl P<'_> {
    fn ws(&mut self) { while self.s.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) { self.i += 1 } }
    fn eat(&mut self, t: &str) -> bool {
        let ok = self.s[self.i..].starts_with(t.as_bytes());
        if ok { self.i += t.len() }
        ok
    }
    fn value(&mut self, depth: u32) -> R<J> {
        if depth > 64 { return Err("JSON is nested too deeply".into()) }
        self.ws();
        match self.s.get(self.i) {
            Some(b'"') => self.string().map(J::Str),
            Some(b'[') => {
                self.i += 1;
                let mut a = vec![];
                self.ws();
                if self.eat("]") { return Ok(J::Arr(a)) }
                loop {
                    a.push(self.value(depth + 1)?);
                    self.ws();
                    if self.eat("]") { return Ok(J::Arr(a)) }
                    if !self.eat(",") { return Err("bad JSON array".into()) }
                }
            }
            Some(b'{') => {
                self.i += 1;
                let mut o = vec![];
                self.ws();
                if self.eat("}") { return Ok(J::Obj(o)) }
                loop {
                    self.ws();
                    let k = self.string()?;
                    self.ws();
                    if !self.eat(":") { return Err("bad JSON object".into()) }
                    o.push((k, self.value(depth + 1)?));
                    self.ws();
                    if self.eat("}") { return Ok(J::Obj(o)) }
                    if !self.eat(",") { return Err("bad JSON object".into()) }
                }
            }
            _ if self.eat("true") => Ok(J::Bool(true)),
            _ if self.eat("false") => Ok(J::Bool(false)),
            _ if self.eat("null") => Ok(J::Null),
            _ => {
                let st = self.i;
                while self.s.get(self.i).is_some_and(|c| b"+-.eE0123456789".contains(c)) { self.i += 1 }
                std::str::from_utf8(&self.s[st..self.i]).unwrap_or("").parse().map(J::Num).map_err(|_| "bad JSON value".into())
            }
        }
    }
    fn hex(&mut self) -> R<u16> {
        let h = self.s.get(self.i..self.i + 4).and_then(|h| std::str::from_utf8(h).ok()).ok_or("bad \\u")?;
        self.i += 4;
        u16::from_str_radix(h, 16).map_err(|_| "bad \\u".into())
    }
    fn string(&mut self) -> R<String> {
        if !self.eat("\"") { return Err("JSON string expected".into()) }
        let mut o: Vec<u8> = vec![];
        loop {
            let c = *self.s.get(self.i).ok_or("JSON string not closed")?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(o).map_err(|_| "bad UTF-8".into()),
                b'\\' => {
                    let e = *self.s.get(self.i).ok_or("JSON string not closed")?;
                    self.i += 1;
                    let ch = match e {
                        b'n' => '\n',
                        b't' => '\t',
                        b'r' => '\r',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'"' | b'\\' | b'/' => e as char,
                        b'u' => {
                            let a = self.hex()?;
                            let mut u = vec![a];
                            if (0xD800..0xDC00).contains(&a) && self.eat("\\u") { u.push(self.hex()?); }
                            o.extend(String::from_utf16_lossy(&u).bytes());
                            continue;
                        }
                        _ => return Err("bad JSON escape".into()),
                    };
                    o.extend(ch.to_string().bytes());
                }
                c => o.push(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let t = r#"{"id":1,"a":[true,null,-2.5,"ü\n\"x"],"o":{}}"#;
        assert_eq!(J::parse(t).unwrap().to_string(), t);
        assert_eq!(J::parse(r#""😀""#).unwrap(), J::Str("😀".into()));
        for bad in ["", "{", "[1,]", "\"a", "1 2", "\"\\u12"] { assert!(J::parse(bad).is_err(), "{bad}"); }
    }
}
