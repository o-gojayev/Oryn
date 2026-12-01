use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

use anyhow::{bail, Result};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{render, PixmapSettings, RenderCache, RenderSettings};

const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_SIDE: f32 = 8192.0;
const MAX_PIXELS: f32 = 24_000_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageSize {
    pub width: f32,
    pub height: f32,
}

impl PageSize {
    pub fn scale_for(&self, width: u32) -> f32 {
        if self.width <= 0.0 || self.height <= 0.0 {
            return 1.0;
        }
        let wanted = width.max(1) as f32 / self.width;
        let side = MAX_SIDE / self.width.max(self.height);
        let area = (MAX_PIXELS / (self.width * self.height)).sqrt();
        wanted.min(side).min(area)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub trait PdfDocument: Send {
    fn pages(&self) -> &[PageSize];

    fn render(&self, index: usize, width: u32) -> Result<PageImage>;
}

pub trait PdfEngine: Send + Sync {
    fn open(&self, path: &Path) -> Result<Box<dyn PdfDocument>>;
}

#[derive(Default)]
pub struct HayroEngine;

struct HayroDocument {
    pdf: Pdf,
    sizes: Vec<PageSize>,
}

impl PdfEngine for HayroEngine {
    fn open(&self, path: &Path) -> Result<Box<dyn PdfDocument>> {
        if std::fs::metadata(path)?.len() > MAX_FILE_BYTES {
            bail!("this PDF is too large to preview");
        }
        let data = std::fs::read(path)?;
        let pdf = match catch_unwind(AssertUnwindSafe(|| Pdf::new(data))) {
            Ok(Ok(pdf)) => pdf,
            Ok(Err(LoadPdfError::Decryption(_))) => bail!("this PDF is password-protected"),
            _ => bail!("this PDF is damaged or not a PDF"),
        };
        let sizes = pdf
            .pages()
            .iter()
            .map(|page| {
                let (width, height) = page.render_dimensions();
                PageSize { width, height }
            })
            .collect::<Vec<_>>();
        if sizes.is_empty() {
            bail!("this PDF has no pages");
        }
        Ok(Box::new(HayroDocument { pdf, sizes }))
    }
}

impl PdfDocument for HayroDocument {
    fn pages(&self) -> &[PageSize] {
        &self.sizes
    }

    fn render(&self, index: usize, width: u32) -> Result<PageImage> {
        let Some(size) = self.sizes.get(index) else {
            bail!("page {} is not in this PDF", index + 1);
        };
        let scale = size.scale_for(width);
        let pages = self.pdf.pages();
        let page = &pages[index];
        let pixmap = catch_unwind(AssertUnwindSafe(|| {
            render(
                page,
                &RenderCache::new(),
                &InterpreterSettings::default(),
                &RenderSettings::default(),
                &PixmapSettings {
                    x_scale: scale,
                    y_scale: scale,
                    bg_color: WHITE,
                },
            )
        }))
        .map_err(|_| anyhow::anyhow!("page {} can't be drawn", index + 1))?;
        let (w, h) = (pixmap.width() as u32, pixmap.height() as u32);
        let rgba = pixmap
            .data()
            .iter()
            .flat_map(|p| [p.r, p.g, p.b, p.a])
            .collect();
        Ok(PageImage {
            width: w,
            height: h,
            rgba,
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn sample_pdf(pages: &[(u32, u32)]) -> Vec<u8> {
        sample_pdf_with(pages, "")
    }

    pub fn sample_pdf_with(pages: &[(u32, u32)], trailer: &str) -> Vec<u8> {
        let mut objects: Vec<String> = Vec::new();
        let kids: Vec<String> = (0..pages.len())
            .map(|i| format!("{} 0 R", 3 + i * 2))
            .collect();
        objects.push("<< /Type /Catalog /Pages 2 0 R >>".into());
        objects.push(format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            pages.len()
        ));
        for (i, (w, h)) in pages.iter().enumerate() {
            let content = "0 0 0 rg 10 10 30 30 re f";
            objects.push(format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Contents {} 0 R >>",
                4 + i * 2
            ));
            objects.push(format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            ));
        }
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
        );
        for off in offsets {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R {trailer}>>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    fn write(dir: &tempfile::TempDir, name: &str, data: &[u8]) -> std::path::PathBuf {
        let path = dir.path().join(name);
        std::fs::write(&path, data).unwrap();
        path
    }

    #[test]
    fn opens_pages_and_draws_them_at_the_asked_width() {
        let dir = tempfile::tempdir().unwrap();
        let path = write(&dir, "a.pdf", &sample_pdf(&[(200, 100), (100, 200)]));
        let doc = HayroEngine.open(&path).unwrap();
        assert_eq!(
            doc.pages(),
            &[
                PageSize {
                    width: 200.0,
                    height: 100.0
                },
                PageSize {
                    width: 100.0,
                    height: 200.0
                }
            ]
        );
        let page = doc.render(0, 400).unwrap();
        assert_eq!((page.width, page.height), (400, 200));
        assert_eq!(page.rgba.len(), 400 * 200 * 4);
        assert_eq!(&page.rgba[..4], &[255, 255, 255, 255]);
        let bottom_left = ((200 - 40) * 400 + 40) * 4;
        assert_eq!(&page.rgba[bottom_left..bottom_left + 3], &[0, 0, 0]);
        let err = doc.render(5, 400).unwrap_err().to_string();
        assert_eq!(err, "page 6 is not in this PDF");
    }

    #[test]
    fn broken_and_empty_files_are_explained() {
        let dir = tempfile::tempdir().unwrap();
        let junk = write(&dir, "junk.pdf", b"hello");
        let err = HayroEngine.open(&junk).err().unwrap().to_string();
        assert_eq!(err, "this PDF is damaged or not a PDF");
        let none = write(&dir, "none.pdf", &sample_pdf(&[]));
        let err = HayroEngine.open(&none).err().unwrap().to_string();
        assert!(
            err.contains("no pages") || err.contains("damaged"),
            "got: {err}"
        );
        assert!(HayroEngine.open(&dir.path().join("gone.pdf")).is_err());
    }

    #[test]
    fn huge_pages_are_scaled_down_to_a_safe_size() {
        let page = PageSize {
            width: 600.0,
            height: 800.0,
        };
        assert_eq!(page.scale_for(1200), 2.0);
        let poster = PageSize {
            width: 14400.0,
            height: 14400.0,
        };
        assert!(poster.scale_for(1200) * 14400.0 <= MAX_SIDE);
        let strip = PageSize {
            width: 100.0,
            height: 5000.0,
        };
        let s = strip.scale_for(4000);
        assert!(s * 5000.0 <= MAX_SIDE && s * s * 500_000.0 <= MAX_PIXELS);
        let empty = PageSize {
            width: 0.0,
            height: 10.0,
        };
        assert_eq!(empty.scale_for(100), 1.0);
    }

    #[test]
    fn oversized_files_are_refused_before_reading() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.pdf");
        std::fs::File::create(&path)
            .unwrap()
            .set_len(MAX_FILE_BYTES + 1)
            .unwrap();
        let err = HayroEngine.open(&path).err().unwrap().to_string();
        assert_eq!(err, "this PDF is too large to preview");
    }

    #[test]
    fn password_protected_files_say_so() {
        let dir = tempfile::tempdir().unwrap();
        let key = format!("<{}>", "ab".repeat(32));
        let encrypt = format!(
            "/Encrypt << /Filter /Standard /V 2 /R 3 /Length 128 /O {key} /U {key} /P -4 >> /ID [<00> <00>] "
        );
        let path = write(
            &dir,
            "locked.pdf",
            &sample_pdf_with(&[(100, 100)], &encrypt),
        );
        let err = HayroEngine.open(&path).err().unwrap().to_string();
        assert_eq!(err, "this PDF is password-protected");
    }
}
