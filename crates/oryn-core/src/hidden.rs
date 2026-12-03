use std::fs::Metadata;

pub fn is_hidden(name: &str, meta: Option<&Metadata>) -> bool {
    name.starts_with('.') || meta.is_some_and(flagged)
}

#[cfg(windows)]
fn flagged(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0
}

#[cfg(target_os = "macos")]
fn flagged(meta: &Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    const UF_HIDDEN: u32 = 0x8000;
    meta.st_flags() & UF_HIDDEN != 0
}

#[cfg(not(any(windows, target_os = "macos")))]
fn flagged(_: &Metadata) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dot_name_is_hidden_on_every_system() {
        assert!(is_hidden(".env", None));
        assert!(!is_hidden("notes.txt", None));
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn a_flagged_item_is_hidden_on_windows_and_macos() {
        use std::process::Command;
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("plain.txt");
        std::fs::write(&file, "x").unwrap();
        assert!(!is_hidden(
            "plain.txt",
            Some(&std::fs::metadata(&file).unwrap())
        ));
        #[cfg(target_os = "macos")]
        let status = Command::new("chflags").arg("hidden").arg(&file).status();
        #[cfg(windows)]
        let status = Command::new("attrib").arg("+h").arg(&file).status();
        assert!(status.unwrap().success());
        assert!(is_hidden(
            "plain.txt",
            Some(&std::fs::metadata(&file).unwrap())
        ));
    }
}
