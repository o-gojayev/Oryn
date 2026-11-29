use std::path::Path;
use std::sync::Arc;

use anyhow::{Result, bail};
use oryn_core::office::OfficeReaders;
use oryn_core::pdf::{PageImage, PageSize, PdfDocument, PdfEngine};

use super::DocumentServices;

pub struct FakePdf;

struct FakeDoc(Vec<PageSize>);

impl PdfEngine for FakePdf {
    fn open(&self, path: &Path) -> Result<Box<dyn PdfDocument>> {
        if path.to_string_lossy().contains("broken") {
            bail!("this PDF is damaged or not a PDF");
        }
        let size = PageSize {
            width: 100.0,
            height: 150.0,
        };
        Ok(Box::new(FakeDoc(vec![size; 40])))
    }
}

impl PdfDocument for FakeDoc {
    fn pages(&self) -> &[PageSize] {
        &self.0
    }

    fn render(&self, index: usize, width: u32) -> Result<PageImage> {
        match index {
            1 => bail!("page 2 can't be drawn"),
            2 => Ok(PageImage {
                width: 2,
                height: 2,
                rgba: vec![0; 3],
            }),
            _ => Ok(PageImage {
                width: width.min(4),
                height: 6,
                rgba: [10, 20, 30, 255].repeat(width.min(4) as usize * 6),
            }),
        }
    }
}

pub fn services() -> DocumentServices {
    DocumentServices {
        pdf: Arc::new(FakePdf),
        office: Arc::new(OfficeReaders::default()),
    }
}
