//! A Compound File Binary (OLE2) reader: the container of legacy Office files (`.xls`). The
//! header, the FAT with its extra DIFAT sectors, the mini FAT and mini stream, the directory
//! tree, 512 and 4096 byte sectors. Files are untrusted: every count and chain taken from the
//! file is checked against the file's own length before anything is allocated, and a chain
//! that loops or runs out of the file is refused with a reason.

/// The first eight bytes of every compound file.
pub const MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
/// The most one stream may hold.
const MAX_STREAM: usize = 512 << 20;
/// The most directory entries read (128 bytes each).
const MAX_ENTRIES: usize = 1 << 18;

const MAX_REG: u32 = 0xFFFF_FFFA;
const NO_STREAM: u32 = 0xFFFF_FFFF;
const HEADER_FAT_IDS: usize = 109;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// A set of small numbers, to see a chain come back to a sector it has visited.
struct Seen(Vec<u64>);

impl Seen {
    fn new(n: usize) -> Seen {
        Seen(vec![0; n / 64 + 1])
    }

    /// Adds `i`; false when it was there already or does not fit.
    fn insert(&mut self, i: usize) -> bool {
        let Some(w) = self.0.get_mut(i / 64) else {
            return false;
        };
        let bit = 1u64 << (i % 64);
        let fresh = *w & bit == 0;
        *w |= bit;
        fresh
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    /// 1 storage, 2 stream, 5 root.
    pub kind: u8,
    left: u32,
    right: u32,
    child: u32,
    start: u32,
    size: u64,
}

#[derive(Debug)]
pub struct Cfb<'a> {
    data: &'a [u8],
    ssz: usize,
    /// Sectors the file holds past its header.
    sectors: u64,
    fat: Vec<u32>,
    minifat: Vec<u32>,
    cutoff: u64,
    pub entries: Vec<Entry>,
}

impl<'a> Cfb<'a> {
    pub fn open(data: &'a [u8]) -> Result<Cfb<'a>, String> {
        let bad = |what: &str| format!("not a readable compound file: {what}");
        if data.len() < 512 || data[..8] != MAGIC {
            return Err(bad("no header"));
        }
        if u16_at(data, 28) != Some(0xFFFE) {
            return Err(bad("big-endian byte order"));
        }
        let ssz = match u16_at(data, 30) {
            Some(9) => 512usize,
            Some(12) => 4096,
            _ => return Err(bad("sector size is neither 512 nor 4096 bytes")),
        };
        if u16_at(data, 32) != Some(6) {
            return Err(bad("mini sector size is not 64 bytes"));
        }
        if data.len() < ssz {
            return Err(bad("the file ends inside its header"));
        }
        let sectors = (data.len().div_ceil(ssz) - 1) as u64;
        let field = |at| u32_at(data, at).unwrap_or(0);
        let (nfat, first_dir, cutoff) = (field(44), field(48), field(56));
        let (first_mini, nmini, first_difat, ndifat) = (field(60), field(64), field(68), field(72));
        if u64::from(nfat) > sectors || u64::from(ndifat) > sectors || u64::from(nmini) > sectors {
            return Err(bad("more FAT sectors than the file holds"));
        }
        let mut me = Cfb {
            data,
            ssz,
            sectors,
            fat: Vec::new(),
            minifat: Vec::new(),
            cutoff: u64::from(cutoff),
            entries: Vec::new(),
        };
        // The FAT sectors: 109 ids in the header, then the DIFAT sectors.
        let mut ids: Vec<u32> = Vec::new();
        for i in 0..HEADER_FAT_IDS {
            let id = field(76 + 4 * i);
            if id >= MAX_REG {
                break;
            }
            ids.push(id);
        }
        let mut next = first_difat;
        for _ in 0..ndifat {
            if next >= MAX_REG {
                break;
            }
            let s = me
                .sector(next)
                .ok_or_else(|| bad("a DIFAT sector is cut off"))?;
            let n = ssz / 4 - 1;
            for i in 0..n {
                let id = u32_at(s, 4 * i).unwrap_or(MAX_REG);
                if id < MAX_REG {
                    ids.push(id);
                }
            }
            next = u32_at(s, 4 * n).unwrap_or(MAX_REG);
        }
        ids.truncate(nfat as usize);
        if ids.is_empty() {
            return Err(bad("no FAT"));
        }
        let mut fat = Vec::with_capacity(ids.len() * (ssz / 4));
        for id in ids {
            let s = me
                .sector(id)
                .ok_or_else(|| bad("a FAT sector is cut off"))?;
            fat.extend(s.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)));
        }
        me.fat = fat;
        let dir = me.chain_bytes(first_dir, None, MAX_ENTRIES * 128)?;
        me.entries = dir
            .as_chunks::<128>()
            .0
            .iter()
            .map(|e| {
                let len = usize::from(u16_at(e.as_slice(), 64).unwrap_or(0)).min(64);
                let units: Vec<u16> = e[..len.saturating_sub(2) & !1]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| u16::from_le_bytes(*c))
                    .collect();
                Entry {
                    name: String::from_utf16_lossy(&units),
                    kind: e[66],
                    left: u32_at(e, 68).unwrap_or(NO_STREAM),
                    right: u32_at(e, 72).unwrap_or(NO_STREAM),
                    child: u32_at(e, 76).unwrap_or(NO_STREAM),
                    start: u32_at(e, 116).unwrap_or(MAX_REG),
                    size: u64::from(u32_at(e, 120).unwrap_or(0))
                        | u64::from(u32_at(e, 124).unwrap_or(0)) << 32,
                }
            })
            .collect();
        if me.entries.first().map(|e| e.kind) != Some(5) {
            return Err(bad("no root entry"));
        }
        if nmini > 0 && first_mini < MAX_REG {
            let b = me.chain_bytes(first_mini, Some(nmini as usize * ssz), MAX_STREAM)?;
            me.minifat = b
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| u32::from_le_bytes(*c))
                .collect();
        }
        Ok(me)
    }

    /// The bytes of sector `id`; a last sector the file cuts short is given as far as it goes.
    fn sector(&self, id: u32) -> Option<&'a [u8]> {
        if id >= MAX_REG || u64::from(id) >= self.sectors {
            return None;
        }
        let at = (id as usize).checked_add(1)?.checked_mul(self.ssz)?;
        let end = at.saturating_add(self.ssz).min(self.data.len());
        self.data.get(at..end)
    }

    /// The bytes of the FAT chain from `start`, at most `want` of them when given. Taking more
    /// steps than the file has sectors means the chain loops.
    fn chain_bytes(&self, start: u32, want: Option<usize>, cap: usize) -> Result<Vec<u8>, String> {
        let want = want.unwrap_or(usize::MAX);
        if want > cap && want != usize::MAX {
            return Err(format!("a stream of {want} bytes is more than is read"));
        }
        let mut out: Vec<u8> = Vec::new();
        let mut seen = Seen::new(self.sectors as usize);
        let mut s = start;
        while s < MAX_REG && out.len() < want {
            if !seen.insert(s as usize) {
                return Err("a sector chain loops".into());
            }
            let b = self
                .sector(s)
                .ok_or("a sector chain leaves the file: the file is cut off or damaged")?;
            out.extend_from_slice(b);
            if out.len() > cap {
                return Err("a stream is larger than is read".into());
            }
            s = *self
                .fat
                .get(s as usize)
                .ok_or("a sector chain leaves the FAT")?;
        }
        if want != usize::MAX {
            if out.len() < want {
                return Err("a stream is shorter than its size says".into());
            }
            out.truncate(want);
        }
        Ok(out)
    }

    /// The root's stream called `name` (any case), by walking the directory tree.
    pub fn find(&self, name: &str) -> Option<&Entry> {
        let mut stack = vec![self.entries.first()?.child];
        let mut seen = 0usize;
        while let Some(id) = stack.pop() {
            let Some(e) = self.entries.get(id as usize).filter(|_| id != NO_STREAM) else {
                continue;
            };
            seen += 1;
            if seen > self.entries.len() {
                return None;
            }
            if e.kind == 2 && e.name.eq_ignore_ascii_case(name) {
                return Some(e);
            }
            stack.push(e.left);
            stack.push(e.right);
        }
        None
    }

    /// The bytes of the root's stream `name`, or `None` when there is none.
    pub fn stream(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(e) = self.find(name) else {
            return Ok(None);
        };
        let size = if self.ssz == 512 {
            e.size & 0xFFFF_FFFF
        } else {
            e.size
        };
        if size > MAX_STREAM as u64 {
            return Err(format!(
                "the stream {name} is {} MiB, more than is read",
                size >> 20
            ));
        }
        let size = size as usize;
        if size as u64 >= self.cutoff {
            return self.chain_bytes(e.start, Some(size), MAX_STREAM).map(Some);
        }
        // A short stream lives in the mini stream, the root entry's own data in 64 byte pieces.
        let root = &self.entries[0];
        let rsize = usize::try_from(root.size)
            .ok()
            .filter(|&n| n <= MAX_STREAM)
            .ok_or("the mini stream is larger than is read")?;
        let mini = self.chain_bytes(root.start, Some(rsize), MAX_STREAM)?;
        let mut seen = Seen::new(self.minifat.len());
        let (mut out, mut s) = (Vec::new(), e.start);
        while s < MAX_REG && out.len() < size {
            if !seen.insert(s as usize) {
                return Err("a mini sector chain loops".into());
            }
            let at = (s as usize).saturating_mul(64);
            let b = mini
                .get(at..at + 64)
                .ok_or("a mini sector chain leaves the mini stream")?;
            out.extend_from_slice(b);
            s = *self
                .minifat
                .get(s as usize)
                .ok_or("a mini sector chain leaves the mini FAT")?;
        }
        if out.len() < size {
            return Err("a stream is shorter than its size says".into());
        }
        out.truncate(size);
        Ok(Some(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put32(v: &mut [u8], at: usize, x: u32) {
        v[at..at + 4].copy_from_slice(&x.to_le_bytes());
    }

    /// A compound file holding `streams`: those under 4096 bytes in the mini stream, the rest
    /// in FAT sectors, with as many DIFAT sectors as the FAT needs.
    fn build(shift: u16, streams: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let ssz = 1usize << shift;
        let per = ssz / 4;
        let mut mini: Vec<u8> = Vec::new();
        let mut minifat: Vec<u32> = Vec::new();
        // Per stream: (start, size, is_mini); data sectors are numbered from 0 below.
        let mut starts = Vec::new();
        let mut data_secs = 0usize;
        let mut big: Vec<(usize, &Vec<u8>)> = Vec::new();
        for (_, d) in streams {
            if d.len() < 4096 {
                let first = minifat.len();
                let n = d.len().div_ceil(64).max(1);
                for k in 0..n {
                    minifat.push(if k + 1 == n {
                        0xFFFF_FFFE
                    } else {
                        (first + k + 1) as u32
                    });
                }
                mini.extend_from_slice(d);
                mini.resize(minifat.len() * 64, 0);
                starts.push(first);
            } else {
                starts.push(data_secs);
                data_secs += d.len().div_ceil(ssz);
                big.push((starts[starts.len() - 1], d));
            }
        }
        let ms = mini.len().div_ceil(ssz);
        let mf = (minifat.len() * 4).div_ceil(ssz);
        let dir = ((streams.len() + 1) * 128).div_ceil(ssz);
        let body = data_secs + ms + mf + dir;
        let mut f = 1usize;
        let d = loop {
            let d = if f > 109 {
                (f - 109).div_ceil(per - 1)
            } else {
                0
            };
            if f * per >= body + f + d {
                break d;
            }
            f += 1;
        };
        let total = body + f + d;
        let (ms0, mf0, dir0, fat0, dif0) = (
            data_secs,
            data_secs + ms,
            data_secs + ms + mf,
            body,
            body + f,
        );
        let mut fat = vec![0xFFFF_FFFFu32; f * per];
        let chain = |fat: &mut Vec<u32>, a: usize, n: usize| {
            for k in 0..n {
                fat[a + k] = if k + 1 == n {
                    0xFFFF_FFFE
                } else {
                    (a + k + 1) as u32
                };
            }
        };
        for (a, dd) in &big {
            chain(&mut fat, *a, dd.len().div_ceil(ssz));
        }
        chain(&mut fat, ms0, ms);
        chain(&mut fat, mf0, mf);
        chain(&mut fat, dir0, dir);
        for k in 0..f {
            fat[fat0 + k] = 0xFFFF_FFFD;
        }
        for k in 0..d {
            fat[dif0 + k] = 0xFFFF_FFFC;
        }
        let mut out = vec![0u8; ssz * (1 + total)];
        out[..8].copy_from_slice(&MAGIC);
        out[26] = if ssz == 512 { 3 } else { 4 };
        out[28] = 0xFE;
        out[29] = 0xFF;
        out[30] = shift as u8;
        out[32] = 6;
        put32(&mut out, 44, f as u32);
        put32(&mut out, 48, dir0 as u32);
        put32(&mut out, 56, 4096);
        put32(&mut out, 60, if mf > 0 { mf0 as u32 } else { 0xFFFF_FFFE });
        put32(&mut out, 64, mf as u32);
        put32(&mut out, 68, if d > 0 { dif0 as u32 } else { 0xFFFF_FFFE });
        put32(&mut out, 72, d as u32);
        for k in 0..109 {
            put32(
                &mut out,
                76 + 4 * k,
                if k < f {
                    (fat0 + k) as u32
                } else {
                    0xFFFF_FFFF
                },
            );
        }
        for k in 0..d {
            let base = (1 + dif0 + k) * ssz;
            for j in 0..per - 1 {
                let idx = 109 + k * (per - 1) + j;
                put32(
                    &mut out,
                    base + 4 * j,
                    if idx < f {
                        (fat0 + idx) as u32
                    } else {
                        0xFFFF_FFFF
                    },
                );
            }
            put32(
                &mut out,
                base + 4 * (per - 1),
                if k + 1 < d {
                    (dif0 + k + 1) as u32
                } else {
                    0xFFFF_FFFE
                },
            );
        }
        for (k, v) in fat.iter().enumerate() {
            put32(&mut out, (1 + fat0 + k / per) * ssz + 4 * (k % per), *v);
        }
        for (a, dd) in &big {
            out[(1 + a) * ssz..(1 + a) * ssz + dd.len()].copy_from_slice(dd);
        }
        out[(1 + ms0) * ssz..(1 + ms0) * ssz + mini.len()].copy_from_slice(&mini);
        for (k, v) in minifat.iter().enumerate() {
            put32(&mut out, (1 + mf0) * ssz + 4 * k, *v);
        }
        let entry = |out: &mut Vec<u8>,
                     i: usize,
                     name: &str,
                     kind: u8,
                     start: u32,
                     size: u32,
                     right: u32,
                     child: u32| {
            let at = (1 + dir0) * ssz + i * 128;
            let units: Vec<u16> = name.encode_utf16().collect();
            for (k, u) in units.iter().enumerate() {
                out[at + 2 * k..at + 2 * k + 2].copy_from_slice(&u.to_le_bytes());
            }
            out[at + 64..at + 66].copy_from_slice(&((units.len() as u16 + 1) * 2).to_le_bytes());
            out[at + 66] = kind;
            put32(out, at + 68, 0xFFFF_FFFF);
            put32(out, at + 72, right);
            put32(out, at + 76, child);
            put32(out, at + 116, start);
            put32(out, at + 120, size);
        };
        let root_start = if ms > 0 { ms0 as u32 } else { 0xFFFF_FFFE };
        entry(
            &mut out,
            0,
            "Root Entry",
            5,
            root_start,
            mini.len() as u32,
            0xFFFF_FFFF,
            1,
        );
        for (i, (name, dd)) in streams.iter().enumerate() {
            let right = if i + 1 < streams.len() {
                i as u32 + 2
            } else {
                0xFFFF_FFFF
            };
            entry(
                &mut out,
                i + 1,
                name,
                2,
                starts[i] as u32,
                dd.len() as u32,
                right,
                0xFFFF_FFFF,
            );
        }
        out
    }

    fn pattern(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + i / 256) as u8).collect()
    }

    #[test]
    fn small_and_large_streams_in_both_sector_sizes() {
        for shift in [9u16, 12] {
            let streams = [
                ("Small", pattern(100)),
                ("Workbook", pattern(10_000)),
                ("Other", pattern(4095)),
            ];
            let b = build(shift, &streams);
            let c = Cfb::open(&b).unwrap();
            for (n, d) in &streams {
                assert_eq!(
                    c.stream(&n.to_lowercase()).unwrap().as_deref(),
                    Some(&d[..])
                );
            }
            assert_eq!(c.stream("missing").unwrap(), None);
        }
    }

    #[test]
    fn a_fat_longer_than_the_header_lists_goes_on_in_difat_sectors() {
        // 7.4 MB in 512 byte sectors needs 113 FAT sectors, 109 fit in the header.
        let big = pattern(7_400_000);
        let b = build(9, &[("Workbook", big.clone())]);
        assert_eq!(u32_at(&b, 72), Some(1));
        let c = Cfb::open(&b).unwrap();
        assert!(c.stream("Workbook").unwrap().unwrap() == big);
    }

    #[test]
    fn damaged_files_are_refused_with_a_reason() {
        let ok = build(9, &[("Workbook", pattern(9000)), ("S", pattern(70))]);
        // A chain that points back into itself.
        let mut looped = ok.clone();
        let c = Cfb::open(&ok).unwrap();
        let start = c.find("Workbook").unwrap().start as usize;
        let fat0 = u32_at(&ok, 76).unwrap() as usize;
        put32(
            &mut looped,
            (1 + fat0) * 512 + 4 * (start + 1),
            start as u32,
        );
        let l = Cfb::open(&looped).unwrap();
        assert!(l.stream("Workbook").unwrap_err().contains("loops"));
        // Cut off: the stream or the directory runs out of file.
        for n in [600, 2000, ok.len() / 2, ok.len() - 600] {
            let r = Cfb::open(&ok[..n]).and_then(|c| c.stream("Workbook"));
            assert!(r.is_err(), "{n}");
        }
        // A stream that claims more than the file has.
        let mut huge = ok.clone();
        let at = (1 + u32_at(&ok, 48).unwrap() as usize) * 512 + 128 + 120;
        put32(&mut huge, at, 0x7000_0000);
        let h = Cfb::open(&huge).unwrap();
        assert!(h.stream("Workbook").is_err());
        // A FAT sector count past the file.
        let mut many = ok.clone();
        put32(&mut many, 44, 0x7FFF_FFFF);
        assert!(Cfb::open(&many).is_err());
    }

    #[test]
    fn what_is_not_a_compound_file_is_refused() {
        assert!(Cfb::open(b"short").is_err());
        let mut h = vec![0u8; 512];
        h[..8].copy_from_slice(&MAGIC);
        assert!(Cfb::open(&h).unwrap_err().contains("byte order"));
        h[28] = 0xFE;
        h[29] = 0xFF;
        h[30] = 9;
        h[32] = 6;
        assert!(Cfb::open(&h).unwrap_err().contains("FAT"));
    }
}
