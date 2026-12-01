//! DEFLATE (RFC 1951) decoder + a small fixed-Huffman LZ77 encoder,
//! gzip (RFC 1952) and zlib wrappers, CRC-32 and Adler-32.

// ---------------------------------------------------------------- checksums
static CRC_TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();

fn crc_table() -> &'static [u32; 256] {
    CRC_TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for i in 0..256u32 {
            let mut c = i;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB88320 ^ (c >> 1) } else { c >> 1 };
            }
            t[i as usize] = c;
        }
        t
    })
}

pub struct Crc32(u32);
impl Crc32 {
    pub fn new() -> Self {
        Crc32(0xFFFF_FFFF)
    }
    pub fn update(&mut self, data: &[u8]) {
        let t = crc_table();
        let mut c = self.0;
        for &b in data {
            c = t[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
        }
        self.0 = c;
    }
    pub fn finish(&self) -> u32 {
        self.0 ^ 0xFFFF_FFFF
    }
}
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = Crc32::new();
    c.update(data);
    c.finish()
}

#[allow(dead_code)]
fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += x as u32;
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

// ---------------------------------------------------------------- inflate
struct BitReader<'a> {
    d: &'a [u8],
    pos: usize,
    bit: u32,
    nbits: u32,
}

impl<'a> BitReader<'a> {
    fn need(&mut self, n: u32) -> Result<(), String> {
        while self.nbits < n {
            let b = *self.d.get(self.pos).ok_or("deflate: unexpected end of data")?;
            self.pos += 1;
            self.bit |= (b as u32) << self.nbits;
            self.nbits += 8;
        }
        Ok(())
    }
    fn bits(&mut self, n: u32) -> Result<u32, String> {
        if n == 0 {
            return Ok(0);
        }
        self.need(n)?;
        let v = self.bit & ((1u32 << n) - 1);
        self.bit >>= n;
        self.nbits -= n;
        Ok(v)
    }
    fn align(&mut self) {
        self.bit = 0;
        self.nbits = 0;
    }
}

struct Huff {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huff {
    fn new(lengths: &[u8]) -> Huff {
        let mut counts = [0u16; 16];
        for &l in lengths {
            counts[l as usize] += 1;
        }
        counts[0] = 0;
        let mut offs = [0u16; 16];
        for i in 1..16 {
            offs[i] = offs[i - 1] + counts[i - 1];
        }
        let mut symbols = vec![0u16; lengths.len()];
        for (s, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbols[offs[l as usize] as usize] = s as u16;
                offs[l as usize] += 1;
            }
        }
        Huff { counts, symbols }
    }
    fn decode(&self, br: &mut BitReader) -> Result<u16, String> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= br.bits(1)? as i32;
            let count = self.counts[len] as i32;
            if code - count < first {
                return Ok(self.symbols[(index + (code - first)) as usize]);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err("deflate: bad huffman code".into())
    }
}

const LBASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEXT: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DBASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DEXT: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// Inflate raw deflate data. Returns (output, bytes consumed).
pub fn inflate_raw(data: &[u8]) -> Result<(Vec<u8>, usize), String> {
    let mut out: Vec<u8> = Vec::with_capacity(data.len() * 3);
    let mut br = BitReader { d: data, pos: 0, bit: 0, nbits: 0 };
    loop {
        let last = br.bits(1)?;
        let typ = br.bits(2)?;
        match typ {
            0 => {
                br.align();
                let p = br.pos;
                if p + 4 > data.len() {
                    return Err("deflate: truncated stored block".into());
                }
                let len = u16::from_le_bytes([data[p], data[p + 1]]) as usize;
                br.pos += 4;
                let end = br.pos + len;
                if end > data.len() {
                    return Err("deflate: truncated stored block".into());
                }
                out.extend_from_slice(&data[br.pos..end]);
                br.pos = end;
            }
            1 | 2 => {
                let (lit, dist) = if typ == 1 {
                    let mut l = [0u8; 288];
                    for (i, x) in l.iter_mut().enumerate() {
                        *x = if i < 144 { 8 } else if i < 256 { 9 } else if i < 280 { 7 } else { 8 };
                    }
                    (Huff::new(&l), Huff::new(&[5u8; 30]))
                } else {
                    let hlit = br.bits(5)? as usize + 257;
                    let hdist = br.bits(5)? as usize + 1;
                    let hclen = br.bits(4)? as usize + 4;
                    const ORD: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                    let mut cl = [0u8; 19];
                    for &o in ORD.iter().take(hclen) {
                        cl[o] = br.bits(3)? as u8;
                    }
                    let clh = Huff::new(&cl);
                    let mut lens = vec![0u8; hlit + hdist];
                    let mut i = 0;
                    while i < hlit + hdist {
                        let sym = clh.decode(&mut br)?;
                        match sym {
                            0..=15 => {
                                lens[i] = sym as u8;
                                i += 1;
                            }
                            16 => {
                                if i == 0 {
                                    return Err("deflate: repeat with no previous".into());
                                }
                                let prev = lens[i - 1];
                                for _ in 0..3 + br.bits(2)? {
                                    if i >= lens.len() {
                                        break;
                                    }
                                    lens[i] = prev;
                                    i += 1;
                                }
                            }
                            17 => i += 3 + br.bits(3)? as usize,
                            _ => i += 11 + br.bits(7)? as usize,
                        }
                    }
                    if i > hlit + hdist {
                        return Err("deflate: too many lengths".into());
                    }
                    (Huff::new(&lens[..hlit]), Huff::new(&lens[hlit..]))
                };
                loop {
                    let sym = lit.decode(&mut br)? as usize;
                    if sym < 256 {
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let si = sym - 257;
                        if si >= 29 {
                            return Err("deflate: bad length".into());
                        }
                        let len = LBASE[si] as usize + br.bits(LEXT[si] as u32)? as usize;
                        let ds = dist.decode(&mut br)? as usize;
                        if ds >= 30 {
                            return Err("deflate: bad distance".into());
                        }
                        let d = DBASE[ds] as usize + br.bits(DEXT[ds] as u32)? as usize;
                        if d > out.len() {
                            return Err("deflate: distance too far".into());
                        }
                        let start = out.len() - d;
                        for k in 0..len {
                            let b = out[start + k];
                            out.push(b);
                        }
                    }
                }
            }
            _ => return Err("deflate: bad block type".into()),
        }
        if last == 1 {
            break;
        }
    }
    Ok((out, br.pos))
}

// ---------------------------------------------------------------- deflate
struct BitWriter {
    out: Vec<u8>,
    bit: u64,
    n: u32,
}
impl BitWriter {
    fn put(&mut self, v: u32, n: u32) {
        self.bit |= (v as u64) << self.n;
        self.n += n;
        while self.n >= 8 {
            self.out.push(self.bit as u8);
            self.bit >>= 8;
            self.n -= 8;
        }
    }
    fn put_rev(&mut self, code: u32, n: u32) {
        let mut r = 0;
        for i in 0..n {
            if code & (1 << i) != 0 {
                r |= 1 << (n - 1 - i);
            }
        }
        self.put(r, n);
    }
    fn flush(&mut self) {
        if self.n > 0 {
            self.out.push(self.bit as u8);
        }
        self.bit = 0;
        self.n = 0;
    }
    fn lit(&mut self, s: usize) {
        if s < 144 {
            self.put_rev(0x30 + s as u32, 8)
        } else if s < 256 {
            self.put_rev(0x190 + (s as u32 - 144), 9)
        } else if s < 280 {
            self.put_rev(s as u32 - 256, 7)
        } else {
            self.put_rev(0xC0 + (s as u32 - 280), 8)
        }
    }
}

/// Raw deflate. level 0 = stored blocks, otherwise LZ77 + fixed Huffman.
pub fn deflate_raw(data: &[u8], level: u8) -> Vec<u8> {
    if level == 0 || data.is_empty() {
        let mut out = Vec::with_capacity(data.len() + data.len() / 65535 * 5 + 5);
        let chunks: Vec<&[u8]> = if data.is_empty() { vec![&[][..]] } else { data.chunks(65535).collect() };
        let n = chunks.len();
        for (i, c) in chunks.into_iter().enumerate() {
            out.push(if i + 1 == n { 1 } else { 0 });
            let l = c.len() as u16;
            out.extend_from_slice(&l.to_le_bytes());
            out.extend_from_slice(&(!l).to_le_bytes());
            out.extend_from_slice(c);
        }
        return out;
    }
    let mut w = BitWriter { out: Vec::with_capacity(data.len() / 2), bit: 0, n: 0 };
    w.put(1, 1); // final
    w.put(1, 2); // fixed huffman
    const HB: usize = 15;
    let mut head = vec![usize::MAX; 1 << HB];
    let mut prev = vec![usize::MAX; data.len()];
    let hash = |i: usize| -> usize {
        let v = (data[i] as u32) << 16 | (data[i + 1] as u32) << 8 | data[i + 2] as u32;
        (v.wrapping_mul(2654435761) >> (32 - HB)) as usize
    };
    let max_chain = if level >= 6 { 32 } else { 6 };
    let mut i = 0;
    while i < data.len() {
        let mut best_len = 0;
        let mut best_d = 0;
        if i + 3 <= data.len() {
            let h = hash(i);
            let mut cand = head[h];
            let mut chain = 0;
            while cand != usize::MAX && i - cand <= 32768 && chain < max_chain {
                let maxl = (data.len() - i).min(258);
                let mut l = 0;
                while l < maxl && data[cand + l] == data[i + l] {
                    l += 1;
                }
                if l > best_len {
                    best_len = l;
                    best_d = i - cand;
                    if l == maxl {
                        break;
                    }
                }
                cand = prev[cand];
                chain += 1;
            }
            prev[i] = head[h];
            head[h] = i;
        }
        if best_len >= 3 {
            let li = LBASE.iter().rposition(|&b| b as usize <= best_len).unwrap();
            let li = if best_len == 258 { 28 } else { li.min(27) };
            w.lit(257 + li);
            w.put((best_len - LBASE[li] as usize) as u32, LEXT[li] as u32);
            let di = DBASE.iter().rposition(|&b| b as usize <= best_d).unwrap();
            w.put_rev(di as u32, 5);
            w.put((best_d - DBASE[di] as usize) as u32, DEXT[di] as u32);
            for k in 1..best_len {
                let j = i + k;
                if j + 3 <= data.len() {
                    let h = hash(j);
                    prev[j] = head[h];
                    head[h] = j;
                }
            }
            i += best_len;
        } else {
            w.lit(data[i] as usize);
            i += 1;
        }
    }
    w.lit(256);
    w.flush();
    w.out
}

// ---------------------------------------------------------------- wrappers
pub fn gunzip(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 18 || data[0] != 0x1f || data[1] != 0x8b {
        return Err("not gzip".into());
    }
    let flg = data[3];
    let mut p = 10;
    if flg & 4 != 0 {
        let x = u16::from_le_bytes([data[p], data[p + 1]]) as usize;
        p += 2 + x;
    }
    if flg & 8 != 0 {
        while p < data.len() && data[p] != 0 {
            p += 1;
        }
        p += 1;
    }
    if flg & 16 != 0 {
        while p < data.len() && data[p] != 0 {
            p += 1;
        }
        p += 1;
    }
    if flg & 2 != 0 {
        p += 2;
    }
    let (out, _) = inflate_raw(&data[p.min(data.len())..])?;
    Ok(out)
}

pub fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    out.extend(deflate_raw(data, 6));
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

#[allow(dead_code)]
pub fn zlib_decompress(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 2 {
        return Err("zlib: too short".into());
    }
    Ok(inflate_raw(&data[2..])?.0)
}

#[allow(dead_code)]
pub fn zlib_compress(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x9c];
    out.extend(deflate_raw(data, 6));
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let mut d = Vec::new();
        for i in 0..20000u32 {
            d.extend_from_slice(format!("line {} hello world {}\n", i % 97, i * 7 % 13).as_bytes());
        }
        d.extend((0..5000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8));
        for lvl in [0u8, 1, 6] {
            let c = deflate_raw(&d, lvl);
            let (u, _) = inflate_raw(&c).unwrap();
            assert_eq!(u, d, "level {}", lvl);
        }
        assert_eq!(gunzip(&gzip(&d)).unwrap(), d);
        assert_eq!(zlib_decompress(&zlib_compress(&d)).unwrap(), d);
        assert_eq!(crc32(b"123456789"), 0xCBF43926);
    }
}
