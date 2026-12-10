use crate::services::archive_format::{tar_encoder, Codec, Level};
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, SourceReader};
use std::fs::File;
use std::path::Path;

pub enum Item<'a> {
    Dir(&'a str),
    File(&'a str, &'a [u8]),
    Link(&'a str, &'a str),
    Anti(&'a str),
}

pub const LINK_ATTRIBUTES: u32 = 0x8000 | (0o120777 << 16);

pub fn seven_z(path: &Path, items: &[Item<'_>]) {
    let mut writer = ArchiveWriter::create(path).unwrap();
    let mut entries = Vec::new();
    let mut readers = Vec::new();
    for item in items {
        match item {
            Item::Dir(name) => {
                writer
                    .push_archive_entry(ArchiveEntry::new_directory(name), None::<&[u8]>)
                    .unwrap();
            }
            Item::File(name, body) => {
                let mut entry = ArchiveEntry::new_file(name);
                entry.has_last_modified_date = true;
                entry.last_modified_date = sevenz_rust2::NtTime::try_from(
                    std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_625_134_200),
                )
                .unwrap();
                entries.push(entry);
                readers.push(SourceReader::new(*body));
            }
            Item::Anti(name) => {
                let mut entry = ArchiveEntry::new_file(name);
                entry.is_anti_item = true;
                entry.has_stream = false;
                writer.push_archive_entry(entry, None::<&[u8]>).unwrap();
            }
            Item::Link(name, target) => {
                let mut entry = ArchiveEntry::new_file(name);
                entry.has_windows_attributes = true;
                entry.windows_attributes = LINK_ATTRIBUTES;
                writer
                    .push_archive_entry(entry, Some(target.as_bytes()))
                    .unwrap();
            }
        }
    }
    (!entries.is_empty()).then(|| writer.push_archive_entries(entries, readers).unwrap());
    writer.finish().unwrap();
}

pub fn tar_as(path: &Path, codec: Codec, items: &[Item<'_>]) {
    let encoder = tar_encoder(codec, Level::Fast, File::create(path).unwrap()).unwrap();
    let mut builder = tar::Builder::new(encoder);
    for item in items {
        let mut header = tar::Header::new_gnu();
        header.set_mode(0o644);
        header.set_mtime(1_625_134_200);
        match item {
            Item::Dir(name) => {
                header.set_entry_type(tar::EntryType::Directory);
                header.set_size(0);
                builder.append_data(&mut header, name, &b""[..]).unwrap();
            }
            Item::File(name, body) => {
                header.set_size(body.len() as u64);
                header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
                header.set_cksum();
                builder.append(&header, *body).unwrap();
            }
            Item::Anti(_) => {}
            Item::Link(name, target) => {
                header.set_entry_type(tar::EntryType::Symlink);
                header.set_size(0);
                builder.append_link(&mut header, name, target).unwrap();
            }
        }
    }
    builder.into_inner().unwrap().finish().unwrap();
}
