mod router;
pub mod types;
mod providers {
    pub mod listing;
    pub mod local;
    pub mod remote;
    pub mod sevenz;
    pub mod tar;
    pub mod zip;
}

pub use providers::remote::CLOSED;
pub use router::{is_archive_file, is_virtual, VfsRouter};
pub(crate) use router::{is_plain_name, split_archive};
pub use types::{FileItem, VirtualFileSystem};
