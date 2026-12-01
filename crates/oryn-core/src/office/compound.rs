use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::services::ServiceResult;

const MAX_STREAM_BYTES: u64 = 64 * 1024 * 1024;

const CP1252_HIGH: [char; 32] = [
    '\u{20ac}', '\u{81}', '\u{201a}', '\u{192}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2c6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8d}', '\u{17d}', '\u{8f}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2dc}', '\u{2122}', '\u{161}', '\u{203a}', '\u{153}', '\u{9d}', '\u{17e}', '\u{178}',
];

pub struct Compound {
    file: cfb::CompoundFile<File>,
    limit: u64,
}

impl Compound {
    pub fn open(path: &Path) -> ServiceResult<Self> {
        let file = cfb::open(path)
            .map_err(|e| anyhow::anyhow!("not a readable Office 97-2003 file: {e}"))?;
        Ok(Self {
            file,
            limit: MAX_STREAM_BYTES,
        })
    }

    pub fn has(&self, name: &str) -> bool {
        self.file.exists(name)
    }

    pub fn stream(&mut self, name: &str) -> Option<Vec<u8>> {
        let stream = self.file.open_stream(name).ok()?;
        if stream.len() > self.limit {
            return None;
        }
        let mut buf = Vec::new();
        stream.take(self.limit).read_to_end(&mut buf).ok()?;
        Some(buf)
    }
}

pub fn sniff(path: &Path) -> [u8; 8] {
    let mut head = [0u8; 8];
    if let Ok(mut f) = File::open(path) {
        let _ = f.read(&mut head);
    }
    head
}

pub fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

pub fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

pub fn cp1252(byte: u8) -> char {
    match byte {
        0x80..=0x9f => CP1252_HIGH[(byte - 0x80) as usize],
        b => b as char,
    }
}

pub fn utf16(bytes: &[u8]) -> String {
    let (pairs, _) = bytes.as_chunks::<2>();
    let units: Vec<u16> = pairs.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
pub mod tests {
    use std::io::Write;

    use super::*;

    pub fn compound_file(path: &Path, streams: &[(&str, &[u8])]) {
        let mut file = cfb::create(path).unwrap();
        for (name, data) in streams {
            let mut s = file.create_stream(name).unwrap();
            s.write_all(data).unwrap();
        }
        file.flush().unwrap();
    }

    #[test]
    fn reads_named_streams_and_skips_missing_ones() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.doc");
        compound_file(&path, &[("Data", b"hello")]);
        let mut c = Compound::open(&path).unwrap();
        assert_eq!(c.stream("Data").unwrap(), b"hello");
        assert!(c.stream("Missing").is_none());
        assert_eq!(&sniff(&path)[..4], &[0xd0, 0xcf, 0x11, 0xe0]);
    }

    #[test]
    fn refuses_files_that_are_not_compound() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.doc");
        std::fs::write(&path, b"text").unwrap();
        let err = Compound::open(&path).err().unwrap().to_string();
        assert!(err.contains("Office 97-2003"), "got: {err}");
        assert_eq!(sniff(&dir.path().join("gone")), [0u8; 8]);
    }

    #[test]
    fn decodes_numbers_and_text_safely() {
        let data = [1u8, 2, 3, 4, 5];
        assert_eq!(u16_at(&data, 0), Some(0x0201));
        assert_eq!(u32_at(&data, 1), Some(0x05040302));
        assert_eq!(u16_at(&data, 4), None);
        assert_eq!(u32_at(&data, usize::MAX), None);
        assert_eq!(cp1252(0x41), 'A');
        assert_eq!(cp1252(0x93), '\u{201c}');
        assert_eq!(cp1252(0xe9), '\u{e9}');
        assert_eq!(utf16(&[0x48, 0, 0x69, 0]), "Hi");
    }

    #[test]
    fn streams_over_the_limit_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.doc");
        compound_file(&path, &[("Data", b"hello")]);
        let mut c = Compound::open(&path).unwrap();
        c.limit = 4;
        assert!(c.stream("Data").is_none());
    }
}
