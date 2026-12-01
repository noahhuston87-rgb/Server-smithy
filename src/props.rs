//! server.properties editing that keeps comments, order and line endings.

use std::path::Path;

pub struct Props {
    lines: Vec<String>,
    nl: &'static str,
}

fn unescape(v: &str) -> String {
    let mut out = String::new();
    let mut it = v.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('u') => {
                    let h: String = it.by_ref().take(4).collect();
                    if let Some(ch) = u32::from_str_radix(&h, 16).ok().and_then(char::from_u32) {
                        out.push(ch);
                    }
                }
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn escape(v: &str) -> String {
    let mut out = String::new();
    for c in v.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            ':' => out.push_str("\\:"),
            '=' => out.push_str("\\="),
            c if (c as u32) > 126 => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn split(line: &str) -> Option<(String, String)> {
    let t = line.trim_start();
    if t.is_empty() || t.starts_with('#') || t.starts_with('!') {
        return None;
    }
    let mut key = String::new();
    let mut chars = t.char_indices().peekable();
    let mut rest_at = t.len();
    while let Some((i, c)) = chars.next() {
        if c == '\\' {
            if let Some((_, n)) = chars.next() {
                key.push(n);
            }
            continue;
        }
        if c == '=' || c == ':' || c.is_whitespace() {
            rest_at = i + 1;
            break;
        }
        key.push(c);
    }
    let mut rest = t[rest_at.min(t.len())..].trim_start();
    if rest.starts_with('=') || rest.starts_with(':') {
        rest = rest[1..].trim_start();
    }
    Some((key, unescape(rest)))
}

impl Props {
    pub fn parse(text: &str) -> Props {
        let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let lines = text.lines().map(|l| l.to_string()).collect();
        Props { lines, nl }
    }
    pub fn load(p: &Path) -> Props {
        Props::parse(&crate::util::read_string(p).unwrap_or_default())
    }
    pub fn get(&self, key: &str) -> Option<String> {
        self.lines.iter().rev().filter_map(|l| split(l)).find(|(k, _)| k == key).map(|(_, v)| v)
    }
    pub fn entries(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        for (k, v) in self.lines.iter().filter_map(|l| split(l)) {
            if let Some(e) = out.iter_mut().find(|(a, _)| *a == k) {
                e.1 = v;
            } else {
                out.push((k, v));
            }
        }
        out
    }
    pub fn set(&mut self, key: &str, val: &str) {
        let new_line = format!("{}={}", key, escape(val));
        if let Some(i) = self.lines.iter().rposition(|l| split(l).map(|(k, _)| k == key).unwrap_or(false)) {
            if split(&self.lines[i]).map(|(_, v)| v) != Some(val.to_string()) {
                self.lines[i] = new_line;
            }
        } else {
            self.lines.push(new_line);
        }
    }
    pub fn text(&self) -> String {
        let mut s = self.lines.join(self.nl);
        s.push_str(self.nl);
        s
    }
    /// Save, keeping a one-time .smithy.bak copy of what was there before.
    pub fn save(&self, p: &Path) -> Result<(), String> {
        if p.exists() {
            let bak = p.with_file_name("server.properties.smithy.bak");
            let _ = std::fs::copy(p, bak);
        }
        crate::util::write_atomic(p, self.text().as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_format() {
        let src = "#Minecraft server properties\r\n#Mon Jan 01\r\nmotd=A \\u00E9 server\r\nserver-port=25565\r\npvp=true\r\n";
        let mut p = Props::parse(src);
        assert_eq!(p.get("motd").unwrap(), "A é server");
        assert_eq!(p.text(), src);
        p.set("pvp", "false");
        p.set("motd", "A é server");
        p.set("allow-flight", "true");
        assert_eq!(p.text(), src.replace("pvp=true", "pvp=false") + "allow-flight=true\r\n");
    }
}
