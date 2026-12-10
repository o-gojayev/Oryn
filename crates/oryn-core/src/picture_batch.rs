use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageError, ImageReader, Limits};
use parking_lot::{Condvar, Mutex};
use serde_json::json;

use crate::batch::BatchReport;
use crate::format::plural;
use crate::fs_safe::free_work_name;
use crate::no_replace::rename_to_free_name;
use crate::services::fs_transfer::sink::ProgressSink;
use crate::services::fs_transfer::OverwritePolicy;
use crate::ui::rename::numbered_name;
use crate::undo::Change;

const MAX_SIDE: u32 = 32_768;
const MAX_ALLOC: u64 = 512 * 1024 * 1024;
const MAX_WORKERS: usize = 8;
const MEMORY: u64 = 2 * 1024 * 1024 * 1024;
const WORKING_COPIES: u64 = 3;
const WRITES: [&str; 4] = ["png", "jpg", "jpeg", "webp"];
const READS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "gif", "bmp"];
const SIZE_HINT: &str = "Type the largest size like 1920 or 1920x1080, or leave it empty.";
pub const QUALITIES: [u8; 4] = [60, 75, 85, 95];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    WebP,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Png, Format::Jpeg, Format::WebP];

    pub fn label(self) -> &'static str {
        match self {
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::WebP => "WebP",
        }
    }

    fn ext(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::WebP => "webp",
        }
    }

    fn of(path: &Path) -> Format {
        match ext_of(path).as_str() {
            "jpg" | "jpeg" => Format::Jpeg,
            "webp" => Format::WebP,
            _ => Format::Png,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub fit: Option<(u32, u32)>,
    pub format: Option<Format>,
    pub quality: u8,
    pub strip: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            fit: None,
            format: None,
            quality: 85,
            strip: true,
        }
    }
}

fn ext_of(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn is_picture(path: &Path) -> bool {
    READS.contains(&ext_of(path).as_str())
}

pub fn parse_fit(text: &str) -> Result<Option<(u32, u32)>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let number = |s: &str| {
        s.trim()
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=MAX_SIDE).contains(n))
            .ok_or_else(|| String::from(SIZE_HINT))
    };
    match text.split_once(['x', 'X', '\u{d7}']) {
        Some((w, h)) => Ok(Some((number(w)?, number(h)?))),
        None => number(text).map(|n| Some((n, n))),
    }
}

pub fn target_of(src: &Path, dir: Option<&Path>, format: Option<Format>) -> PathBuf {
    let format = format.unwrap_or_else(|| Format::of(src));
    let dir = dir.or_else(|| src.parent()).unwrap_or(Path::new(""));
    let stem = src.file_stem().unwrap_or_default();
    let keeps_ext = format == Format::of(src) && WRITES.contains(&ext_of(src).as_str());
    let mut name = stem.to_owned();
    name.push(".");
    match src.extension().filter(|_| keeps_ext) {
        Some(ext) => name.push(ext),
        None => name.push(format.ext()),
    }
    dir.join(name)
}

pub struct Clashes {
    pub names: Vec<String>,
    pub originals: usize,
}

pub fn clashes(sources: &[PathBuf], dir: Option<&Path>, format: Option<Format>) -> Clashes {
    let mut names = Vec::new();
    let mut originals = 0;
    for src in sources {
        let target = target_of(src, dir, format);
        if target.symlink_metadata().is_ok() {
            originals += usize::from(target == *src);
            names.push(name_of(&target));
        }
    }
    Clashes { names, originals }
}

struct Plan {
    src: PathBuf,
    target: PathBuf,
}

fn plans(sources: &[PathBuf], dir: Option<&Path>, format: Option<Format>) -> Vec<Plan> {
    let mut claimed = HashSet::new();
    let originals: HashSet<&PathBuf> = sources.iter().collect();
    sources
        .iter()
        .map(|src| {
            let mut target = target_of(src, dir, format);
            let anothers = target != *src && originals.contains(&target);
            if anothers || claimed.contains(&target) {
                let parent = target.parent().unwrap_or(Path::new("")).to_path_buf();
                let free = numbered_name(&name_of(&target), false, |n| {
                    let p = parent.join(n);
                    claimed.contains(&p) || originals.contains(&p) || p.symlink_metadata().is_ok()
                });
                target = parent.join(free);
            }
            claimed.insert(target.clone());
            Plan {
                src: src.clone(),
                target,
            }
        })
        .collect()
}

#[derive(Default)]
struct Tally {
    made: Vec<PathBuf>,
    changes: Vec<Change>,
    skipped: u64,
    failed: Vec<(String, String)>,
}

pub fn run(
    sources: &[PathBuf],
    dir: Option<&Path>,
    opts: Options,
    on_clash: OverwritePolicy,
    sink: &dyn ProgressSink,
) -> BatchReport {
    let plans = plans(sources, dir, opts.format);
    sink.emit(json!({"type": "start", "files": plans.len(), "bytes": 0}));
    let next = AtomicUsize::new(0);
    let tally = Mutex::new(Tally::default());
    let job = Job {
        opts,
        on_clash,
        sink,
        budget: Budget::new(MEMORY),
    };
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(MAX_WORKERS)
        .min(plans.len().max(1));
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                while let Some(plan) = plans.get(next.fetch_add(1, Ordering::Relaxed)) {
                    sink.wait_if_paused();
                    if sink.is_aborted() {
                        break;
                    }
                    let outcome = one(plan, &job);
                    record(&tally, plan, outcome, sink);
                }
            });
        }
    });
    report(tally.into_inner(), sink.is_aborted())
}

enum Outcome {
    Made { target: PathBuf, fresh: bool },
    Skipped,
    Failed(String),
}

fn record(tally: &Mutex<Tally>, plan: &Plan, outcome: Outcome, sink: &dyn ProgressSink) {
    let shown = name_of(&plan.src);
    let mut tally = tally.lock();
    match outcome {
        Outcome::Made { target, fresh } => {
            if fresh {
                tally.changes.extend(Change::created(&target, false));
            }
            tally.made.push(target);
            sink.emit(json!({"type": "done", "path": shown}));
        }
        Outcome::Skipped => {
            tally.skipped += 1;
            sink.emit(json!({"type": "skip", "path": shown}));
        }
        Outcome::Failed(why) if !sink.is_aborted() => {
            tally.failed.push((shown.clone(), why));
            sink.emit(json!({"type": "skip", "path": shown}));
        }
        Outcome::Failed(_) => {}
    }
}

fn report(tally: Tally, cancelled: bool) -> BatchReport {
    let made = tally.made.len();
    let mut note = if cancelled {
        format!(
            "Cancelled after {}. Nothing half-written was kept.",
            plural(made, "picture")
        )
    } else {
        format!("Made {}.", plural(made, "picture"))
    };
    if tally.skipped > 0 {
        note.push_str(&format!(
            " Skipped {} already there.",
            plural(tally.skipped as usize, "picture")
        ));
    }
    if !tally.failed.is_empty() {
        note.push_str(&format!(" {} failed.", tally.failed.len()));
    }
    BatchReport {
        done: made,
        skipped: tally.skipped,
        failed: tally.failed,
        cancelled,
        changes: tally.changes,
        note: Some(note),
        ..BatchReport::default()
    }
}

struct Job<'a> {
    opts: Options,
    on_clash: OverwritePolicy,
    sink: &'a dyn ProgressSink,
    budget: Budget,
}

struct Budget {
    left: Mutex<u64>,
    freed: Condvar,
    total: u64,
}

struct Lease<'a> {
    budget: &'a Budget,
    bytes: u64,
}

impl Budget {
    fn new(total: u64) -> Self {
        Budget {
            left: Mutex::new(total),
            freed: Condvar::new(),
            total,
        }
    }

    fn lease(&self, want: u64) -> Lease<'_> {
        let bytes = want.min(self.total);
        let mut left = self.left.lock();
        while *left < bytes {
            self.freed.wait(&mut left);
        }
        *left -= bytes;
        Lease {
            budget: self,
            bytes,
        }
    }
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        *self.budget.left.lock() += self.bytes;
        self.budget.freed.notify_all();
    }
}

fn one(plan: &Plan, job: &Job) -> Outcome {
    let taken = plan.target.symlink_metadata().is_ok();
    if taken && job.on_clash == OverwritePolicy::Skip {
        return Outcome::Skipped;
    }
    match convert(plan, job) {
        Ok(target) => Outcome::Made {
            fresh: !taken || target != plan.target,
            target,
        },
        Err(e) => Outcome::Failed(e.to_string()),
    }
}

fn convert(plan: &Plan, job: &Job) -> io::Result<PathBuf> {
    let (opts, sink) = (job.opts, job.sink);
    let picture = decode(&plan.src, opts.strip, &job.budget)?;
    stop_if_aborted(sink)?;
    let pixels = fitted(picture.pixels, opts.fit);
    stop_if_aborted(sink)?;
    let format = opts.format.unwrap_or_else(|| Format::of(&plan.src));
    let dir = plan.target.parent().unwrap_or(Path::new(""));
    let shown = name_of(&plan.target);
    let work = dir.join(free_work_name(&shown, "oryn-picture", |w| {
        dir.join(w).symlink_metadata().is_ok()
    }));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&work)?;
    let placed = encode(
        file,
        &pixels,
        format,
        opts.quality,
        picture.icc,
        picture.exif,
    )
    .and_then(|()| stop_if_aborted(sink))
    .and_then(|()| place(&work, &plan.target, job.on_clash));
    placed.inspect_err(|_| {
        let _ = fs::remove_file(&work);
    })
}

fn stop_if_aborted(sink: &dyn ProgressSink) -> io::Result<()> {
    sink.wait_if_paused();
    if sink.is_aborted() {
        return Err(io::Error::other("cancelled"));
    }
    Ok(())
}

struct Decoded<'a> {
    _lease: Lease<'a>,
    pixels: DynamicImage,
    icc: Option<Vec<u8>>,
    exif: Option<Vec<u8>>,
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOC);
    limits
}

fn decode<'a>(src: &Path, strip: bool, budget: &'a Budget) -> io::Result<Decoded<'a>> {
    let mut reader = ImageReader::open(src)?.with_guessed_format()?;
    reader.limits(limits());
    let mut decoder = reader.into_decoder().map_err(unreadable)?;
    if decoder.total_bytes() > MAX_ALLOC {
        return Err(too_big());
    }
    let lease = budget.lease(decoder.total_bytes() * WORKING_COPIES);
    let icc = decoder.icc_profile().ok().flatten();
    let mut exif = decoder.exif_metadata().ok().flatten();
    let orientation = exif
        .as_mut()
        .and_then(|chunk| Orientation::remove_from_exif_chunk(chunk))
        .unwrap_or(Orientation::NoTransforms);
    let mut pixels = DynamicImage::from_decoder(decoder).map_err(unreadable)?;
    pixels.apply_orientation(orientation);
    Ok(Decoded {
        _lease: lease,
        pixels,
        icc,
        exif: exif.filter(|_| !strip),
    })
}

fn too_big() -> io::Error {
    io::Error::other(format!(
        "It is too big to open safely. The largest is {MAX_SIDE} pixels a side and {} MB of pixels.",
        MAX_ALLOC >> 20
    ))
}

fn unreadable(e: ImageError) -> io::Error {
    match e {
        ImageError::Limits(_) => too_big(),
        e => io::Error::new(
            ErrorKind::InvalidData,
            format!("It isn't a picture Oryn can read: {e}"),
        ),
    }
}

fn fitted(pixels: DynamicImage, fit: Option<(u32, u32)>) -> DynamicImage {
    match fit {
        Some((w, h)) if pixels.width() > w || pixels.height() > h => {
            let near = (w.saturating_mul(2), h.saturating_mul(2));
            let pixels = if pixels.width() > near.0 || pixels.height() > near.1 {
                pixels.thumbnail(near.0, near.1)
            } else {
                pixels
            };
            pixels.resize(w, h, FilterType::Lanczos3)
        }
        _ => pixels,
    }
}

fn encode(
    file: File,
    pixels: &DynamicImage,
    format: Format,
    quality: u8,
    icc: Option<Vec<u8>>,
    exif: Option<Vec<u8>>,
) -> io::Result<()> {
    let mut out = BufWriter::new(file);
    let written = match format {
        Format::Png => with_metadata(PngEncoder::new(&mut out), pixels, icc, exif),
        Format::Jpeg => with_metadata(
            JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100)),
            &flattened(pixels),
            icc,
            exif,
        ),
        Format::WebP => with_metadata(WebPEncoder::new_lossless(&mut out), pixels, icc, exif),
    };
    written.map_err(io::Error::other)?;
    out.into_inner().map_err(|e| e.into_error())?.sync_all()
}

fn with_metadata(
    mut encoder: impl ImageEncoder,
    pixels: &DynamicImage,
    icc: Option<Vec<u8>>,
    exif: Option<Vec<u8>>,
) -> image::ImageResult<()> {
    if let Some(icc) = icc {
        encoder
            .set_icc_profile(icc)
            .map_err(ImageError::Unsupported)?;
    }
    if let Some(exif) = exif {
        encoder
            .set_exif_metadata(exif)
            .map_err(ImageError::Unsupported)?;
    }
    pixels.write_with_encoder(encoder)
}

fn flattened(pixels: &DynamicImage) -> DynamicImage {
    if !pixels.color().has_alpha() {
        return pixels.clone();
    }
    let mut rgb = image::RgbImage::new(pixels.width(), pixels.height());
    for (out, px) in rgb.pixels_mut().zip(pixels.to_rgba8().pixels()) {
        let alpha = u16::from(px[3]);
        for c in 0..3 {
            out[c] = ((u16::from(px[c]) * alpha + 255 * (255 - alpha)) / 255) as u8;
        }
    }
    DynamicImage::ImageRgb8(rgb)
}

fn place(work: &Path, target: &Path, on_clash: OverwritePolicy) -> io::Result<PathBuf> {
    if on_clash == OverwritePolicy::Overwrite {
        fs::rename(work, target)?;
        return Ok(target.to_path_buf());
    }
    let dir = target.parent().unwrap_or(Path::new(""));
    let mut candidate = target.to_path_buf();
    loop {
        match rename_to_free_name(work, &candidate) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                let free = numbered_name(&name_of(target), false, |n| {
                    dir.join(n).symlink_metadata().is_ok()
                });
                candidate = dir.join(free);
            }
            done => return done.map(|()| candidate),
        }
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

#[cfg(any(test, feature = "test-support"))]
pub mod samples {
    use std::io::Cursor;

    use image::codecs::jpeg::JpegEncoder;
    use image::{ImageEncoder, ImageReader, Rgb, RgbImage};

    const XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta><rdf:Description exif:GPSLatitude=\"52,31.5N\"/></x:xmpmeta>";

    fn exif(orientation: u16) -> Vec<u8> {
        let mut t = b"II*\0\x08\0\0\0".to_vec();
        let entry = |t: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: [u8; 4]| {
            t.extend(tag.to_le_bytes());
            t.extend(kind.to_le_bytes());
            t.extend(count.to_le_bytes());
            t.extend(value);
        };
        t.extend(3u16.to_le_bytes());
        entry(&mut t, 0x010f, 2, 4, *b"Cam\0");
        let o = orientation.to_le_bytes();
        entry(&mut t, 0x0112, 3, 1, [o[0], o[1], 0, 0]);
        entry(&mut t, 0x8825, 4, 1, 50u32.to_le_bytes());
        t.extend(0u32.to_le_bytes());
        t.extend(1u16.to_le_bytes());
        entry(&mut t, 0x0001, 2, 2, *b"N\0\0\0");
        t.extend(0u32.to_le_bytes());
        t
    }

    pub fn photo(width: u32, height: u32, orientation: u16) -> Vec<u8> {
        let pixels = RgbImage::from_fn(width, height, |x, _| {
            if x < width / 2 {
                Rgb([250, 20, 20])
            } else {
                Rgb([20, 20, 250])
            }
        });
        let mut out = Vec::new();
        let mut encoder = JpegEncoder::new_with_quality(&mut out, 90);
        encoder.set_exif_metadata(exif(orientation)).unwrap();
        encoder.set_icc_profile(b"color".to_vec()).unwrap();
        encoder
            .write_image(&pixels, width, height, image::ExtendedColorType::Rgb8)
            .unwrap();
        let mut segment = vec![0xff, 0xe1];
        segment.extend(((XMP.len() + 2) as u16).to_be_bytes());
        segment.extend(XMP);
        out.splice(2..2, segment);
        out
    }

    pub fn has_location_or_camera(bytes: &[u8]) -> bool {
        let found = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
        found(b"Exif\0\0") || found(b"eXIf") || found(b"EXIF") || found(b"GPS") || found(b"Cam\0")
    }

    pub fn exif_of(bytes: &[u8]) -> Option<Vec<u8>> {
        let reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .unwrap();
        let mut decoder = reader.into_decoder().unwrap();
        image::ImageDecoder::exif_metadata(&mut decoder).unwrap()
    }

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for b in bytes {
            crc ^= u32::from(*b);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
            }
        }
        !crc
    }

    pub fn bomb(width: u32, height: u32) -> Vec<u8> {
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8], data: &[u8]| {
            out.extend((data.len() as u32).to_be_bytes());
            let mut body = kind.to_vec();
            body.extend(data);
            out.extend(&body);
            out.extend(crc32(&body).to_be_bytes());
        };
        let mut header = width.to_be_bytes().to_vec();
        header.extend(height.to_be_bytes());
        header.extend([8, 6, 0, 0, 0]);
        chunk(b"IHDR", &header);
        chunk(b"IDAT", &[0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01]);
        chunk(b"IEND", &[]);
        out
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use serde_json::Value;

    use super::samples::{bomb, exif_of, has_location_or_camera, photo};
    use super::*;
    use crate::batch::Progress;

    const KEEP: OverwritePolicy = OverwritePolicy::KeepBoth;

    fn dir_with(files: &[(&str, Vec<u8>)]) -> (tempfile::TempDir, Vec<PathBuf>) {
        let tmp = tempfile::tempdir().unwrap();
        let paths = files
            .iter()
            .map(|(name, bytes)| {
                let path = tmp.path().join(name);
                fs::write(&path, bytes).unwrap();
                path
            })
            .collect();
        (tmp, paths)
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut found: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        found.sort();
        found
    }

    fn opened(path: &Path) -> DynamicImage {
        image::open(path).unwrap()
    }

    fn opts(fit: Option<(u32, u32)>, format: Option<Format>, strip: bool) -> Options {
        Options {
            fit,
            format,
            strip,
            ..Options::default()
        }
    }

    fn go(sources: &[PathBuf], dir: Option<&Path>, o: Options, on: OverwritePolicy) -> BatchReport {
        run(sources, dir, o, on, &Progress::default())
    }

    #[test]
    fn sizes_parse_as_one_side_or_a_box() {
        assert_eq!(parse_fit(""), Ok(None));
        assert_eq!(parse_fit(" 1920 "), Ok(Some((1920, 1920))));
        assert_eq!(parse_fit("1920x1080"), Ok(Some((1920, 1080))));
        assert_eq!(parse_fit("800 \u{d7} 600"), Ok(Some((800, 600))));
        for bad in ["0", "abc", "1920x", "99999", "-5"] {
            assert_eq!(parse_fit(bad), Err(SIZE_HINT.into()), "{bad}");
        }
    }

    #[test]
    fn pictures_are_told_by_their_extension() {
        assert!(is_picture(Path::new("a/b.JPG")));
        assert!(is_picture(Path::new("b.webp")));
        assert!(!is_picture(Path::new("b.txt")));
        assert!(!is_picture(Path::new("jpg")));
    }

    #[test]
    fn targets_keep_the_stem_and_take_the_new_extension() {
        let src = Path::new("/p/Photo.JPEG");
        assert_eq!(target_of(src, None, None), Path::new("/p/Photo.JPEG"));
        assert_eq!(
            target_of(src, Some(Path::new("/o")), Some(Format::WebP)),
            Path::new("/o/Photo.webp")
        );
        assert_eq!(
            target_of(Path::new("/p/a.gif"), None, None),
            Path::new("/p/a.png")
        );
        assert_eq!(
            target_of(Path::new("/p/a.bmp"), None, Some(Format::Jpeg)),
            Path::new("/p/a.jpg")
        );
        assert_eq!(Format::ALL.map(Format::label), ["PNG", "JPEG", "WebP"]);
    }

    #[test]
    fn clashes_name_taken_targets_and_count_originals() {
        let (tmp, paths) = dir_with(&[("a.jpg", photo(4, 4, 1)), ("b.png", vec![1])]);
        let found = clashes(&paths, None, None);
        assert_eq!(found.names, ["a.jpg", "b.png"]);
        assert_eq!(found.originals, 2);
        fs::write(tmp.path().join("out.webp"), b"x").unwrap();
        let out = tmp.path().join("o");
        fs::create_dir(&out).unwrap();
        fs::write(out.join("a.webp"), b"x").unwrap();
        let found = clashes(&paths, Some(&out), Some(Format::WebP));
        assert_eq!((found.names, found.originals), (vec!["a.webp".into()], 0));
    }

    #[test]
    fn resizing_keeps_the_aspect_and_never_enlarges() {
        let (tmp, paths) = dir_with(&[
            ("big.jpg", photo(400, 200, 1)),
            ("small.jpg", photo(50, 30, 1)),
        ]);
        let out = tmp.path().join("out");
        fs::create_dir(&out).unwrap();
        let report = go(&paths, Some(&out), opts(Some((100, 100)), None, true), KEEP);
        assert_eq!(report.note.as_deref(), Some("Made 2 pictures."));
        assert_eq!(report.done, 2);
        assert_eq!(report.changes.len(), 2);
        assert_eq!(opened(&out.join("big.jpg")).width(), 100);
        assert_eq!(opened(&out.join("big.jpg")).height(), 50);
        assert_eq!(opened(&out.join("small.jpg")).width(), 50);
        let report = go(
            &paths[..1],
            Some(&out),
            opts(Some((1000, 60)), None, true),
            KEEP,
        );
        assert_eq!(report.done, 1);
        assert_eq!(opened(&out.join("big (2).jpg")).height(), 60);
        go(
            &paths[..1],
            Some(&out),
            opts(Some((300, 300)), None, true),
            KEEP,
        );
        assert_eq!(opened(&out.join("big (3).jpg")).width(), 300);
    }

    #[test]
    fn the_orientation_turns_the_pixels_and_the_tag_is_cleared() {
        let (tmp, paths) = dir_with(&[("turned.jpg", photo(40, 20, 6))]);
        let out = tmp.path().join("out");
        fs::create_dir(&out).unwrap();
        go(
            &paths,
            Some(&out),
            opts(None, Some(Format::Png), false),
            KEEP,
        );
        let made = opened(&out.join("turned.png")).to_rgb8();
        assert_eq!(made.dimensions(), (20, 40));
        assert!(made.get_pixel(10, 2)[0] > 200, "red half is on top");
        assert!(
            made.get_pixel(10, 37)[2] > 200,
            "blue half is at the bottom"
        );
        let exif = exif_of(&fs::read(out.join("turned.png")).unwrap()).unwrap();
        assert_eq!(
            Orientation::from_exif_chunk(&exif),
            Some(Orientation::NoTransforms)
        );
    }

    #[test]
    fn stripping_leaves_no_exif_gps_camera_or_xmp_in_any_format() {
        let original = photo(64, 48, 6);
        assert!(has_location_or_camera(&original));
        let (tmp, paths) = dir_with(&[("gps.jpg", original.clone())]);
        for format in [None, Some(Format::Png), Some(Format::WebP)] {
            let out = tmp.path().join(format!("{format:?}"));
            fs::create_dir(&out).unwrap();
            let report = go(&paths, Some(&out), opts(None, format, true), KEEP);
            assert_eq!(report.done, 1, "{format:?}");
            let made = out.join(&names(&out)[0]);
            let bytes = fs::read(&made).unwrap();
            assert!(!has_location_or_camera(&bytes), "{format:?}");
            assert!(!bytes.windows(8).any(|w| w == b"xap/1.0/"), "{format:?}");
            assert_eq!(exif_of(&bytes), None, "{format:?}");
            assert_eq!(opened(&made).width(), 48, "{format:?}");
        }
        assert_eq!(fs::read(&paths[0]).unwrap(), original);
    }

    #[test]
    fn keeping_metadata_copies_exif_but_not_xmp() {
        let (tmp, paths) = dir_with(&[("gps.jpg", photo(8, 8, 1))]);
        let out = tmp.path().join("out");
        fs::create_dir(&out).unwrap();
        go(
            &paths,
            Some(&out),
            opts(None, Some(Format::WebP), false),
            KEEP,
        );
        let bytes = fs::read(out.join("gps.webp")).unwrap();
        assert!(has_location_or_camera(&bytes));
        assert!(!bytes.windows(8).any(|w| w == b"xap/1.0/"));
    }

    #[test]
    fn each_format_converts_and_transparency_turns_white_in_jpeg() {
        let mut rgba = image::RgbaImage::new(6, 4);
        rgba.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
        let (tmp, paths) = dir_with(&[]);
        let src = tmp.path().join("clear.png");
        rgba.save(&src).unwrap();
        let _ = paths;
        for format in Format::ALL {
            let out = tmp.path().join(format.label());
            fs::create_dir(&out).unwrap();
            let o = Options {
                quality: 95,
                ..opts(None, Some(format), true)
            };
            go(std::slice::from_ref(&src), Some(&out), o, KEEP);
            let made = out.join(format!("clear.{}", format.ext()));
            let pixels = opened(&made).to_rgba8();
            assert_eq!(pixels.dimensions(), (6, 4));
            let corner = pixels.get_pixel(5, 3);
            match format {
                Format::Jpeg => assert!(corner[0] > 240 && corner[2] > 240, "{corner:?}"),
                _ => assert_eq!(corner[3], 0),
            }
        }
    }

    #[test]
    fn a_picture_too_big_to_open_fails_cleanly_and_the_rest_go_on() {
        let (tmp, paths) = dir_with(&[
            ("wide.png", bomb(100_000, 10)),
            ("heavy.png", bomb(30_000, 30_000)),
            ("note.png", b"not a picture".to_vec()),
            ("good.jpg", photo(8, 8, 1)),
        ]);
        let out = tmp.path().join("out");
        fs::create_dir(&out).unwrap();
        let report = go(&paths, Some(&out), Options::default(), KEEP);
        assert_eq!(report.done, 1);
        let mut failed = report.failed.clone();
        failed.sort();
        assert_eq!(failed.len(), 3);
        assert!(
            failed[0].1.starts_with("It is too big to open safely"),
            "{failed:?}"
        );
        assert_eq!(failed[0].0, "heavy.png");
        assert!(
            failed[1].1.starts_with("It isn't a picture Oryn can read"),
            "{failed:?}"
        );
        assert!(
            failed[2].1.starts_with("It is too big to open safely"),
            "{failed:?}"
        );
        assert_eq!(report.note.as_deref(), Some("Made 1 picture. 3 failed."));
        assert_eq!(names(&out), ["good.jpg"]);
    }

    #[test]
    fn a_missing_source_reports_the_disk_error() {
        let tmp = tempfile::tempdir().unwrap();
        let gone = tmp.path().join("gone.jpg");
        let report = go(&[gone], None, Options::default(), KEEP);
        assert_eq!(report.failed.len(), 1);
        assert_eq!(names(tmp.path()), Vec::<String>::new());
    }

    #[test]
    fn clashes_follow_the_chosen_policy() {
        let original = photo(30, 20, 1);
        let (tmp, paths) = dir_with(&[("a.jpg", original.clone())]);
        let o = opts(Some((10, 10)), None, true);
        let report = go(&paths, None, o, OverwritePolicy::Skip);
        assert_eq!(
            report.note.as_deref(),
            Some("Made 0 pictures. Skipped 1 picture already there.")
        );
        assert_eq!(report.skipped, 1);
        assert_eq!(fs::read(&paths[0]).unwrap(), original);
        go(&paths, None, o, KEEP);
        assert_eq!(names(tmp.path()), ["a (2).jpg", "a.jpg"]);
        assert_eq!(fs::read(&paths[0]).unwrap(), original);
        let report = go(&paths, None, o, OverwritePolicy::Overwrite);
        assert_eq!(report.done, 1);
        assert!(report.changes.is_empty());
        assert_eq!(opened(&paths[0]).width(), 10);
        assert_eq!(names(tmp.path()), ["a (2).jpg", "a.jpg"]);
    }

    #[test]
    fn two_sources_with_one_target_both_survive() {
        let (tmp, paths) = dir_with(&[("a.jpg", photo(8, 8, 1)), ("a.png", photo(8, 8, 1))]);
        let out = tmp.path().join("out");
        fs::create_dir(&out).unwrap();
        let o = opts(None, Some(Format::WebP), true);
        go(&paths, Some(&out), o, OverwritePolicy::Overwrite);
        assert_eq!(names(&out), ["a (2).webp", "a.webp"]);
    }

    #[test]
    fn replace_never_writes_over_another_picture_of_the_batch() {
        let first = photo(8, 8, 1);
        let (tmp, paths) = dir_with(&[("a.jpg", first.clone()), ("a.webp", vec![])]);
        image::open(&paths[0])
            .unwrap()
            .save_with_format(&paths[1], image::ImageFormat::WebP)
            .unwrap();
        let o = opts(None, Some(Format::WebP), true);
        let report = go(&paths, None, o, OverwritePolicy::Overwrite);
        assert_eq!(report.done, 2);
        assert_eq!(names(tmp.path()), ["a (2).webp", "a.jpg", "a.webp"]);
        assert_eq!(fs::read(&paths[0]).unwrap(), first);
        assert_eq!(opened(&paths[1]).width(), 8);
        assert_ne!(fs::metadata(&paths[1]).unwrap().len(), 0);
    }

    #[test]
    fn keep_both_finds_a_free_name_when_another_writer_takes_it() {
        let tmp = tempfile::tempdir().unwrap();
        let work = tmp.path().join("work");
        fs::write(&work, b"new").unwrap();
        let target = tmp.path().join("p.png");
        fs::write(&target, b"old").unwrap();
        fs::write(tmp.path().join("p (2).png"), b"old").unwrap();
        let placed = place(&work, &target, KEEP).unwrap();
        assert_eq!(placed, tmp.path().join("p (3).png"));
        assert_eq!(fs::read(&target).unwrap(), b"old");
    }

    struct CancelAfterFirst(AtomicBool);

    impl ProgressSink for CancelAfterFirst {
        fn emit(&self, payload: Value) {
            if payload["type"] == "done" {
                self.0.store(true, Ordering::Relaxed);
            }
        }

        fn is_aborted(&self) -> bool {
            self.0.load(Ordering::Relaxed)
        }
    }

    #[test]
    fn cancel_stops_the_batch_and_keeps_nothing_half_written() {
        let files: Vec<(String, Vec<u8>)> = (0..24)
            .map(|i| (format!("p{i:02}.jpg"), photo(300, 200, 1)))
            .collect();
        let borrowed: Vec<(&str, Vec<u8>)> =
            files.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
        let (tmp, paths) = dir_with(&borrowed);
        let out = tmp.path().join("out");
        fs::create_dir(&out).unwrap();
        let sink = CancelAfterFirst(AtomicBool::new(false));
        let report = run(
            &paths,
            Some(&out),
            opts(Some((50, 50)), None, true),
            KEEP,
            &sink,
        );
        assert!(report.cancelled);
        assert!(report.failed.is_empty());
        assert!(report.done < 24);
        let made = names(&out);
        assert_eq!(made.len(), report.done);
        assert!(made.iter().all(|n| !n.starts_with('.')), "{made:?}");
        assert!(report
            .note
            .as_deref()
            .unwrap()
            .starts_with("Cancelled after "));
    }

    #[test]
    fn a_cancelled_batch_before_start_writes_nothing() {
        let (tmp, paths) = dir_with(&[("a.jpg", photo(8, 8, 1))]);
        let out = tmp.path().join("out");
        fs::create_dir(&out).unwrap();
        let progress = Progress::default();
        progress.cancel();
        let report = run(&paths, Some(&out), Options::default(), KEEP, &progress);
        assert_eq!(
            report.note.as_deref(),
            Some("Cancelled after 0 pictures. Nothing half-written was kept.")
        );
        assert!(names(&out).is_empty());
    }

    #[test]
    fn a_lease_waits_until_enough_memory_is_given_back() {
        let budget = Budget::new(100);
        let first = budget.lease(70);
        let order = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            s.spawn(|| {
                let _second = budget.lease(500);
                order.lock().push("second");
            });
            std::thread::sleep(std::time::Duration::from_millis(50));
            order.lock().push("first done");
            drop(first);
        });
        assert_eq!(*order.lock(), ["first done", "second"]);
        assert_eq!(*budget.left.lock(), 100);
    }

    #[test]
    fn a_stop_between_steps_removes_the_work_file() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("a.jpg");
        fs::write(&src, photo(8, 8, 1)).unwrap();
        let plan = Plan {
            src,
            target: tmp.path().join("b.jpg"),
        };
        let stopped = CancelAfterFirst(AtomicBool::new(true));
        let job = Job {
            opts: Options::default(),
            on_clash: KEEP,
            sink: &stopped,
            budget: Budget::new(MEMORY),
        };
        let failed = convert(&plan, &job).unwrap_err();
        assert_eq!(failed.to_string(), "cancelled");
        assert_eq!(names(tmp.path()), ["a.jpg"]);
    }
}
