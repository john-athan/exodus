//! A zip archive read from memory: the central directory, stored and deflated entries, checked
//! against their CRC-32. No ZIP64, no encryption, no other methods: those are refused with
//! their name. Every size the archive states is checked against a limit before anything is
//! allocated for it.

/// Most entries read from one archive.
const MAX_ENTRIES: usize = 20_000;

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    method: u16,
    crc: u32,
    comp: usize,
    size: usize,
    local: usize,
}

#[derive(Debug)]
pub struct Zip<'a> {
    data: &'a [u8],
    pub entries: Vec<Entry>,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

const CRC_TABLE: [u32; 256] = {
    let mut t = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
};

/// CRC-32 (IEEE) of `data`.
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = CRC_TABLE[usize::from((c as u8) ^ b)] ^ (c >> 8);
    }
    !c
}

impl<'a> Zip<'a> {
    pub fn open(data: &'a [u8]) -> Result<Zip<'a>, String> {
        let bad = || "this is not a zip archive (or it is damaged)".to_string();
        if data.len() < 22 || !data.starts_with(b"PK") {
            return Err(bad());
        }
        // The end record sits within the last 64 KiB (its comment is at most that long).
        let lo = data.len().saturating_sub(22 + 65_535);
        let eocd = (lo..=data.len() - 22)
            .rev()
            .find(|&i| data[i..].starts_with(&[0x50, 0x4B, 0x05, 0x06]))
            .ok_or_else(bad)?;
        let count = usize::from(u16_at(data, eocd + 10).ok_or_else(bad)?);
        let cd_size = u32_at(data, eocd + 12).ok_or_else(bad)?;
        let cd_off = u32_at(data, eocd + 16).ok_or_else(bad)?;
        if count == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_off == 0xFFFF_FFFF {
            return Err("this archive uses ZIP64, which ordinate does not read".into());
        }
        if count > MAX_ENTRIES {
            return Err(format!(
                "the archive lists {count} files, more than the {MAX_ENTRIES} read"
            ));
        }
        let (cd_off, cd_size) = (cd_off as usize, cd_size as usize);
        if cd_off.checked_add(cd_size).is_none_or(|e| e > data.len()) {
            return Err(bad());
        }
        let mut entries = Vec::with_capacity(count);
        let mut at = cd_off;
        for _ in 0..count {
            if u32_at(data, at) != Some(0x0201_4B50) {
                return Err(bad());
            }
            let flags = u16_at(data, at + 8).ok_or_else(bad)?;
            let method = u16_at(data, at + 10).ok_or_else(bad)?;
            let crc = u32_at(data, at + 16).ok_or_else(bad)?;
            let comp = u32_at(data, at + 20).ok_or_else(bad)? as usize;
            let size = u32_at(data, at + 24).ok_or_else(bad)? as usize;
            let (n, x, c) = (
                usize::from(u16_at(data, at + 28).ok_or_else(bad)?),
                usize::from(u16_at(data, at + 30).ok_or_else(bad)?),
                usize::from(u16_at(data, at + 32).ok_or_else(bad)?),
            );
            let local = u32_at(data, at + 42).ok_or_else(bad)? as usize;
            let name = data.get(at + 46..at + 46 + n).ok_or_else(bad)?;
            let name = String::from_utf8_lossy(name).into_owned();
            if flags & 1 != 0 {
                return Err(format!(
                    "{name} is encrypted: ordinate does not read encrypted archives"
                ));
            }
            entries.push(Entry {
                name,
                method,
                crc,
                comp,
                size,
                local,
            });
            at += 46 + n + x + c;
        }
        Ok(Zip { data, entries })
    }

    pub fn find(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// The bytes of `e`, at most `max` of them.
    pub fn read(&self, e: &Entry, max: usize) -> Result<Vec<u8>, String> {
        let bad = || format!("{} is damaged inside the archive", e.name);
        if e.size > max {
            return Err(format!(
                "{} holds {} MiB, more than the {} MiB read",
                e.name,
                e.size >> 20,
                max >> 20
            ));
        }
        if u32_at(self.data, e.local) != Some(0x0403_4B50) {
            return Err(bad());
        }
        let n = usize::from(u16_at(self.data, e.local + 26).ok_or_else(bad)?);
        let x = usize::from(u16_at(self.data, e.local + 28).ok_or_else(bad)?);
        let start = e.local + 30 + n + x;
        let raw = start
            .checked_add(e.comp)
            .and_then(|end| self.data.get(start..end))
            .ok_or_else(bad)?;
        let out = match e.method {
            0 => raw.to_vec(),
            8 => ordinate_opj::inflate_raw(raw, e.size.min(max))
                .map_err(|m| format!("{}: {m}", e.name))?,
            m => {
                return Err(format!(
                    "{} is compressed with method {m}, which ordinate does not read",
                    e.name
                ));
            }
        };
        if out.len() != e.size || crc32(&out) != e.crc {
            return Err(bad());
        }
        Ok(out)
    }
}

/// A zip archive of stored (uncompressed) entries: for tests, fixtures and scripts, which build
/// the small workbooks they import.
pub fn write_stored(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cd = Vec::new();
    for (name, body) in files {
        let off = out.len() as u32;
        let crc = crc32(body);
        let head = |v: &mut Vec<u8>, central: bool| {
            v.extend(if central {
                [0x50, 0x4B, 1, 2]
            } else {
                [0x50, 0x4B, 3, 4]
            });
            if central {
                v.extend([20, 0]);
            }
            v.extend([20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            v.extend(crc.to_le_bytes());
            v.extend((body.len() as u32).to_le_bytes());
            v.extend((body.len() as u32).to_le_bytes());
            v.extend((name.len() as u16).to_le_bytes());
            v.extend([0, 0]);
            if central {
                v.extend([0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
                v.extend(off.to_le_bytes());
            }
            v.extend(name.as_bytes());
        };
        head(&mut out, false);
        out.extend(*body);
        head(&mut cd, true);
    }
    let cd_off = out.len() as u32;
    out.extend(&cd);
    out.extend([0x50, 0x4B, 5, 6, 0, 0, 0, 0]);
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((cd.len() as u32).to_le_bytes());
    out.extend(cd_off.to_le_bytes());
    out.extend([0, 0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_of_a_known_string() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn stored_entries_read_back() {
        let z = write_stored(&[("a.txt", b"hello"), ("dir/b.xml", b"<x/>")]);
        let zip = Zip::open(&z).unwrap();
        assert_eq!(zip.entries.len(), 2);
        let e = zip.find("dir/b.xml").unwrap();
        assert_eq!(zip.read(e, 100).unwrap(), b"<x/>");
        assert!(
            zip.read(zip.find("a.txt").unwrap(), 3)
                .unwrap_err()
                .contains("more than")
        );
    }

    #[test]
    fn a_flipped_byte_fails_the_checksum() {
        let mut z = write_stored(&[("a.txt", b"hello")]);
        z[35] ^= 1;
        let zip = Zip::open(&z).unwrap();
        assert!(zip.read(&zip.entries[0].clone(), 100).is_err());
    }

    #[test]
    fn garbage_and_unsupported_archives_are_refused() {
        assert!(Zip::open(b"not a zip at all, certainly not").is_err());
        assert!(Zip::open(b"PK").is_err());
        let mut z = write_stored(&[("a", b"x")]);
        // Encryption flag in the central directory.
        let cd = z.windows(4).position(|w| w == [0x50, 0x4B, 1, 2]).unwrap();
        z[cd + 8] = 1;
        assert!(Zip::open(&z).unwrap_err().contains("encrypted"));
    }
}
