use std::io::Read;
use std::path::{Path, PathBuf};

use crate::preview::{extension, kind_of, Kind};

pub const MAX_TEXT_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Gif,
    Webp,
    Bmp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    Text { text: String, lines: usize },
    Image { path: PathBuf, format: Format },
    Refuse(String),
}

pub fn image_format(path: &Path) -> Option<Format> {
    match extension(path).as_str() {
        "png" => Some(Format::Png),
        "jpg" | "jpeg" => Some(Format::Jpeg),
        "gif" => Some(Format::Gif),
        "webp" => Some(Format::Webp),
        "bmp" => Some(Format::Bmp),
        _ => None,
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn refuse(text: impl Into<String>) -> Plan {
    Plan::Refuse(text.into())
}

pub fn plan(paths: &[PathBuf]) -> Plan {
    if paths.is_empty() {
        return refuse("Select a file first.");
    }
    let mut images = 0;
    for path in paths {
        if path.is_dir() {
            return refuse("Copy Contents works on files, not folders.");
        }
        if image_format(path).is_some() {
            images += 1;
        } else if extension(path) != "svg"
            && !matches!(kind_of(path), Kind::Text | Kind::Markdown | Kind::Code(_))
        {
            return refuse(format!(
                "\u{201c}{}\u{201d} is not text or an image.",
                name_of(path)
            ));
        }
    }
    if images > 0 && paths.len() > 1 {
        return refuse("Copy Contents works on one image, or on text files.");
    }
    if let Some(format) = image_format(&paths[0]) {
        return Plan::Image {
            path: paths[0].clone(),
            format,
        };
    }
    join_texts(paths)
}

enum Probe {
    Text(String),
    TooLarge,
    NotText,
}

fn read_within(path: &Path, budget: u64) -> std::io::Result<Probe> {
    let file = std::fs::File::open(path)?;
    if file.metadata()?.len() > budget {
        return Ok(Probe::TooLarge);
    }
    read_bounded(file, budget)
}

fn read_bounded(reader: impl Read, budget: u64) -> std::io::Result<Probe> {
    let mut bytes = Vec::new();
    reader
        .take(budget.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > budget {
        return Ok(Probe::TooLarge);
    }
    if bytes.contains(&0) {
        return Ok(Probe::NotText);
    }
    Ok(match String::from_utf8(bytes) {
        Ok(text) => Probe::Text(text),
        Err(_) => Probe::NotText,
    })
}

fn join_texts(paths: &[PathBuf]) -> Plan {
    let mut left = MAX_TEXT_BYTES;
    let mut parts = Vec::new();
    for path in paths {
        let name = name_of(path);
        match read_within(path, left) {
            Ok(Probe::Text(text)) => {
                left = left.saturating_sub(text.len() as u64);
                parts.push((name, text));
            }
            Ok(Probe::TooLarge) => {
                return refuse(format!("\u{201c}{name}\u{201d} is larger than 10 MB."));
            }
            Ok(Probe::NotText) => {
                return refuse(format!("\u{201c}{name}\u{201d} is not text or an image."));
            }
            Err(e) => return refuse(format!("Could not read \u{201c}{name}\u{201d}: {e}")),
        }
    }
    let mut text = String::new();
    for (i, (name, body)) in parts.iter().enumerate() {
        if i > 0 {
            text.push_str(if text.ends_with('\n') { "\n" } else { "\n\n" });
        }
        if parts.len() > 1 {
            text.push_str(&format!("==> {name} <==\n"));
        }
        text.push_str(body);
    }
    let lines = text.lines().count();
    Plan::Text { text, lines }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn text(text: &str, lines: usize) -> Plan {
        Plan::Text {
            text: text.to_string(),
            lines,
        }
    }

    fn refused(message: &str) -> Plan {
        Plan::Refuse(message.to_string())
    }

    #[test]
    fn one_text_file_is_copied_as_is() {
        let dir = tempdir().unwrap();
        let p = dir.path().join("a.txt");
        fs::write(&p, "one\ntwo\n").unwrap();
        assert_eq!(plan(&[p]), text("one\ntwo\n", 2));
    }

    #[test]
    fn several_text_files_are_joined_under_name_headers() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.txt");
        let b = dir.path().join("b.rs");
        let c = dir.path().join("c.md");
        fs::write(&a, "alpha").unwrap();
        fs::write(&b, "beta\n").unwrap();
        fs::write(&c, "gamma\n").unwrap();
        assert_eq!(
            plan(&[a, b, c]),
            text(
                "==> a.txt <==\nalpha\n\n==> b.rs <==\nbeta\n\n==> c.md <==\ngamma\n",
                8
            )
        );
    }

    #[test]
    fn lines_count_crlf_and_the_trailing_newline_once() {
        let dir = tempdir().unwrap();
        let p = dir.path().join("a.txt");
        fs::write(&p, "a\r\nb\r\nc").unwrap();
        assert_eq!(plan(std::slice::from_ref(&p)), text("a\r\nb\r\nc", 3));
        fs::write(&p, "a\nb\n").unwrap();
        assert_eq!(plan(std::slice::from_ref(&p)), text("a\nb\n", 2));
        fs::write(&p, "").unwrap();
        assert_eq!(plan(&[p]), text("", 0));
    }

    #[test]
    fn text_over_ten_megabytes_is_refused() {
        let dir = tempdir().unwrap();
        let big = dir.path().join("big.txt");
        fs::write(&big, vec![b'x'; MAX_TEXT_BYTES as usize + 1]).unwrap();
        assert_eq!(
            plan(std::slice::from_ref(&big)),
            refused("\u{201c}big.txt\u{201d} is larger than 10 MB.")
        );
        let ok = dir.path().join("ok.txt");
        fs::write(&ok, vec![b'x'; MAX_TEXT_BYTES as usize]).unwrap();
        assert!(matches!(plan(&[ok]), Plan::Text { .. }));
    }

    #[test]
    fn the_limit_counts_all_files_together() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.txt");
        let b = dir.path().join("b.txt");
        for p in [&a, &b] {
            fs::write(p, vec![b'x'; MAX_TEXT_BYTES as usize / 2 + 1]).unwrap();
        }
        assert_eq!(
            plan(&[a, b]),
            refused("\u{201c}b.txt\u{201d} is larger than 10 MB.")
        );
    }

    #[test]
    fn a_text_extension_with_binary_bytes_is_refused() {
        let dir = tempdir().unwrap();
        for bytes in [
            vec![0u8, 1, 2, 255, 0],
            vec![b'a', 0xff, b'b'],
            vec![b'a', 0, b'b'],
        ] {
            let p = dir.path().join("fake.txt");
            fs::write(&p, &bytes).unwrap();
            assert_eq!(
                plan(&[p]),
                refused("\u{201c}fake.txt\u{201d} is not text or an image.")
            );
        }
    }

    #[test]
    fn utf8_text_with_non_ascii_characters_is_kept() {
        let dir = tempdir().unwrap();
        let p = dir.path().join("a.md");
        fs::write(&p, "caf\u{e9} \u{4e2d}\n").unwrap();
        assert_eq!(plan(&[p]), text("caf\u{e9} \u{4e2d}\n", 1));
    }

    #[test]
    fn two_files_just_over_the_limit_together_are_refused_at_the_second() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.txt");
        let b = dir.path().join("b.txt");
        fs::write(&a, vec![b'x'; MAX_TEXT_BYTES as usize - 3]).unwrap();
        fs::write(&b, b"1234").unwrap();
        assert_eq!(
            plan(&[a.clone(), b.clone()]),
            refused("\u{201c}b.txt\u{201d} is larger than 10 MB.")
        );
        fs::write(&b, b"123").unwrap();
        assert!(matches!(plan(&[a, b]), Plan::Text { .. }));
    }

    #[test]
    fn a_reader_that_yields_more_than_the_budget_is_cut_and_refused() {
        let endless = std::io::repeat(b'x');
        assert!(matches!(read_bounded(endless, 5).unwrap(), Probe::TooLarge));
        assert!(matches!(
            read_bounded(&b"abcdef"[..], 6).unwrap(),
            Probe::Text(t) if t == "abcdef"
        ));
    }

    #[test]
    fn a_folder_is_refused() {
        let dir = tempdir().unwrap();
        assert_eq!(
            plan(&[dir.path().to_path_buf()]),
            refused("Copy Contents works on files, not folders.")
        );
    }

    #[test]
    fn a_binary_file_is_refused_by_name() {
        let dir = tempdir().unwrap();
        let p = dir.path().join("blob.bin");
        fs::write(&p, [0u8, 1, 2, 255, 0]).unwrap();
        assert_eq!(
            plan(&[p]),
            refused("\u{201c}blob.bin\u{201d} is not text or an image.")
        );
    }

    #[test]
    fn an_svg_file_is_copied_as_text() {
        let dir = tempdir().unwrap();
        let p = dir.path().join("logo.SVG");
        fs::write(&p, "<svg>\n</svg>\n").unwrap();
        assert_eq!(plan(&[p]), text("<svg>\n</svg>\n", 2));
    }

    #[test]
    fn an_unknown_extension_with_text_inside_is_text() {
        let dir = tempdir().unwrap();
        let p = dir.path().join("notes.zzz");
        fs::write(&p, "hello").unwrap();
        assert_eq!(plan(&[p]), text("hello", 1));
    }

    #[test]
    fn one_image_is_planned_with_its_format() {
        let dir = tempdir().unwrap();
        for (name, format) in [
            ("a.png", Format::Png),
            ("a.JPG", Format::Jpeg),
            ("a.jpeg", Format::Jpeg),
            ("a.gif", Format::Gif),
            ("a.webp", Format::Webp),
            ("a.bmp", Format::Bmp),
        ] {
            let p = dir.path().join(name);
            fs::write(&p, [1u8, 2, 3]).unwrap();
            assert_eq!(
                plan(std::slice::from_ref(&p)),
                Plan::Image { path: p, format }
            );
        }
    }

    #[test]
    fn several_images_or_images_with_text_are_refused() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.png");
        let b = dir.path().join("b.png");
        let t = dir.path().join("t.txt");
        for p in [&a, &b, &t] {
            fs::write(p, "x").unwrap();
        }
        let msg = "Copy Contents works on one image, or on text files.";
        assert_eq!(plan(&[a.clone(), b]), refused(msg));
        assert_eq!(plan(&[t, a]), refused(msg));
    }

    #[test]
    fn nothing_selected_is_refused() {
        assert_eq!(plan(&[]), refused("Select a file first."));
    }

    #[test]
    fn a_missing_file_is_refused_with_the_reason() {
        let dir = tempdir().unwrap();
        let p = dir.path().join("gone.txt");
        assert!(
            matches!(plan(&[p]), Plan::Refuse(m) if m.starts_with("Could not read \u{201c}gone.txt\u{201d}"))
        );
    }
}
