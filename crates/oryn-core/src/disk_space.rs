use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskSpace {
    pub total: u64,
    pub free: u64,
}

impl DiskSpace {
    pub fn used_fraction(self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        let used = self.total - self.free.min(self.total);
        used as f32 / self.total as f32
    }
}

#[cfg(unix)]
#[allow(clippy::unnecessary_cast)]
pub fn disk_space(path: &Path) -> Option<DiskSpace> {
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    let block = stat.f_frsize as u64;
    Some(DiskSpace {
        total: stat.f_blocks as u64 * block,
        free: stat.f_bavail as u64 * block,
    })
}

#[cfg(windows)]
pub fn disk_space(path: &Path) -> Option<DiskSpace> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let (mut free, mut total) = (0u64, 0u64);
    unsafe {
        GetDiskFreeSpaceExW(
            &HSTRING::from(path),
            Some(&mut free),
            Some(&mut total),
            None,
        )
    }
    .ok()?;
    Some(DiskSpace { total, free })
}

#[cfg(not(any(unix, windows)))]
pub fn disk_space(_path: &Path) -> Option<DiskSpace> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn used_fraction_handles_empty_and_full_disks() {
        let space = |total, free| DiskSpace { total, free };
        assert_eq!(space(0, 0).used_fraction(), 0.0);
        assert_eq!(space(100, 25).used_fraction(), 0.75);
        assert_eq!(space(100, 0).used_fraction(), 1.0);
        assert_eq!(space(100, 500).used_fraction(), 0.0);
    }

    #[test]
    fn reads_the_disk_that_holds_the_temp_dir() {
        let space = disk_space(&std::env::temp_dir()).expect("disk space");
        assert!(space.total > 0);
        assert!(space.free <= space.total);
    }

    #[test]
    fn missing_path_has_no_disk_space() {
        assert_eq!(disk_space(Path::new("/no/such/oryn/path")), None);
    }
}
