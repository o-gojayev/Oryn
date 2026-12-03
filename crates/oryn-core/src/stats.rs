use std::path::{Path, PathBuf};

use sysinfo::{Disk, Disks, System};

use crate::eject::is_network_fs;
use crate::network_drives::network_volumes;
use crate::tools::launch::Os;

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub cpu: f32,
    pub cores: Vec<f32>,
    pub mem_used: u64,
    pub mem_total: u64,
    pub swap_used: u64,
    pub swap_total: u64,
    pub disks: Vec<Volume>,
    pub uptime_secs: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    pub name: String,
    pub mount: PathBuf,
    pub total: u64,
    pub free: u64,
    pub removable: bool,
    pub network: bool,
}

pub struct Sampler {
    system: System,
    disks: Disks,
}

impl Sampler {
    pub fn new() -> Result<Self, sysinfo::Error> {
        Ok(Self {
            system: System::new()?,
            disks: Disks::new_with_refreshed_list()?,
        })
    }

    pub fn sample(&mut self) -> Snapshot {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.disks.refresh(true);
        let disks = self.disks.iter().map(volume_of).collect();
        Snapshot {
            cpu: self.system.global_cpu_usage(),
            cores: self.system.cpus().iter().map(|c| c.usage()).collect(),
            mem_used: self.system.used_memory(),
            mem_total: self.system.total_memory(),
            swap_used: self.system.used_swap(),
            swap_total: self.system.total_swap(),
            disks: real_volumes(disks),
            uptime_secs: System::uptime().unwrap_or(0),
        }
    }
}

fn volume_of(d: &Disk) -> Volume {
    Volume {
        name: d.name().to_string_lossy().into_owned(),
        mount: d.mount_point().to_path_buf(),
        total: d.total_space(),
        free: d.available_space(),
        removable: d.is_removable(),
        network: is_network_fs(&d.file_system().to_string_lossy()),
    }
}

pub fn list_volumes() -> Vec<Volume> {
    volumes_or_none(Disks::new_with_refreshed_list(), network_volumes())
}

fn volumes_or_none<E>(disks: Result<Disks, E>, network: Vec<Volume>) -> Vec<Volume> {
    let mut vols: Vec<Volume> = match disks {
        Ok(disks) => disks.iter().map(volume_of).collect(),
        Err(_) => Vec::new(),
    };
    vols.extend(network);
    real_volumes(vols)
}

pub fn volume_label(v: &Volume, os: Os) -> String {
    let (name, letter) = volume_label_parts(v, os);
    name + &letter
}

pub fn volume_label_parts(v: &Volume, os: Os) -> (String, String) {
    let mount = v.mount.to_string_lossy();
    let name = v.name.trim();
    if let (Os::Windows, Some(letter)) = (os, drive_letter(&mount)) {
        let base = if name.is_empty() { "Local Disk" } else { name };
        return (base.into(), format!(" ({letter}:)"));
    }
    (plain_label(v, &mount, name, os), String::new())
}

fn plain_label(v: &Volume, mount: &str, name: &str, os: Os) -> String {
    if mount == "/" {
        match os {
            Os::Linux => return "File System".into(),
            Os::Mac if name.is_empty() => return "Macintosh HD".into(),
            _ => {}
        }
    }
    if !name.is_empty() {
        return name.into();
    }
    match v.mount.file_name() {
        Some(folder) => folder.to_string_lossy().into_owned(),
        None => mount.into(),
    }
}

pub(crate) fn drive_letter(mount: &str) -> Option<char> {
    let mut chars = mount.chars();
    match (chars.next(), chars.next()) {
        (Some(letter), Some(':')) if letter.is_ascii_alphabetic() => {
            Some(letter.to_ascii_uppercase())
        }
        _ => None,
    }
}

pub fn volume_icon(v: &Volume) -> &'static str {
    if v.removable {
        "usb"
    } else {
        "hard-drive"
    }
}

pub fn percent(used: u64, total: u64) -> f32 {
    if total == 0 {
        return 0.0;
    }
    (used as f64 / total as f64 * 100.0).clamp(0.0, 100.0) as f32
}

pub fn uptime_text(secs: u64) -> String {
    let (days, hours, mins) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    if days > 0 {
        format!("{days} d {hours} h")
    } else if hours > 0 {
        format!("{hours} h {mins} m")
    } else {
        format!("{mins} m")
    }
}

const PSEUDO_ROOTS: [&str; 6] = ["/System/Volumes", "/proc", "/sys", "/dev", "/run", "/snap"];

pub fn real_volumes(vols: Vec<Volume>) -> Vec<Volume> {
    let mut kept: Vec<Volume> = Vec::new();
    for vol in vols {
        let pseudo = PSEUDO_ROOTS
            .iter()
            .any(|root| vol.mount.starts_with(Path::new(root)));
        let seen = kept.iter().any(|k| k.mount == vol.mount);
        if vol.total > 0 && !pseudo && !seen {
            kept.push(vol);
        }
    }
    kept.sort_by(|a, b| a.mount.cmp(&b.mount));
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vol(mount: &str, total: u64) -> Volume {
        Volume {
            name: mount.into(),
            mount: PathBuf::from(mount),
            total,
            free: 0,
            removable: false,
            network: false,
        }
    }

    #[test]
    fn percent_is_zero_without_a_total_and_clamped() {
        assert_eq!(percent(5, 0), 0.0);
        assert_eq!(percent(0, 0), 0.0);
        assert_eq!(percent(25, 100), 25.0);
        assert_eq!(percent(300, 100), 100.0);
        assert_eq!(percent(0, 100), 0.0);
    }

    #[test]
    fn uptime_reads_in_the_two_largest_units() {
        assert_eq!(uptime_text(0), "0 m");
        assert_eq!(uptime_text(7 * 60), "7 m");
        assert_eq!(uptime_text(5 * 3600 + 12 * 60), "5 h 12 m");
        assert_eq!(uptime_text(3 * 86_400 + 4 * 3600 + 59), "3 d 4 h");
    }

    #[test]
    fn real_volumes_drops_empty_system_and_pseudo_mounts() {
        let kept = real_volumes(vec![
            vol("/", 100),
            vol("/System/Volumes/Data", 100),
            vol("/System/Volumes/VM", 100),
            vol("/proc", 100),
            vol("/sys/fs/cgroup", 100),
            vol("/dev", 100),
            vol("/run/user/1000", 100),
            vol("/snap/core/1", 100),
            vol("/Volumes/Backup", 100),
            vol("/empty", 0),
        ]);
        let mounts: Vec<_> = kept.iter().map(|v| v.mount.clone()).collect();
        assert_eq!(
            mounts,
            [PathBuf::from("/"), PathBuf::from("/Volumes/Backup")]
        );
    }

    #[test]
    fn real_volumes_keeps_one_entry_per_mount_sorted_by_path() {
        let kept = real_volumes(vec![
            vol("/Volumes/b", 10),
            vol("/Volumes/a", 10),
            vol("/Volumes/b", 20),
        ]);
        let mounts: Vec<_> = kept.iter().map(|v| v.mount.clone()).collect();
        assert_eq!(
            mounts,
            [PathBuf::from("/Volumes/a"), PathBuf::from("/Volumes/b")]
        );
        assert_eq!(kept[1].total, 10);
    }

    fn named(name: &str, mount: &str, removable: bool) -> Volume {
        Volume {
            name: name.into(),
            mount: PathBuf::from(mount),
            total: 100,
            free: 40,
            removable,
            network: false,
        }
    }

    #[test]
    fn volume_label_names_the_system_volume_per_os() {
        assert_eq!(
            volume_label(&named("", "/", false), Os::Linux),
            "File System"
        );
        assert_eq!(
            volume_label(&named("Macintosh HD", "/", false), Os::Mac),
            "Macintosh HD"
        );
        assert_eq!(
            volume_label(&named("", "/", false), Os::Mac),
            "Macintosh HD"
        );
    }

    #[test]
    fn volume_label_uses_drive_letters_on_windows() {
        assert_eq!(
            volume_label(&named("", "C:\\", false), Os::Windows),
            "Local Disk (C:)"
        );
        assert_eq!(
            volume_label(&named("System", "C:\\", false), Os::Windows),
            "System (C:)"
        );
        assert_eq!(
            volume_label(&named("", "D:\\", true), Os::Windows),
            "Local Disk (D:)"
        );
    }

    #[test]
    fn volume_label_parts_keep_the_drive_letter_apart_on_windows() {
        let parts =
            |name: &str, mount: &str| volume_label_parts(&named(name, mount, false), Os::Windows);
        assert_eq!(
            parts("Samsung Backup Disk", "E:\\"),
            ("Samsung Backup Disk".into(), " (E:)".into())
        );
        assert_eq!(
            parts("projects (\\\\fileserver01)", "P:\\"),
            ("projects (\\\\fileserver01)".into(), " (P:)".into())
        );
        assert_eq!(parts("", "c:\\"), ("Local Disk".into(), " (C:)".into()));
        assert_eq!(
            parts("data", "C:\\mnt\\data"),
            ("data".into(), " (C:)".into())
        );
        assert_eq!(parts("", "/"), ("/".into(), String::new()));
    }

    #[test]
    fn volume_label_parts_have_no_letter_on_macos_and_linux() {
        for os in [Os::Mac, Os::Linux] {
            for (name, mount) in [("USB", "/Volumes/USB"), ("", "/"), ("odd", "E:\\")] {
                let v = named(name, mount, false);
                assert_eq!(
                    volume_label_parts(&v, os),
                    (volume_label(&v, os), String::new())
                );
            }
        }
    }

    #[test]
    fn volume_label_falls_back_to_the_folder_name() {
        assert_eq!(
            volume_label(&named("USB", "/Volumes/USB", true), Os::Mac),
            "USB"
        );
        assert_eq!(
            volume_label(&named("", "/Volumes/USB", true), Os::Mac),
            "USB"
        );
        assert_eq!(
            volume_label(&named("", "/media/user/USB", true), Os::Linux),
            "USB"
        );
        assert_eq!(
            volume_label(&named("  ", "/mnt/data", false), Os::Linux),
            "data"
        );
    }

    #[test]
    fn volume_label_shows_the_mount_as_a_last_resort() {
        assert_eq!(volume_label(&named("", "/", false), Os::Windows), "/");
    }

    #[test]
    fn volume_icon_marks_removable_drives() {
        assert_eq!(volume_icon(&named("USB", "/Volumes/USB", true)), "usb");
        assert_eq!(volume_icon(&named("", "/", false)), "hard-drive");
    }

    #[test]
    fn list_volumes_reads_at_least_one_disk() {
        assert!(!list_volumes().is_empty());
    }

    #[test]
    fn a_failed_disk_list_gives_no_volumes() {
        assert!(volumes_or_none::<&str>(Err("no disk list"), Vec::new()).is_empty());
    }

    #[test]
    fn a_failed_disk_list_still_shows_network_drives() {
        let mut share = named("photos (\\\\nas)", "Z:\\", false);
        share.network = true;
        let kept = volumes_or_none::<&str>(Err("no disk list"), vec![share.clone()]);
        assert_eq!(kept, [share]);
    }

    #[test]
    fn sampler_reports_memory_and_a_volume() {
        let mut sampler = Sampler::new().expect("sampler");
        let snap = sampler.sample();
        assert!(snap.mem_total > 0);
        assert!(snap.mem_used <= snap.mem_total);
        assert!(!snap.disks.is_empty());
        assert!(snap.cpu >= 0.0 && snap.cpu <= 100.0);
        assert!(!snap.cores.is_empty());
    }
}
