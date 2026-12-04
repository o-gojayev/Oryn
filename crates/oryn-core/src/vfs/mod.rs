mod router;
pub mod types;
mod providers {
    pub mod local;
    pub mod remote;
    pub mod tar;
    pub mod zip;
}

pub use providers::remote::CLOSED;
pub(crate) use router::split_archive;
pub use router::{is_archive_file, is_virtual, VfsRouter};
pub use types::{FileItem, VirtualFileSystem};
