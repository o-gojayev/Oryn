use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    Plain,
    Gzip,
    Bzip2,
    Xz,
    Zstd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    Zip,
    Tar(Codec),
    SevenZ,
}

const ENDS: [(&str, ArchiveKind); 13] = [
    (".zip", ArchiveKind::Zip),
    (".7z", ArchiveKind::SevenZ),
    (".tar", ArchiveKind::Tar(Codec::Plain)),
    (".tar.gz", ArchiveKind::Tar(Codec::Gzip)),
    (".tgz", ArchiveKind::Tar(Codec::Gzip)),
    (".tar.bz2", ArchiveKind::Tar(Codec::Bzip2)),
    (".tbz2", ArchiveKind::Tar(Codec::Bzip2)),
    (".tbz", ArchiveKind::Tar(Codec::Bzip2)),
    (".tar.xz", ArchiveKind::Tar(Codec::Xz)),
    (".txz", ArchiveKind::Tar(Codec::Xz)),
    (".tar.zst", ArchiveKind::Tar(Codec::Zstd)),
    (".tzst", ArchiveKind::Tar(Codec::Zstd)),
    (".tar.zstd", ArchiveKind::Tar(Codec::Zstd)),
];

fn ending(name: &str) -> Option<(usize, ArchiveKind)> {
    let bytes = name.as_bytes();
    ENDS.iter()
        .filter(|(end, _)| {
            bytes.len() > end.len()
                && bytes[bytes.len() - end.len()..].eq_ignore_ascii_case(end.as_bytes())
        })
        .max_by_key(|(end, _)| end.len())
        .map(|(end, kind)| (end.len(), *kind))
}

pub fn kind_of(name: &str) -> Option<ArchiveKind> {
    ending(name).map(|(_, kind)| kind)
}

pub fn stem_of(name: &str) -> &str {
    ending(name).map_or(name, |(len, _)| &name[..name.len() - len])
}

pub fn tar_stream(codec: Codec, file: File) -> io::Result<Box<dyn Read>> {
    let file = BufReader::with_capacity(256 * 1024, file);
    Ok(match codec {
        Codec::Plain => Box::new(file),
        Codec::Gzip => Box::new(flate2::bufread::MultiGzDecoder::new(file)),
        Codec::Bzip2 => Box::new(bzip2::bufread::MultiBzDecoder::new(file)),
        Codec::Xz => Box::new(lzma_rust2::XzReader::new_mem_limit(
            file,
            true,
            XZ_READ_LIMIT_KB,
        )),
        Codec::Zstd => Box::new(zstd::stream::read::Decoder::with_buffer(file)?),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    Zip,
    TarGz,
    TarXz,
    TarZst,
}

impl Format {
    pub const ALL: [Format; 4] = [Format::Zip, Format::TarGz, Format::TarXz, Format::TarZst];

    pub fn extension(self) -> &'static str {
        match self {
            Format::Zip => ".zip",
            Format::TarGz => ".tar.gz",
            Format::TarXz => ".tar.xz",
            Format::TarZst => ".tar.zst",
        }
    }

    pub fn codec(self) -> Option<Codec> {
        match self {
            Format::Zip => None,
            Format::TarGz => Some(Codec::Gzip),
            Format::TarXz => Some(Codec::Xz),
            Format::TarZst => Some(Codec::Zstd),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Zip => "ZIP",
            Format::TarGz => "TAR.GZ",
            Format::TarXz => "TAR.XZ",
            Format::TarZst => "TAR.ZST",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Level {
    Fast,
    #[default]
    Normal,
    Best,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Fast, Level::Normal, Level::Best];

    pub fn label(self) -> &'static str {
        match self {
            Level::Fast => "Fast",
            Level::Normal => "Normal",
            Level::Best => "Smallest",
        }
    }

    pub fn preset(self) -> u32 {
        match self {
            Level::Fast => 1,
            Level::Normal => 6,
            Level::Best => 9,
        }
    }

    fn zstd(self) -> i32 {
        match self {
            Level::Fast => 1,
            Level::Normal => 3,
            Level::Best => 19,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Packing {
    pub format: Format,
    pub level: Level,
}

pub(crate) trait Finish: Write {
    fn finish(self: Box<Self>) -> io::Result<()>;
}

impl<W: Write> Finish for BufWriter<W> {
    fn finish(mut self: Box<Self>) -> io::Result<()> {
        self.flush()
    }
}

impl<W: Write> Finish for bzip2::write::BzEncoder<W> {
    fn finish(self: Box<Self>) -> io::Result<()> {
        (*self).finish()?.flush()
    }
}

impl<W: Write> Finish for flate2::write::GzEncoder<W> {
    fn finish(self: Box<Self>) -> io::Result<()> {
        (*self).finish()?.flush()
    }
}

impl<W: Write> Finish for lzma_rust2::XzWriterMt<W> {
    fn finish(self: Box<Self>) -> io::Result<()> {
        (*self).finish()?.flush()
    }
}

impl<W: Write> Finish for zstd::stream::write::Encoder<'static, W> {
    fn finish(self: Box<Self>) -> io::Result<()> {
        (*self).finish()?.flush()
    }
}

const XZ_READ_LIMIT_KB: u32 = 256 * 1024;
const XZ_MEMORY: u64 = 1024 * 1024 * 1024;

fn workers() -> u32 {
    std::thread::available_parallelism().map_or(1, |n| n.get() as u32)
}

pub(crate) fn tar_encoder(codec: Codec, level: Level, file: File) -> io::Result<Box<dyn Finish>> {
    let out = BufWriter::with_capacity(256 * 1024, file);
    Ok(match codec {
        Codec::Plain => Box::new(out),
        Codec::Bzip2 => Box::new(bzip2::write::BzEncoder::new(
            out,
            bzip2::Compression::new(level.preset()),
        )),
        Codec::Gzip => Box::new(flate2::write::GzEncoder::new(
            out,
            flate2::Compression::new(level.preset()),
        )),
        Codec::Xz => {
            let mut options = lzma_rust2::XzOptions::with_preset(level.preset());
            let dict = u64::from(options.lzma_options.dict_size);
            options.set_block_size(std::num::NonZeroU64::new(dict * 3));
            let per_worker = dict * 12;
            let fit = (XZ_MEMORY / per_worker).clamp(1, 8) as u32;
            Box::new(lzma_rust2::XzWriterMt::new(
                out,
                options,
                workers().min(fit),
            )?)
        }
        Codec::Zstd => {
            let mut encoder = zstd::stream::write::Encoder::new(out, level.zstd())?;
            encoder.multithread(workers().min(8))?;
            encoder.include_checksum(true)?;
            Box::new(encoder)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ending_names_its_kind_in_any_case() {
        assert_eq!(kind_of("a.zip"), Some(ArchiveKind::Zip));
        assert_eq!(kind_of("A.7Z"), Some(ArchiveKind::SevenZ));
        assert_eq!(kind_of("a.tar"), Some(ArchiveKind::Tar(Codec::Plain)));
        assert_eq!(kind_of("a.TAR.GZ"), Some(ArchiveKind::Tar(Codec::Gzip)));
        assert_eq!(kind_of("a.tgz"), Some(ArchiveKind::Tar(Codec::Gzip)));
        assert_eq!(kind_of("a.tar.bz2"), Some(ArchiveKind::Tar(Codec::Bzip2)));
        assert_eq!(kind_of("a.tbz"), Some(ArchiveKind::Tar(Codec::Bzip2)));
        assert_eq!(kind_of("a.tbz2"), Some(ArchiveKind::Tar(Codec::Bzip2)));
        assert_eq!(kind_of("a.tar.xz"), Some(ArchiveKind::Tar(Codec::Xz)));
        assert_eq!(kind_of("a.txz"), Some(ArchiveKind::Tar(Codec::Xz)));
        assert_eq!(kind_of("a.tar.zst"), Some(ArchiveKind::Tar(Codec::Zstd)));
        assert_eq!(kind_of("a.tzst"), Some(ArchiveKind::Tar(Codec::Zstd)));
        assert_eq!(kind_of("a.tar.zstd"), Some(ArchiveKind::Tar(Codec::Zstd)));
        assert_eq!(kind_of("a.gz"), None);
        assert_eq!(kind_of(".zip"), None);
        assert_eq!(kind_of("notes.txt"), None);
    }

    #[test]
    fn the_stem_drops_the_whole_archive_ending() {
        assert_eq!(stem_of("photos.tar.zst"), "photos");
        assert_eq!(stem_of("photos.TAR.XZ"), "photos");
        assert_eq!(stem_of("pack.7z"), "pack");
        assert_eq!(stem_of("notes.txt"), "notes.txt");
    }

    #[test]
    fn formats_and_levels_have_names() {
        let labels: Vec<_> = Format::ALL.iter().map(|f| f.label()).collect();
        assert_eq!(labels, ["ZIP", "TAR.GZ", "TAR.XZ", "TAR.ZST"]);
        let ends: Vec<_> = Format::ALL.iter().map(|f| f.extension()).collect();
        assert_eq!(ends, [".zip", ".tar.gz", ".tar.xz", ".tar.zst"]);
        let levels: Vec<_> = Level::ALL.iter().map(|l| l.label()).collect();
        assert_eq!(levels, ["Fast", "Normal", "Smallest"]);
        assert_eq!(Packing::default().format, Format::Zip);
        assert_eq!(Packing::default().level, Level::Normal);
    }
}
