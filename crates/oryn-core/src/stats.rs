use std::path::{Path, PathBuf};

use sysinfo::{Disks, System};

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
        let disks = self
            .disks
            .iter()
            .map(|d| Volume {
                name: d.name().to_string_lossy().into_owned(),
                mount: d.mount_point().to_path_buf(),
                total: d.total_space(),
                free: d.available_space(),
                removable: d.is_removable(),
            })
            .collect();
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
