use serde::Serialize;

use crate::vfs::FileItem;

#[derive(Serialize)]
pub struct DirListing {
    pub ok: bool,
    pub items: Vec<FileItem>,
}
