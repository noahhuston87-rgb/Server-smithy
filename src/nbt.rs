//! Minecraft NBT (Java edition) reader/writer, plus JSON conversion for the editor.

use crate::json::Json;

#[derive(Clone, Debug, PartialEq)]
pub enum Tag {
    End,
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<i8>),
    String(String),
    List(u8, Vec<Tag>),
    Compound(Vec<(String, Tag)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Tag {
    pub fn id(&self) -> u8 {
        match self {
            Tag::End => 0,
            Tag::Byte(_) => 1,
            Tag::Short(_) => 2,
            Tag::Int(_) => 3,
            Tag::Long(_) => 4,
            Tag::Float(_) => 5,
            Tag::Double(_) => 6,
            Tag::ByteArray(_) => 7,
            Tag::String(_) => 8,
            Tag::List(..) => 9,
            Tag::Compound(_) => 10,
            Tag::IntArray(_) => 11,
            Tag::LongArray(_) => 12,
        }
    }
    pub fn type_name(id: u8) -> &'static str {
        ["end", "byte", "short", "int", "long", "float", "double", "byte[]", "string", "list", "compound", "int[]", "long[]"]
            .get(id as usize)
            .copied()
            .unwrap_or("?")
    }
    pub fn get(&self, k: &str) -> Option<&Tag> {
        match self {
            Tag::Compound(v) => v.iter().find(|(n, _)| n == k).map(|(_, t)| t),
            _ => None,
        }
    }
    pub fn get_mut(&mut self, k: &str) -> Option<&mut Tag> {
        match self {
            Tag::Compound(v) => v.iter_mut().find(|(n, _)| n == k).map(|(_, t)| t),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        Some(match self {
            Tag::Byte(v) => *v as f64,
            Tag::Short(v) => *v as f64,
            Tag::Int(v) => *v as f64,
            Tag::Long(v) => *v as f64,
            Tag::Float(v) => *v as f64,
            Tag::Double(v) => *v,
            _ => return None,
        })
    }
    /// Set a number keeping this tag's own numeric type.
    pub fn set_num(&mut self, x: f64) -> bool {
        match self {
            Tag::Byte(v) => *v = x.round() as i8,
            Tag::Short(v) => *v = x.round() as i16,
            Tag::Int(v) => *v = x.round() as i32,
            Tag::Long(v) => *v = x.round() as i64,
            Tag::Float(v) => *v = x as f32,
            Tag::Double(v) => *v = x,
            _ => return false,
        }
        true
    }
    /// Follow a path like ["abilities","mayfly"] or ["Pos","0"].
    pub fn path_mut(&mut self, path: &[String]) -> Option<&mut Tag> {
        let mut cur = self;
        for p in path {
            cur = match cur {
                Tag::Compound(v) => v.iter_mut().find(|(n, _)| n == p).map(|(_, t)| t)?,
                Tag::List(_, v) => v.get_mut(p.parse::<usize>().ok()?)?,
                _ => return None,
            };
        }
        Some(cur)
    }
}

// ---------------------------------------------------------------- read
struct R<'a> {
    d: &'a [u8],
    p: usize,
}
impl<'a> R<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.p + n > self.d.len() {
            return Err("nbt: unexpected end".into());
        }
        let s = &self.d[self.p..self.p + n];
        self.p += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn i16(&mut self) -> Result<i16, String> {
        Ok(i16::from_be_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i64(&mut self) -> Result<i64, String> {
        Ok(i64::from_be_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn len(&mut self) -> Result<usize, String> {
        let n = self.i32()?;
        if n < 0 || n as usize > self.d.len() * 8 + 64 {
            return Err("nbt: bad length".into());
        }
        Ok(n as usize)
    }
    fn string(&mut self) -> Result<String, String> {
        let n = self.i16()? as u16 as usize;
        Ok(decode_mutf8(self.take(n)?))
    }
    fn payload(&mut self, id: u8, depth: u32) -> Result<Tag, String> {
        if depth > 512 {
            return Err("nbt: too deep".into());
        }
        Ok(match id {
            1 => Tag::Byte(self.u8()? as i8),
            2 => Tag::Short(self.i16()?),
            3 => Tag::Int(self.i32()?),
            4 => Tag::Long(self.i64()?),
            5 => Tag::Float(f32::from_bits(self.i32()? as u32)),
            6 => Tag::Double(f64::from_bits(self.i64()? as u64)),
            7 => {
                let n = self.len()?;
                Tag::ByteArray(self.take(n)?.iter().map(|&b| b as i8).collect())
            }
            8 => Tag::String(self.string()?),
            9 => {
                let et = self.u8()?;
                let n = self.len()?;
                let mut v = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    v.push(self.payload(et, depth + 1)?);
                }
                Tag::List(et, v)
            }
            10 => {
                let mut v = Vec::new();
                loop {
                    let t = self.u8()?;
                    if t == 0 {
                        break;
                    }
                    let name = self.string()?;
                    v.push((name, self.payload(t, depth + 1)?));
                }
                Tag::Compound(v)
            }
            11 => {
                let n = self.len()?;
                let mut v = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    v.push(self.i32()?);
                }
                Tag::IntArray(v)
            }
            12 => {
                let n = self.len()?;
                let mut v = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    v.push(self.i64()?);
                }
                Tag::LongArray(v)
            }
            0 => Tag::End,
            x => return Err(format!("nbt: unknown tag {}", x)),
        })
    }
}

fn decode_mutf8(b: &[u8]) -> String {
    // Modified UTF-8: decode as CESU-ish UTF-16 pairs.
    let mut units: Vec<u16> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c < 0x80 {
            units.push(c as u16);
            i += 1;
        } else if c & 0xE0 == 0xC0 && i + 1 < b.len() {
            units.push(((c as u16 & 0x1F) << 6) | (b[i + 1] as u16 & 0x3F));
            i += 2;
        } else if c & 0xF0 == 0xE0 && i + 2 < b.len() {
            units.push(((c as u16 & 0x0F) << 12) | ((b[i + 1] as u16 & 0x3F) << 6) | (b[i + 2] as u16 & 0x3F));
            i += 3;
        } else {
            units.push(0xFFFD);
            i += 1;
        }
    }
    String::from_utf16_lossy(&units)
}

fn encode_mutf8(s: &str, out: &mut Vec<u8>) {
    let mut b = Vec::new();
    for u in s.encode_utf16() {
        if u != 0 && u < 0x80 {
            b.push(u as u8);
        } else if u < 0x800 {
            b.push(0xC0 | (u >> 6) as u8);
            b.push(0x80 | (u & 0x3F) as u8);
        } else {
            b.push(0xE0 | (u >> 12) as u8);
            b.push(0x80 | ((u >> 6) & 0x3F) as u8);
            b.push(0x80 | (u & 0x3F) as u8);
        }
    }
    out.extend_from_slice(&(b.len() as u16).to_be_bytes());
    out.extend(b);
}

/// Parse an uncompressed NBT document. Returns (root name, root tag).
pub fn read(data: &[u8]) -> Result<(String, Tag), String> {
    let mut r = R { d: data, p: 0 };
    let id = r.u8()?;
    if id != 10 {
        return Err("nbt: root is not a compound".into());
    }
    let name = r.string()?;
    Ok((name, r.payload(10, 0)?))
}

/// Read a file that may be gzip-compressed or raw.
pub fn read_file(path: &std::path::Path) -> Result<(String, Tag, bool), String> {
    let raw = std::fs::read(path).map_err(|e| format!("{}: {}", path.display(), e))?;
    if raw.len() > 2 && raw[0] == 0x1f && raw[1] == 0x8b {
        let d = crate::deflate::gunzip(&raw)?;
        let (n, t) = read(&d)?;
        Ok((n, t, true))
    } else {
        let (n, t) = read(&raw)?;
        Ok((n, t, false))
    }
}

fn write_payload(t: &Tag, out: &mut Vec<u8>) {
    match t {
        Tag::End => {}
        Tag::Byte(v) => out.push(*v as u8),
        Tag::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Float(v) => out.extend_from_slice(&v.to_bits().to_be_bytes()),
        Tag::Double(v) => out.extend_from_slice(&v.to_bits().to_be_bytes()),
        Tag::ByteArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            out.extend(v.iter().map(|&b| b as u8));
        }
        Tag::String(s) => encode_mutf8(s, out),
        Tag::List(et, v) => {
            let et = if v.is_empty() { *et } else { v[0].id() };
            out.push(et);
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for x in v {
                write_payload(x, out);
            }
        }
        Tag::Compound(v) => {
            for (n, x) in v {
                out.push(x.id());
                encode_mutf8(n, out);
                write_payload(x, out);
            }
            out.push(0);
        }
        Tag::IntArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
        Tag::LongArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            for x in v {
                out.extend_from_slice(&x.to_be_bytes());
            }
        }
    }
}

pub fn write(name: &str, root: &Tag) -> Vec<u8> {
    let mut out = vec![10u8];
    encode_mutf8(name, &mut out);
    write_payload(root, &mut out);
    out
}

pub fn write_file(path: &std::path::Path, name: &str, root: &Tag, gz: bool) -> Result<(), String> {
    let raw = write(name, root);
    let data = if gz { crate::deflate::gzip(&raw) } else { raw };
    let tmp = path.with_extension("smithy-tmp");
    std::fs::write(&tmp, &data).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- JSON view
/// Tree as JSON for the editor: {t:"int", v:...} / {t:"compound", v:[[name,{...}],...]}.
pub fn to_json(t: &Tag) -> Json {
    let tn = Tag::type_name(t.id());
    let v: Json = match t {
        Tag::End => Json::Null,
        Tag::Byte(x) => (*x as i64).into(),
        Tag::Short(x) => (*x as i64).into(),
        Tag::Int(x) => (*x as i64).into(),
        Tag::Long(x) => Json::Str(x.to_string()),
        Tag::Float(x) => (*x as f64).into(),
        Tag::Double(x) => (*x).into(),
        Tag::String(s) => s.into(),
        Tag::ByteArray(a) => Json::Arr(a.iter().map(|&x| (x as i64).into()).collect()),
        Tag::IntArray(a) => Json::Arr(a.iter().map(|&x| (x as i64).into()).collect()),
        Tag::LongArray(a) => Json::Arr(a.iter().map(|&x| Json::Str(x.to_string())).collect()),
        Tag::List(et, a) => {
            return Json::obj()
                .with("t", "list")
                .with("et", Tag::type_name(*et))
                .with("v", Json::Arr(a.iter().map(to_json).collect()))
        }
        Tag::Compound(v) => Json::Arr(
            v.iter()
                .map(|(n, x)| Json::Arr(vec![Json::Str(n.clone()), to_json(x)]))
                .collect(),
        ),
    };
    Json::obj().with("t", tn).with("v", v)
}

/// Set a scalar at `path` from a string value, keeping the existing type.
pub fn set_scalar(root: &mut Tag, path: &[String], value: &str) -> Result<(), String> {
    let t = root.path_mut(path).ok_or("no such tag")?;
    let v = value.trim();
    match t {
        Tag::String(s) => *s = value.to_string(),
        Tag::Long(x) => *x = v.parse().map_err(|_| "not a whole number")?,
        Tag::Float(_) | Tag::Double(_) | Tag::Byte(_) | Tag::Short(_) | Tag::Int(_) => {
            let f: f64 = if v == "true" { 1.0 } else if v == "false" { 0.0 } else { v.parse().map_err(|_| "not a number")? };
            t.set_num(f);
        }
        _ => return Err("can only edit single values".into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let t = Tag::Compound(vec![
            ("Health".into(), Tag::Float(20.0)),
            ("Pos".into(), Tag::List(6, vec![Tag::Double(1.5), Tag::Double(64.0), Tag::Double(-3.0)])),
            ("abilities".into(), Tag::Compound(vec![("mayfly".into(), Tag::Byte(0))])),
            ("name".into(), Tag::String("héllo 😀".into())),
            ("L".into(), Tag::LongArray(vec![1, -2])),
            ("E".into(), Tag::List(0, vec![])),
        ]);
        let raw = write("", &t);
        let (_, back) = read(&raw).unwrap();
        assert_eq!(back, t);
        let gz = crate::deflate::gzip(&raw);
        let (_, back2) = read(&crate::deflate::gunzip(&gz).unwrap()).unwrap();
        assert_eq!(back2, t);
        let mut m = t.clone();
        set_scalar(&mut m, &["abilities".into(), "mayfly".into()], "1").unwrap();
        set_scalar(&mut m, &["Pos".into(), "1".into()], "70.5").unwrap();
        assert_eq!(m.path_mut(&["Pos".into(), "1".into()]).unwrap().as_f64(), Some(70.5));
    }
}
