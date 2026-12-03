use std::path::PathBuf;

use super::{from_drop_effect, Outcome};
use windows::core::HSTRING;
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK};
use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_DataObject, ILFree, SHCreateShellItemArrayFromIDLists, SHDoDragDrop, SHParseDisplayName,
};

struct Pidls(Vec<*mut ITEMIDLIST>);

impl Drop for Pidls {
    fn drop(&mut self) {
        for pidl in &self.0 {
            unsafe { ILFree(Some(*pidl)) };
        }
    }
}

fn parse_all(paths: &[PathBuf]) -> Pidls {
    let mut found = Pidls(Vec::new());
    for path in paths {
        let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
        let parsed =
            unsafe { SHParseDisplayName(&HSTRING::from(path.as_path()), None, &mut pidl, 0, None) };
        if parsed.is_ok() && !pidl.is_null() {
            found.0.push(pidl);
        }
    }
    found
}

fn data_object(pidls: &Pidls) -> Option<IDataObject> {
    let absolute: Vec<*const ITEMIDLIST> = pidls.0.iter().map(|p| *p as *const _).collect();
    let items = unsafe { SHCreateShellItemArrayFromIDLists(&absolute) }.ok()?;
    unsafe { items.BindToHandler(None, &BHID_DataObject) }.ok()
}

pub(super) fn start(paths: &[PathBuf]) -> Outcome {
    let pidls = parse_all(paths);
    if pidls.0.is_empty() {
        return Outcome::Refused;
    }
    let Some(data) = data_object(&pidls) else {
        return Outcome::Refused;
    };
    let effect = unsafe {
        let _ = ReleaseCapture();
        SHDoDragDrop(None, &data, None, DROPEFFECT_COPY | DROPEFFECT_LINK)
    };
    match effect {
        Ok(effect) => from_drop_effect(effect.0),
        Err(_) => Outcome::Refused,
    }
}
