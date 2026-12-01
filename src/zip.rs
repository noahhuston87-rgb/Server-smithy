//! ZIP reader/writer with ZIP64 support (stored + deflate).

use crate::deflate::{deflate_raw, inflate_raw, Crc32};
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub method: u16,
    pub csize: u64,
    pub usize: u64,
    pub offset: u64,
    pub crc: u32,
}

pub struct ZipReader {
    f: File,
    pub entries: Vec<Entry>,
}

fn u16le(b: &[u8], p: usize) -> u16 {
    u16::from_le_bytes([b[p], b[p + 1]])
}
fn u32le(b: &[u8], p: usize) -> u32 {
    u32::from_le_bytes(b[p..p + 4].try_into().unwrap())
}
fn u64le(b: &[u8], p: usize) -> u64 {
    u64::from_le_bytes(b[p..p + 8].try_into().unwrap())
}

impl ZipReader {
    pub fn open(path: &Path) -> Result<ZipReader, String> {
        let mut f = File::open(path).map_err(|e| format!("{}: {}", path.display(), e))?;
        let len = f.metadata().map_err(|e| e.to_string())?.len();
        let tail = len.min(65557 + 20);
        f.seek(SeekFrom::Start(len - tail)).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; tail as usize];
        f.read_exact(&mut buf).map_err(|e| e.to_string())?;
        let eocd = (0..buf.len().saturating_sub(21))
            .rev()
            .find(|&i| u32le(&buf, i) == 0x06054b50)
            .ok_or("not a zip file")?;
        let mut count = u16le(&buf, eocd + 10) as u64;
        let mut cd_size = u32le(&buf, eocd + 12) as u64;
        let mut cd_off = u32le(&buf, eocd + 16) as u64;
        // ZIP64 locator sits right before the EOCD.
        if eocd >= 20 && u32le(&buf, eocd - 20) == 0x07064b50 {
            let z64 = u64le(&buf, eocd - 20 + 8);
            f.seek(SeekFrom::Start(z64)).map_err(|e| e.to_string())?;
            let mut r = [0u8; 56];
            f.read_exact(&mut r).map_err(|e| e.to_string())?;
            if u32le(&r, 0) == 0x06064b50 {
                count = u64le(&r, 32);
                cd_size = u64le(&r, 40);
                cd_off = u64le(&r, 48);
            }
        }
        f.seek(SeekFrom::Start(cd_off)).map_err(|e| e.to_string())?;
        let mut cd = vec![0u8; cd_size as usize];
        f.read_exact(&mut cd).map_err(|e| e.to_string())?;
        let mut entries = Vec::new();
        let mut p = 0;
        for _ in 0..count {
            if p + 46 > cd.len() || u32le(&cd, p) != 0x02014b50 {
                break;
            }
            let method = u16le(&cd, p + 10);
            let crc = u32le(&cd, p + 16);
            let mut csize = u32le(&cd, p + 20) as u64;
            let mut usize_ = u32le(&cd, p + 24) as u64;
            let nl = u16le(&cd, p + 28) as usize;
            let el = u16le(&cd, p + 30) as usize;
            let cl = u16le(&cd, p + 32) as usize;
            let mut offset = u32le(&cd, p + 42) as u64;
            let name = String::from_utf8_lossy(&cd[p + 46..p + 46 + nl]).replace('\\', "/");
            let extra = &cd[p + 46 + nl..p + 46 + nl + el];
            let mut e = 0;
            while e + 4 <= extra.len() {
                let id = u16le(extra, e);
                let sz = u16le(extra, e + 2) as usize;
                if id == 1 {
                    let mut q = e + 4;
                    if usize_ == 0xFFFF_FFFF && q + 8 <= extra.len() {
                        usize_ = u64le(extra, q);
                        q += 8;
                    }
                    if csize == 0xFFFF_FFFF && q + 8 <= extra.len() {
                        csize = u64le(extra, q);
                        q += 8;
                    }
                    if offset == 0xFFFF_FFFF && q + 8 <= extra.len() {
                        offset = u64le(extra, q);
                    }
                }
                e += 4 + sz;
            }
            entries.push(Entry { name, method, csize, usize: usize_, offset, crc });
            p += 46 + nl + el + cl;
        }
        Ok(ZipReader { f, entries })
    }

    pub fn find(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name == name)
    }

    fn data_start(&mut self, e: &Entry) -> Result<u64, String> {
        self.f.seek(SeekFrom::Start(e.offset)).map_err(|e| e.to_string())?;
        let mut h = [0u8; 30];
        self.f.read_exact(&mut h).map_err(|e| e.to_string())?;
        if u32le(&h, 0) != 0x04034b50 {
            return Err("zip: bad local header".into());
        }
        Ok(e.offset + 30 + u16le(&h, 26) as u64 + u16le(&h, 28) as u64)
    }

    pub fn read(&mut self, e: &Entry) -> Result<Vec<u8>, String> {
        let start = self.data_start(e)?;
        self.f.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
        let mut c = vec![0u8; e.csize as usize];
        self.f.read_exact(&mut c).map_err(|e| e.to_string())?;
        match e.method {
            0 => Ok(c),
            8 => Ok(inflate_raw(&c)?.0),
            m => Err(format!("zip: unsupported method {}", m)),
        }
    }

    pub fn read_name(&mut self, name: &str) -> Option<Vec<u8>> {
        let e = self.find(name)?.clone();
        self.read(&e).ok()
    }

    /// Extract one entry to a file, streaming stored entries.
    pub fn extract_to(&mut self, e: &Entry, dest: &Path) -> Result<(), String> {
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        if e.method == 0 {
            let start = self.data_start(e)?;
            self.f.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
            let mut out = BufWriter::new(File::create(dest).map_err(|e| e.to_string())?);
            let mut left = e.csize;
            let mut buf = vec![0u8; 1 << 20];
            while left > 0 {
                let n = left.min(buf.len() as u64) as usize;
                self.f.read_exact(&mut buf[..n]).map_err(|e| e.to_string())?;
                out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                left -= n as u64;
            }
            out.flush().map_err(|e| e.to_string())
        } else {
            let d = self.read(e)?;
            std::fs::write(dest, d).map_err(|e| e.to_string())
        }
    }
}

// ---------------------------------------------------------------- writer
pub struct ZipWriter {
    out: BufWriter<File>,
    pos: u64,
    central: Vec<u8>,
    count: u64,
}

/// Unix seconds -> DOS (time, date) in UTC.
fn dos_time(secs: i64) -> (u16, u16) {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = crate::util::civil_from_days(days);
    let y = y.clamp(1980, 2107);
    let t = ((rem / 3600) << 11 | ((rem % 3600) / 60) << 5 | (rem % 60) / 2) as u16;
    let dt = (((y - 1980) << 9) | (m as i64) << 5 | d as i64) as u16;
    (t, dt)
}

fn incompressible(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [".mca", ".mcr", ".jar", ".zip", ".png", ".jpg", ".gz", ".dat", ".ogg", ".mp3", ".7z", ".nbt", ".dat_old"]
        .iter()
        .any(|x| n.ends_with(x))
}

impl ZipWriter {
    pub fn create(path: &Path) -> Result<ZipWriter, String> {
        let f = File::create(path).map_err(|e| format!("{}: {}", path.display(), e))?;
        Ok(ZipWriter { out: BufWriter::with_capacity(1 << 20, f), pos: 0, central: Vec::new(), count: 0 })
    }

    fn w(&mut self, b: &[u8]) -> Result<(), String> {
        self.out.write_all(b).map_err(|e| e.to_string())?;
        self.pos += b.len() as u64;
        Ok(())
    }

    fn header(&mut self, name: &str, method: u16, crc: u32, csize: u64, usize_: u64, mtime: i64) -> Result<(), String> {
        let offset = self.pos;
        let (t, d) = dos_time(mtime);
        let big = csize >= 0xFFFF_FFFF || usize_ >= 0xFFFF_FFFF;
        let nb = name.as_bytes();
        let mut lh = Vec::with_capacity(30 + nb.len() + 20);
        lh.extend_from_slice(&0x04034b50u32.to_le_bytes());
        lh.extend_from_slice(&(if big { 45u16 } else { 20u16 }).to_le_bytes());
        lh.extend_from_slice(&0x0800u16.to_le_bytes()); // utf-8 names
        lh.extend_from_slice(&method.to_le_bytes());
        lh.extend_from_slice(&t.to_le_bytes());
        lh.extend_from_slice(&d.to_le_bytes());
        lh.extend_from_slice(&crc.to_le_bytes());
        if big {
            lh.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
            lh.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        } else {
            lh.extend_from_slice(&(csize as u32).to_le_bytes());
            lh.extend_from_slice(&(usize_ as u32).to_le_bytes());
        }
        lh.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        lh.extend_from_slice(&(if big { 20u16 } else { 0 }).to_le_bytes());
        lh.extend_from_slice(nb);
        if big {
            lh.extend_from_slice(&1u16.to_le_bytes());
            lh.extend_from_slice(&16u16.to_le_bytes());
            lh.extend_from_slice(&usize_.to_le_bytes());
            lh.extend_from_slice(&csize.to_le_bytes());
        }
        self.w(&lh)?;

        // central entry
        let mut ex = Vec::new();
        let us32 = if usize_ >= 0xFFFF_FFFF { ex.extend_from_slice(&usize_.to_le_bytes()); 0xFFFF_FFFF } else { usize_ as u32 };
        let cs32 = if csize >= 0xFFFF_FFFF { ex.extend_from_slice(&csize.to_le_bytes()); 0xFFFF_FFFF } else { csize as u32 };
        let of32 = if offset >= 0xFFFF_FFFF { ex.extend_from_slice(&offset.to_le_bytes()); 0xFFFF_FFFF } else { offset as u32 };
        let c = &mut self.central;
        c.extend_from_slice(&0x02014b50u32.to_le_bytes());
        c.extend_from_slice(&45u16.to_le_bytes());
        c.extend_from_slice(&(if ex.is_empty() { 20u16 } else { 45 }).to_le_bytes());
        c.extend_from_slice(&0x0800u16.to_le_bytes());
        c.extend_from_slice(&method.to_le_bytes());
        c.extend_from_slice(&t.to_le_bytes());
        c.extend_from_slice(&d.to_le_bytes());
        c.extend_from_slice(&crc.to_le_bytes());
        c.extend_from_slice(&cs32.to_le_bytes());
        c.extend_from_slice(&us32.to_le_bytes());
        c.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        c.extend_from_slice(&(if ex.is_empty() { 0u16 } else { ex.len() as u16 + 4 }).to_le_bytes());
        c.extend_from_slice(&0u16.to_le_bytes()); // comment
        c.extend_from_slice(&0u16.to_le_bytes()); // disk
        c.extend_from_slice(&0u16.to_le_bytes()); // int attr
        c.extend_from_slice(&0u32.to_le_bytes()); // ext attr
        c.extend_from_slice(&of32.to_le_bytes());
        c.extend_from_slice(nb);
        if !ex.is_empty() {
            c.extend_from_slice(&1u16.to_le_bytes());
            c.extend_from_slice(&(ex.len() as u16).to_le_bytes());
            c.extend_from_slice(&ex);
        }
        self.count += 1;
        Ok(())
    }

    pub fn add_bytes(&mut self, name: &str, data: &[u8], mtime: i64) -> Result<(), String> {
        let crc = crate::deflate::crc32(data);
        if !incompressible(name) && data.len() > 64 {
            let c = deflate_raw(data, 1);
            if c.len() < data.len() {
                self.header(name, 8, crc, c.len() as u64, data.len() as u64, mtime)?;
                return self.w(&c);
            }
        }
        self.header(name, 0, crc, data.len() as u64, data.len() as u64, mtime)?;
        self.w(data)
    }

    pub fn add_file(&mut self, name: &str, path: &Path) -> Result<(), String> {
        let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let size = meta.len();
        if size <= 32 << 20 {
            // Files can be locked/changing while the server runs: read once.
            let data = std::fs::read(path).map_err(|e| format!("{}: {}", path.display(), e))?;
            return self.add_bytes(name, &data, mtime);
        }
        // Large file: two passes (crc, then copy), stored.
        let mut f = File::open(path).map_err(|e| e.to_string())?;
        let mut crc = Crc32::new();
        let mut buf = vec![0u8; 1 << 20];
        let mut total = 0u64;
        loop {
            let n = f.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            crc.update(&buf[..n]);
            total += n as u64;
        }
        self.header(name, 0, crc.finish(), total, total, mtime)?;
        f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        let mut left = total;
        while left > 0 {
            let n = f.read(&mut buf[..left.min(1 << 20) as usize]).map_err(|e| e.to_string())?;
            if n == 0 {
                return Err(format!("{} shrank while backing up", path.display()));
            }
            self.w(&buf[..n].to_vec())?;
            left -= n as u64;
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<u64, String> {
        let cd_off = self.pos;
        let cd = std::mem::take(&mut self.central);
        self.w(&cd)?;
        let cd_size = cd.len() as u64;
        let need64 = self.count >= 0xFFFF || cd_off >= 0xFFFF_FFFF || cd_size >= 0xFFFF_FFFF;
        if need64 {
            let z64 = self.pos;
            let mut r = Vec::new();
            r.extend_from_slice(&0x06064b50u32.to_le_bytes());
            r.extend_from_slice(&44u64.to_le_bytes());
            r.extend_from_slice(&45u16.to_le_bytes());
            r.extend_from_slice(&45u16.to_le_bytes());
            r.extend_from_slice(&0u32.to_le_bytes());
            r.extend_from_slice(&0u32.to_le_bytes());
            r.extend_from_slice(&self.count.to_le_bytes());
            r.extend_from_slice(&self.count.to_le_bytes());
            r.extend_from_slice(&cd_size.to_le_bytes());
            r.extend_from_slice(&cd_off.to_le_bytes());
            r.extend_from_slice(&0x07064b50u32.to_le_bytes());
            r.extend_from_slice(&0u32.to_le_bytes());
            r.extend_from_slice(&z64.to_le_bytes());
            r.extend_from_slice(&1u32.to_le_bytes());
            self.w(&r)?;
        }
        let mut e = Vec::new();
        e.extend_from_slice(&0x06054b50u32.to_le_bytes());
        e.extend_from_slice(&[0, 0, 0, 0]);
        let c16 = if need64 { 0xFFFF } else { self.count as u16 };
        e.extend_from_slice(&c16.to_le_bytes());
        e.extend_from_slice(&c16.to_le_bytes());
        e.extend_from_slice(&(if need64 { 0xFFFF_FFFF } else { cd_size as u32 }).to_le_bytes());
        e.extend_from_slice(&(if need64 { 0xFFFF_FFFF } else { cd_off as u32 }).to_le_bytes());
        e.extend_from_slice(&0u16.to_le_bytes());
        self.w(&e)?;
        self.out.flush().map_err(|e| e.to_string())?;
        Ok(self.pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let dir = std::env::temp_dir().join("smithy-zip-test");
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("t.zip");
        let mut w = ZipWriter::create(&p).unwrap();
        w.add_bytes("a/hello.txt", "hello hello hello hello hello hello hello hello hello hello".repeat(50).as_bytes(), 1_700_000_000).unwrap();
        w.add_bytes("b/region.mca", &[7u8; 5000], 1_700_000_000).unwrap();
        w.finish().unwrap();
        let mut r = ZipReader::open(&p).unwrap();
        assert_eq!(r.entries.len(), 2);
        assert_eq!(r.read_name("b/region.mca").unwrap(), vec![7u8; 5000]);
        assert!(String::from_utf8(r.read_name("a/hello.txt").unwrap()).unwrap().starts_with("hello"));
        // Python's zipfile must agree (checked in integration tests too).
    }
}
