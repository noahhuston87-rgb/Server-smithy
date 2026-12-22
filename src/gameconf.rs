//! Reading and writing single settings inside a game's own config files (ini, key/value,
//! json, xml) without disturbing the rest of the file: comments, order and unknown keys stay.

use crate::json::Json;

/// "{0} = {1}" split around the key and value.
#[derive(Clone, Debug)]
pub struct LineFmt {
    pre: String,
    mid: String,
    post: String,
}

impl LineFmt {
    pub fn new(f: &str) -> LineFmt {
        let (pre, rest) = f.split_once("{0}").unwrap_or(("", "={1}"));
        let (mid, post) = rest.split_once("{1}").unwrap_or((rest, ""));
        LineFmt { pre: pre.into(), mid: mid.into(), post: post.into() }
    }
    fn write(&self, k: &str, v: &str) -> String {
        format!("{}{}{}{}{}", self.pre, k, self.mid, v, self.post)
    }
    /// Is this line the setting `key`? Returns its value.
    fn read(&self, line: &str, key: &str) -> Option<String> {
        let mut l = line.trim();
        let pre = self.pre.trim();
        if !pre.is_empty() {
            l = l.strip_prefix(pre)?.trim_start();
        }
        let rest = l.strip_prefix(key).or_else(|| if l.len() >= key.len() && l.is_char_boundary(key.len()) && l[..key.len()].eq_ignore_ascii_case(key) { Some(&l[key.len()..]) } else { None })?;
        let (mid, quote) = {
            let m = self.mid.trim();
            match m.chars().last() {
                Some(c @ ('"' | '\'')) => (m[..m.len() - 1].trim(), Some(c)),
                _ => (m, None),
            }
        };
        let v = if self.mid.is_empty() {
            rest
        } else if mid.is_empty() {
            // separated by blanks
            if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
                return None;
            }
            rest.trim_start()
        } else {
            rest.trim_start().strip_prefix(mid)?.trim_start()
        };
        let mut v = v.trim_end();
        let post = self.post.trim();
        if let Some(q) = quote {
            v = v.strip_prefix(q).unwrap_or(v);
            let tail = post.trim_start_matches(q);
            v = v.strip_suffix(tail).unwrap_or(v).trim_end();
            v = v.strip_suffix(q).unwrap_or(v);
        } else if !post.is_empty() {
            v = v.strip_suffix(post).unwrap_or(v);
        }
        Some(v.to_string())
    }
}

fn newline(t: &str) -> &'static str {
    if t.contains("\r\n") { "\r\n" } else { "\n" }
}

fn section_of(line: &str) -> Option<&str> {
    let t = line.trim();
    if t.starts_with('[') && t.ends_with(']') && t.len() > 2 { Some(&t[1..t.len() - 1]) } else { None }
}

/// (first line, one past the last line) of a section. None section = lines before the first header.
fn section_range(lines: &[String], sec: Option<&str>) -> Option<(usize, usize)> {
    let end_from = |s: usize| lines.iter().enumerate().skip(s).find(|(_, l)| section_of(l).is_some()).map(|(i, _)| i).unwrap_or(lines.len());
    match sec {
        None => Some((0, end_from(0))),
        Some(s) => {
            let i = lines.iter().position(|l| section_of(l).map(|x| x.eq_ignore_ascii_case(s)).unwrap_or(false))?;
            Some((i + 1, end_from(i + 1)))
        }
    }
}

pub fn line_get(text: &str, sec: Option<&str>, whole: bool, key: &str, f: &LineFmt) -> Option<String> {
    let lines: Vec<String> = text.lines().map(|s| s.to_string()).collect();
    let (a, b) = if whole { (0, lines.len()) } else { section_range(&lines, sec)? };
    lines[a..b].iter().find_map(|l| f.read(l, key))
}

/// Set a key, adding it (and its section) when missing. `whole` ignores sections.
pub fn line_set(text: &str, sec: Option<&str>, whole: bool, key: &str, val: &str, f: &LineFmt) -> String {
    let nl = newline(text);
    let mut lines: Vec<String> = text.lines().map(|s| s.to_string()).collect();
    let val = val.replace(['\r', '\n'], " ");
    let range = if whole { Some((0, lines.len())) } else { section_range(&lines, sec) };
    let new = f.write(key, &val);
    match range {
        Some((a, b)) => {
            if let Some(i) = (a..b).find(|&i| f.read(&lines[i], key).is_some()) {
                let ind: String = lines[i].chars().take_while(|c| c.is_whitespace()).collect();
                lines[i] = if new.starts_with(char::is_whitespace) { new } else { format!("{}{}", ind, new) };
            } else {
                let mut at = b;
                while at > a && lines[at - 1].trim().is_empty() {
                    at -= 1;
                }
                lines.insert(at, new);
            }
        }
        None => {
            if lines.last().map(|l| !l.trim().is_empty()).unwrap_or(false) {
                lines.push(String::new());
            }
            lines.push(format!("[{}]", sec.unwrap_or("")));
            lines.push(new);
        }
    }
    let mut out = lines.join(nl);
    out.push_str(nl);
    out
}

// ---------------------------------------------------------------- json
/// "$.a.b", "$['a b'].c", "$.list[2].x" or plain "a.b"
pub fn json_path(p: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let b: Vec<char> = p.trim_start_matches('$').chars().collect();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            '.' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                i += 1;
            }
            '[' => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                i += 1;
                let q = b.get(i).copied().filter(|c| *c == '\'' || *c == '"');
                if q.is_some() {
                    i += 1;
                }
                let mut s = String::new();
                while i < b.len() && Some(b[i]) != q.or(Some(']')) {
                    s.push(b[i]);
                    i += 1;
                }
                while i < b.len() && b[i] != ']' {
                    i += 1;
                }
                i += 1;
                out.push(s);
            }
            c => {
                cur.push(c);
                i += 1;
            }
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn json_at<'a>(j: &'a Json, path: &[String]) -> Option<&'a Json> {
    let mut c = j;
    for p in path {
        c = match c {
            Json::Arr(a) => a.get(p.parse::<usize>().ok()?)?,
            _ => c.get(p)?,
        };
    }
    Some(c)
}

pub fn json_put(j: &mut Json, path: &[String], v: Json) {
    let Some((first, rest)) = path.split_first() else {
        *j = v;
        return;
    };
    if let Json::Arr(a) = j {
        if let Ok(i) = first.parse::<usize>() {
            while a.len() <= i {
                a.push(Json::obj());
            }
            json_put(&mut a[i], rest, v);
        }
        return;
    }
    if !matches!(j, Json::Obj(_)) {
        *j = Json::obj();
    }
    if rest.is_empty() {
        j.set(first, v);
        return;
    }
    if j.get(first).is_none() {
        j.set(first, Json::obj());
    }
    json_put(j.get_mut(first).unwrap(), rest, v);
}

/// Text from a settings box as the right kind of JSON value.
pub fn json_value(text: &str, kind: &str, special: &str, old: Option<&Json>) -> Json {
    let t = text.trim();
    let as_num = || t.parse::<f64>().ok().map(Json::Num);
    match old {
        Some(Json::Bool(_)) => return Json::Bool(t.eq_ignore_ascii_case("true") || t == "1"),
        Some(Json::Num(_)) => {
            if let Some(n) = as_num() {
                return n;
            }
        }
        Some(Json::Str(_)) if kind != "list" => return Json::Str(text.to_string()),
        _ => {}
    }
    if special.starts_with("array") || kind == "list" || matches!(old, Some(Json::Arr(_))) {
        if t.starts_with('[') {
            if let Ok(j) = Json::parse(t) {
                return j;
            }
        }
        return Json::Arr(t.split(['\n', ',']).map(|x| x.trim()).filter(|x| !x.is_empty()).map(|x| Json::Str(x.to_string())).collect());
    }
    match kind {
        "bool" if t.eq_ignore_ascii_case("true") => Json::Bool(true),
        "bool" if t.eq_ignore_ascii_case("false") => Json::Bool(false),
        "num" => as_num().unwrap_or_else(|| Json::Str(text.into())),
        "enum" if old.is_none() && as_num().is_some() => as_num().unwrap(),
        "area" if (t.starts_with('{') || t.starts_with('[')) && Json::parse(t).is_ok() => Json::parse(t).unwrap(),
        _ => Json::Str(text.into()),
    }
}

pub fn json_text(j: &Json) -> String {
    match j {
        Json::Str(s) => s.clone(),
        Json::Arr(a) if a.iter().all(|x| matches!(x, Json::Str(_))) => a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("\n"),
        Json::Null => String::new(),
        o => o.to_string(),
    }
}

// ---------------------------------------------------------------- xml
#[derive(Debug, Clone)]
struct Step {
    name: String,
    pred: Option<(String, String)>,
}

fn xml_path(p: &str) -> (Vec<Step>, Option<String>) {
    let mut steps = vec![];
    let mut attr = None;
    let mut depth = 0;
    let mut cur = String::new();
    let mut parts = vec![];
    for c in p.trim().chars() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            '/' if depth == 0 => {
                parts.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    parts.push(cur);
    for s in parts.into_iter().filter(|s| !s.is_empty()) {
        if let Some(a) = s.strip_prefix('@') {
            attr = Some(a.to_string());
        } else if let Some((n, pr)) = s.split_once('[') {
            let pred = pr.trim_end_matches(']').trim_start_matches('@').split_once('=').map(|(a, v)| (a.trim().to_string(), v.trim().trim_matches(['\'', '"']).to_string()));
            steps.push(Step { name: n.into(), pred });
        } else {
            steps.push(Step { name: s, pred: None });
        }
    }
    (steps, attr)
}

struct Tag {
    start: usize,     // '<'
    end: usize,       // after '>'
    close: usize,     // '<' of the closing tag (== end for self-closing)
    selfclose: bool,
}

/// Find a direct child element between `from` and `to`.
fn xml_child(t: &str, from: usize, to: usize, step: &Step) -> Option<Tag> {
    let b = t.as_bytes();
    let mut i = from;
    while i < to {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        if t[i..].starts_with("<!--") {
            i = t[i..].find("-->").map(|x| i + x + 3).unwrap_or(to);
            continue;
        }
        if t[i..].starts_with("<?") || t[i..].starts_with("<!") {
            i = t[i..].find('>').map(|x| i + x + 1).unwrap_or(to);
            continue;
        }
        if t[i..].starts_with("</") {
            return None; // parent closes here
        }
        // open tag: find its end, minding quotes
        let mut q = None;
        let mut e = i + 1;
        while e < to {
            match (q, b[e]) {
                (None, b'"' | b'\'') => q = Some(b[e]),
                (Some(x), c) if x == c => q = None,
                (None, b'>') => break,
                _ => {}
            }
            e += 1;
        }
        if e >= to {
            return None;
        }
        let selfclose = b[e - 1] == b'/';
        let head = &t[i + 1..if selfclose { e - 1 } else { e }];
        let name = head.split(|c: char| c.is_whitespace()).next().unwrap_or("");
        let close = if selfclose { e + 1 } else { xml_close(t, e + 1, to, name)? };
        if name == step.name && step.pred.as_ref().map(|(a, v)| attr_get(head, a).as_deref() == Some(v.as_str())).unwrap_or(true) {
            return Some(Tag { start: i, end: e + 1, close, selfclose });
        }
        i = if selfclose { e + 1 } else { t[close..].find('>').map(|x| close + x + 1).unwrap_or(to) };
    }
    None
}

/// Position of the matching closing tag.
fn xml_close(t: &str, from: usize, to: usize, name: &str) -> Option<usize> {
    let mut depth = 1;
    let mut i = from;
    while i < to {
        let n = t[i..to].find('<')? + i;
        if t[n..].starts_with("<!--") {
            i = n + t[n..].find("-->")? + 3;
            continue;
        }
        let e = n + t[n..].find('>')?;
        let inner = &t[n + 1..e];
        if let Some(c) = inner.strip_prefix('/') {
            if c.trim() == name {
                depth -= 1;
                if depth == 0 {
                    return Some(n);
                }
            }
        } else if inner.split(|c: char| c.is_whitespace() || c == '/').next() == Some(name) && !inner.ends_with('/') {
            depth += 1;
        }
        i = e + 1;
    }
    None
}

fn attr_span(head: &str, a: &str) -> Option<(usize, usize)> {
    let mut from = 0;
    while let Some(x) = head[from..].find(a) {
        let s = from + x;
        let before_ok = s > 0 && head[..s].ends_with(char::is_whitespace);
        let rest = &head[s + a.len()..];
        let r2 = rest.trim_start();
        if before_ok && r2.starts_with('=') {
            let r3 = r2[1..].trim_start();
            let q = r3.chars().next()?;
            if q == '"' || q == '\'' {
                let vs = head.len() - r3.len() + 1;
                let ve = vs + head[vs..].find(q)?;
                return Some((vs, ve));
            }
        }
        from = s + a.len();
    }
    None
}
fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
fn attr_get(head: &str, a: &str) -> Option<String> {
    attr_span(head, a).map(|(s, e)| unescape(&head[s..e]))
}

pub fn xml_get(t: &str, path: &str) -> Option<String> {
    let p = path.split(" | ").next().unwrap_or(path);
    let (steps, attr) = xml_path(p);
    let (mut a, mut b) = (0, t.len());
    let mut tag = None;
    for s in &steps {
        let g = xml_child(t, a, b, s)?;
        a = g.end;
        b = g.close;
        tag = Some(g);
    }
    let g = tag?;
    match attr {
        Some(at) => attr_get(&t[g.start + 1..g.end], &at),
        None if g.selfclose => Some(String::new()),
        None => Some(unescape(t[g.end..g.close].trim())),
    }
}

/// Set a value. Missing last elements are added to their parent; None if the parent isn't there.
pub fn xml_set(t: &str, path: &str, val: &str) -> Option<String> {
    let mut out = t.to_string();
    let mut hit = false;
    for p in path.split(" | ") {
        let (steps, attr) = xml_path(p);
        let (mut a, mut b) = (0, out.len());
        let mut tag: Option<Tag> = None;
        let mut parent: Option<(usize, usize, bool)> = None;
        let mut missing = false;
        for (i, s) in steps.iter().enumerate() {
            match xml_child(&out, a, b, s) {
                Some(g) => {
                    parent = Some((g.start, g.close, g.selfclose));
                    a = g.end;
                    b = g.close;
                    tag = Some(g);
                }
                None if i + 1 == steps.len() && i > 0 => missing = true,
                None => return if hit { Some(out) } else { None },
            }
        }
        let v = xml_escape(val);
        if missing {
            let (_, close, selfc) = parent?;
            if selfc {
                return if hit { Some(out) } else { None };
            }
            let s = steps.last()?;
            let pr = s.pred.as_ref().map(|(k, x)| format!(" {}=\"{}\"", k, xml_escape(x))).unwrap_or_default();
            let el = match &attr {
                Some(at) => format!("  <{}{} {}=\"{}\"/>\n", s.name, pr, at, v),
                None => format!("  <{}{}>{}</{}>\n", s.name, pr, v, s.name),
            };
            out.insert_str(close, &el);
            hit = true;
            continue;
        }
        let g = tag?;
        match &attr {
            Some(at) => {
                let head = &out[g.start + 1..g.end];
                if let Some((s, e)) = attr_span(head, at) {
                    out.replace_range(g.start + 1 + s..g.start + 1 + e, &v);
                } else {
                    let ins = if g.selfclose { g.end - 2 } else { g.end - 1 };
                    out.insert_str(ins, &format!(" {}=\"{}\"", at, v));
                }
            }
            None if g.selfclose => {
                let name = &steps.last()?.name;
                let head = out[g.start..g.end - 2].trim_end().to_string();
                out.replace_range(g.start..g.end, &format!("{}>{}</{}>", head, v, name));
            }
            None => out.replace_range(g.end..g.close, &v),
        }
        hit = true;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lines() {
        let f = LineFmt::new("{0}={1}");
        let t = "; hi\r\n[A]\r\nx=1\r\n\r\n[B]\r\nx = 2\r\n";
        assert_eq!(line_get(t, Some("B"), false, "x", &f).as_deref(), Some("2"));
        let n = line_set(t, Some("B"), false, "x", "9", &f);
        assert!(n.contains("[A]\r\nx=1") && n.contains("[B]\r\nx=9"));
        let n = line_set(&n, Some("A"), false, "y", "5", &f);
        assert!(n.contains("x=1\r\ny=5\r\n\r\n[B]"), "{n}");
        assert!(line_set("", Some("/Script/E.G"), false, "k", "v", &f).contains("[/Script/E.G]\nk=v"));
        let q = LineFmt::new("set {0} \"{1}\"");
        assert_eq!(line_get("set sv_hostname \"My \"", None, true, "sv_hostname", &q).as_deref(), Some("My "));
        assert_eq!(line_get("set sv_hostnamex \"a\"", None, true, "sv_hostname", &q), None);
        let l = LineFmt::new("    {0} = {1},");
        assert_eq!(line_get("    Zombies = 4,", None, true, "Zombies", &l).as_deref(), Some("4"));
        assert_eq!(line_set("SandboxVars = {\n    Zombies = 4,\n}\n", None, true, "Zombies", "2", &l), "SandboxVars = {\n    Zombies = 2,\n}\n");
        let c = LineFmt::new("{0} = \"{1}\"");
        assert_eq!(line_get("Name = \"BeamMP\"", None, true, "Name", &c).as_deref(), Some("BeamMP"));
    }
    #[test]
    fn json() {
        assert_eq!(json_path("$.a['b.c'][0].d"), ["a", "b.c", "0", "d"]);
        let mut j = Json::parse(r#"{"slotCount":16,"g":{"x":true}}"#).unwrap();
        let p = json_path("$.slotCount");
        let v = json_value("12", "text", "", json_at(&j, &p));
        json_put(&mut j, &p, v);
        json_put(&mut j, &json_path("$.g.y.z"), Json::Str("q".into()));
        assert_eq!(j.to_string(), r#"{"slotCount":12,"g":{"x":true,"y":{"z":"q"}}}"#);
    }
    #[test]
    fn xml() {
        let t = "<?xml version=\"1.0\"?>\n<ServerSettings>\n  <!-- <property name=\"ServerName\" value=\"no\"/> -->\n  <property name=\"ServerName\"   value=\"My &amp; Host\"/> <!-- c -->\n  <property name=\"P\" value=\"\"/>\n</ServerSettings>\n";
        let p = "/ServerSettings/property[@name='ServerName']/@value";
        assert_eq!(xml_get(t, p).as_deref(), Some("My & Host"));
        let n = xml_set(t, p, "A \"B\"").unwrap();
        assert!(n.contains("value=\"A &quot;B&quot;\"/> <!-- c -->") && n.contains("value=\"no\""));
        assert!(xml_set(t, "/ServerSettings/property[@name='New']/@value", "1").unwrap().contains("<property name=\"New\" value=\"1\"/>"));
        let d = "<S><A>1</A><B/><In><A>5</A></In></S>";
        assert_eq!(xml_get(d, "/S/In/A").as_deref(), Some("5"));
        assert_eq!(xml_set(d, "/S/B", "x").unwrap(), "<S><A>1</A><B>x</B><In><A>5</A></In></S>");
        assert_eq!(xml_set(d, "/S/A", "2").unwrap(), "<S><A>2</A><B/><In><A>5</A></In></S>");
        assert_eq!(xml_set("<d port=\"1\"/>", "/d/@name", "z").unwrap(), "<d port=\"1\" name=\"z\"/>");
    }
}
