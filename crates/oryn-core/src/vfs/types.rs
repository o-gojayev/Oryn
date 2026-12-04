use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileItem {
    pub display: String,
    pub base: String,
    #[serde(rename = "isDir")]
    pub is_dir: bool,
    pub size: Option<u64>,
    pub mtime: String,
}

pub enum ArchiveEntry<'a> {
    Dir,
    File(&'a mut dyn std::io::Read),
    HardLink(Option<String>),
    Link(std::path::PathBuf),
}

pub trait VirtualFileSystem: Send + Sync {
    fn read_dir(&self, path: &str) -> Result<Vec<FileItem>>;

    fn extract_to(&self, _src_path: &str, _dst: &std::path::Path) -> Result<()> {
        Err(anyhow::anyhow!(
            "extract_to is not supported by this provider"
        ))
    }

    fn extract_to_with(
        &self,
        src_path: &str,
        dst: &std::path::Path,
        _cancelled: &dyn Fn() -> bool,
    ) -> Result<()> {
        self.extract_to(src_path, dst)
    }

    fn walk_under(
        &self,
        _src_path: &str,
        _cancelled: &dyn Fn() -> bool,
        _visit: &mut dyn FnMut(&str, ArchiveEntry<'_>) -> Result<()>,
    ) -> Result<()> {
        Err(anyhow::anyhow!(
            "walk_under is not supported by this provider"
        ))
    }
}

pub(crate) const MAX_VFS_EXTRACT_BYTES: u64 = 2 * 1024 * 1024 * 1024;
