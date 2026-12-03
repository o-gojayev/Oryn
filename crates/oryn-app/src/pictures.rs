use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::*;

pub fn serve(window: AnyWindowHandle, cx: &mut App) {
    let Some(dir) = picture_dir(std::env::var_os("ORYN_PICTURE_DIR")) else {
        return;
    };
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            for want in wanted(&dir) {
                let result = window
                    .update(cx, |_, window, cx| {
                        window.draw(cx).clear(cx);
                        window.render_to_image()
                    })
                    .and_then(|image| image)
                    .and_then(|image| save(&image, &picture_path(&want)));
                settle(&want, result);
            }
        }
    })
    .detach();
}

fn picture_dir(value: Option<OsString>) -> Option<PathBuf> {
    value.filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn is_want(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "want")
}

fn wanted(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|list| {
            list.flatten()
                .map(|e| e.path())
                .filter(|p| is_want(p))
                .collect()
        })
        .unwrap_or_default()
}

fn picture_path(want: &Path) -> PathBuf {
    want.with_extension("png")
}

fn error_path(want: &Path) -> PathBuf {
    want.with_extension("err")
}

fn settle(want: &Path, result: anyhow::Result<()>) {
    if let Err(e) = result {
        let _ = std::fs::write(error_path(want), format!("{e:#}"));
    }
    let _ = std::fs::remove_file(want);
}

fn save(image: &image::RgbaImage, out: &Path) -> anyhow::Result<()> {
    let part = out.with_extension("part");
    image.save_with_format(&part, image::ImageFormat::Png)?;
    std::fs::rename(&part, out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    use super::{error_path, is_want, picture_dir, picture_path, save, settle, wanted};

    #[test]
    fn no_variable_or_an_empty_one_means_no_picture_folder() {
        assert_eq!(picture_dir(None), None);
        assert_eq!(picture_dir(Some(OsString::new())), None);
        assert_eq!(
            picture_dir(Some(OsString::from("shots"))),
            Some(PathBuf::from("shots"))
        );
    }

    #[test]
    fn only_files_ending_in_want_are_requests() {
        assert!(is_want(Path::new("a/001-a.want")));
        assert!(!is_want(Path::new("a/001-a.png")));
        assert!(!is_want(Path::new("a/want")));
    }

    #[test]
    fn the_picture_and_the_error_sit_next_to_the_request() {
        let want = Path::new("dir").join("001-a.want");
        assert_eq!(picture_path(&want), Path::new("dir").join("001-a.png"));
        assert_eq!(error_path(&want), Path::new("dir").join("001-a.err"));
    }

    #[test]
    fn wanted_lists_requests_and_a_missing_folder_gives_none() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("b.want"), "").unwrap();
        std::fs::write(tmp.path().join("b.png"), "").unwrap();
        assert_eq!(wanted(tmp.path()), vec![tmp.path().join("b.want")]);
        assert!(wanted(&tmp.path().join("missing")).is_empty());
    }

    #[test]
    fn a_finished_request_is_removed_and_leaves_no_error() {
        let tmp = tempfile::tempdir().unwrap();
        let want = tmp.path().join("c.want");
        std::fs::write(&want, "").unwrap();
        settle(&want, Ok(()));
        assert!(!want.exists());
        assert!(!error_path(&want).exists());
    }

    #[test]
    fn a_failed_request_is_removed_and_writes_the_reason() {
        let tmp = tempfile::tempdir().unwrap();
        let want = tmp.path().join("d.want");
        std::fs::write(&want, "").unwrap();
        settle(&want, Err(anyhow::anyhow!("no window")));
        assert!(!want.exists());
        assert_eq!(
            std::fs::read_to_string(error_path(&want)).unwrap(),
            "no window"
        );
    }

    #[test]
    fn save_writes_a_png_and_leaves_no_part_file() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("e.png");
        save(&image::RgbaImage::new(2, 2), &out).unwrap();
        let bytes = std::fs::read(&out).unwrap();
        assert_eq!(&bytes[1..4], b"PNG");
        assert!(!out.with_extension("part").exists());
    }

    #[test]
    fn save_fails_when_the_folder_is_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("missing").join("f.png");
        assert!(save(&image::RgbaImage::new(1, 1), &out).is_err());
    }
}
