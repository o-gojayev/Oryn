use super::{each_item, unreadable, Item, Stoppable};
use crate::services::archive_format::{tar_encoder, Codec, Level};
use anyhow::Result;
use std::fs::File;
use std::path::PathBuf;
use tar::{EntryType, Header, HeaderMode};

pub(super) fn write_tar(
    sources: &[PathBuf],
    file: File,
    codec: Codec,
    level: Level,
    cancelled: &dyn Fn() -> bool,
) -> Result<()> {
    let mut builder = tar::Builder::new(tar_encoder(codec, level, file)?);
    builder.follow_symlinks(false);
    builder.mode(HeaderMode::Complete);

    each_item(sources, cancelled, |name, item| {
        match item {
            Item::Dir(path) => builder.append_dir(name, path)?,
            Item::File(path) => {
                let file = File::open(path).map_err(|e| unreadable(path, e))?;
                let meta = file.metadata().map_err(|e| unreadable(path, e))?;
                let mut header = Header::new_gnu();
                header.set_metadata_in_mode(&meta, HeaderMode::Complete);
                builder
                    .append_data(&mut header, name, Stoppable::new(file, cancelled))
                    .map_err(|e| unreadable(path, e))?;
            }
            Item::Link(target) => {
                let mut header = Header::new_gnu();
                header.set_entry_type(EntryType::Symlink);
                header.set_mode(0o777);
                header.set_size(0);
                builder.append_link(&mut header, name, &target)?;
            }
        }
        Ok(())
    })?;

    builder.into_inner()?.finish()?;
    Ok(())
}
