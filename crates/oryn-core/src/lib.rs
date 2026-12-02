#![allow(deprecated, clippy::permissions_set_readonly_false)]

pub mod archive;
pub mod batch;
pub mod bookmarks;
pub mod clash;
pub mod cloud;
pub mod compare;
pub mod disk_space;
pub mod events;
pub mod favorites;
pub mod folder_sizes;
pub mod folder_views;
pub mod format;
pub mod fs_safe;
pub mod git;
pub mod icons;
pub mod job_queue;
pub mod media;
pub mod name_index;
pub mod office;
pub mod paths;
pub mod pdf;
pub mod preview;
pub mod recent;
pub mod replace;
pub mod search;
pub mod services;
pub mod settings;
pub mod stats;
pub mod thumbs;
pub mod tools;
pub mod ui;
pub mod undo;
pub mod update;
pub mod vfs;
pub mod zip_extract;

pub use services::fs_listing::{list_dir, ListItem};
