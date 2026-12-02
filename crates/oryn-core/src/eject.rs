use std::path::{Path, PathBuf};
use std::process::Command;

use parking_lot::Mutex;

use crate::stats::{drive_letter, Volume};
use crate::tools::launch::Os;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cmd {
    pub program: String,
    pub args: Vec<String>,
}

impl Cmd {
    fn new(program: &str, args: &[&str]) -> Self {
        Self {
            program: program.into(),
            args: args.iter().map(|a| a.to_string()).collect(),
        }
    }
}

pub type Runner = fn(&Cmd) -> Result<(), String>;

static RUNNER: Mutex<Option<Runner>> = Mutex::new(None);

const NETWORK_FS: [&str; 12] = [
    "cifs",
    "smbfs",
    "smb3",
    "afpfs",
    "webdav",
    "davfs",
    "davfs2",
    "sshfs",
    "fuse.sshfs",
    "9p",
    "ncpfs",
    "afs",
];

pub fn is_network_fs(name: &str) -> bool {
    let name = name.trim().to_lowercase();
    name.starts_with("nfs") || NETWORK_FS.contains(&name.as_str())
}

pub fn ejectable(v: &Volume) -> bool {
    v.removable || v.network
}

pub fn set_runner(runner: Option<Runner>) {
    *RUNNER.lock() = runner;
}

pub fn device_for(mounts: &str, mount: &Path) -> Option<String> {
    mounts
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some((fields.next()?, fields.next()?))
        })
        .filter(|(device, at)| device.starts_with("/dev/") && Path::new(&unescape(at)) == mount)
        .map(|(device, _)| unescape(device))
        .next_back()
}

fn unescape(field: &str) -> String {
    field
        .replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

pub fn plan(v: &Volume, os: Os, device: Option<&str>, has_udisks: bool) -> Vec<Cmd> {
    let mount = v.mount.to_string_lossy().into_owned();
    let sync = Cmd::new("sync", &[]);
    match os {
        Os::Mac if v.removable => vec![sync, Cmd::new("diskutil", &["eject", &mount])],
        Os::Mac => vec![sync, Cmd::new("diskutil", &["unmount", &mount])],
        Os::Linux => match device {
            Some(dev) if v.removable && has_udisks => vec![
                sync,
                Cmd::new("udisksctl", &["unmount", "-b", dev]),
                Cmd::new("udisksctl", &["power-off", "-b", dev]),
            ],
            _ => vec![sync, Cmd::new("umount", &[&mount])],
        },
        Os::Windows => {
            let target = windows_target(&mount);
            if v.removable {
                let script = format!(
                    "(New-Object -ComObject Shell.Application).Namespace(17).ParseName('{target}').InvokeVerb('Eject'); Start-Sleep -Seconds 2; if (Test-Path '{target}\\') {{ [Console]::Error.WriteLine('The drive is still in use'); exit 1 }}"
                );
                vec![Cmd::new("powershell", &["-NoProfile", "-Command", &script])]
            } else {
                vec![Cmd::new("net", &["use", &target, "/delete"])]
            }
        }
    }
}

fn windows_target(mount: &str) -> String {
    match drive_letter(mount) {
        Some(letter) => format!("{letter}:"),
        None => mount.into(),
    }
}

pub fn plan_here(v: &Volume) -> Vec<Cmd> {
    let mounts = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    let device = device_for(&mounts, &v.mount);
    plan(v, Os::current(), device.as_deref(), on_path("udisksctl"))
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
        .unwrap_or(false)
}

pub fn run(cmds: &[Cmd]) -> Result<(), String> {
    let runner = (*RUNNER.lock()).unwrap_or(system);
    run_with(cmds, runner)
}

pub fn run_with(cmds: &[Cmd], runner: Runner) -> Result<(), String> {
    cmds.iter().try_for_each(runner)
}

fn system(cmd: &Cmd) -> Result<(), String> {
    let output = Command::new(&cmd.program)
        .args(&cmd.args)
        .output()
        .map_err(|e| format!("{} failed: {e}", cmd.program))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(if stderr.is_empty() {
        format!("{} failed", cmd.program)
    } else {
        stderr
    })
}

pub fn in_use<'a>(v: &Volume, jobs: &'a [(String, Vec<PathBuf>)]) -> Vec<&'a str> {
    jobs.iter()
        .filter(|(_, paths)| paths.iter().any(|p| p.starts_with(&v.mount)))
        .map(|(name, _)| name.as_str())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vol(mount: &str, removable: bool, network: bool) -> Volume {
        Volume {
            name: "USB".into(),
            mount: PathBuf::from(mount),
            total: 100,
            free: 40,
            removable,
            network,
        }
    }

    fn cmd(program: &str, args: &[&str]) -> Cmd {
        Cmd::new(program, args)
    }

    #[test]
    fn network_file_systems_are_recognised_by_name() {
        for name in [
            "nfs",
            "NFS4",
            "smbfs",
            "cifs",
            " afpfs ",
            "webdav",
            "fuse.sshfs",
        ] {
            assert!(is_network_fs(name), "{name}");
        }
        for name in ["apfs", "ext4", "ntfs", "exfat", "vfat", ""] {
            assert!(!is_network_fs(name), "{name}");
        }
    }

    #[test]
    fn only_removable_or_network_drives_can_be_ejected() {
        assert!(ejectable(&vol("/a", true, false)));
        assert!(ejectable(&vol("/a", false, true)));
        assert!(!ejectable(&vol("/a", false, false)));
    }

    #[test]
    fn device_comes_from_the_mount_table() {
        let table = "/dev/sda1 / ext4 rw 0 0\n\
                     proc /proc proc rw 0 0\n\
                     /dev/sdb1 /media/me/MY\\040STICK vfat rw 0 0\n\
                     bad\n\
                     /dev/sdc1 /media/me/other vfat rw 0 0\n\
                     /dev/sdd1 /media/me/other vfat rw 0 0\n";
        let find = |m: &str| device_for(table, Path::new(m));
        assert_eq!(find("/media/me/MY STICK").as_deref(), Some("/dev/sdb1"));
        assert_eq!(find("/media/me/other").as_deref(), Some("/dev/sdd1"));
        assert_eq!(find("/proc"), None);
        assert_eq!(find("/media/me/missing"), None);
        assert_eq!(
            device_for("/dev/a /x\\011y\\012z\\134w t", Path::new("/x\ty\nz\\w")).as_deref(),
            Some("/dev/a")
        );
    }

    #[test]
    fn a_mount_with_a_space_is_found_through_its_octal_escape() {
        let table = "/dev/sdb1 /media/u/My\\040Drive vfat rw 0 0\n";
        assert_eq!(
            device_for(table, Path::new("/media/u/My Drive")).as_deref(),
            Some("/dev/sdb1")
        );
        assert_eq!(device_for(table, Path::new("/media/u/My\\040Drive")), None);
    }

    #[test]
    fn mac_ejects_removable_and_unmounts_network_drives() {
        let sync = cmd("sync", &[]);
        assert_eq!(
            plan(&vol("/Volumes/USB", true, false), Os::Mac, None, false),
            [sync.clone(), cmd("diskutil", &["eject", "/Volumes/USB"])]
        );
        assert_eq!(
            plan(&vol("/Volumes/nas", false, true), Os::Mac, None, false),
            [sync, cmd("diskutil", &["unmount", "/Volumes/nas"])]
        );
    }

    #[test]
    fn linux_unmounts_and_powers_off_with_udisks() {
        let usb = vol("/media/me/USB", true, false);
        assert_eq!(
            plan(&usb, Os::Linux, Some("/dev/sdb1"), true),
            [
                cmd("sync", &[]),
                cmd("udisksctl", &["unmount", "-b", "/dev/sdb1"]),
                cmd("udisksctl", &["power-off", "-b", "/dev/sdb1"]),
            ]
        );
    }

    #[test]
    fn linux_falls_back_to_umount() {
        let umount = [cmd("sync", &[]), cmd("umount", &["/media/me/USB"])];
        let usb = vol("/media/me/USB", true, false);
        assert_eq!(plan(&usb, Os::Linux, Some("/dev/sdb1"), false), umount);
        assert_eq!(plan(&usb, Os::Linux, None, true), umount);
        let nas = vol("/media/me/USB", false, true);
        assert_eq!(plan(&nas, Os::Linux, Some("/dev/sdb1"), true), umount);
    }

    #[test]
    fn windows_ejects_removable_and_disconnects_network_drives() {
        let script = "(New-Object -ComObject Shell.Application).Namespace(17).ParseName('E:').InvokeVerb('Eject'); Start-Sleep -Seconds 2; if (Test-Path 'E:\\') { [Console]::Error.WriteLine('The drive is still in use'); exit 1 }";
        assert_eq!(
            plan(&vol("E:\\", true, false), Os::Windows, None, false),
            [cmd("powershell", &["-NoProfile", "-Command", script])]
        );
        assert_eq!(
            plan(&vol("z:\\", false, true), Os::Windows, None, false),
            [cmd("net", &["use", "Z:", "/delete"])]
        );
        assert_eq!(
            plan(
                &vol("\\\\nas\\share", false, true),
                Os::Windows,
                None,
                false
            ),
            [cmd("net", &["use", "\\\\nas\\share", "/delete"])]
        );
    }

    #[test]
    fn plan_here_targets_the_current_os() {
        let plan = plan_here(&vol("/definitely/not/mounted", true, false));
        assert_eq!(
            plan.first().map(|c| c.program.as_str()),
            Some(if cfg!(windows) { "powershell" } else { "sync" })
        );
    }

    fn pass(_: &Cmd) -> Result<(), String> {
        Ok(())
    }

    fn fail_on_b(c: &Cmd) -> Result<(), String> {
        if c.program == "b" {
            Err(format!("{} refused", c.program))
        } else {
            Ok(())
        }
    }

    #[test]
    fn run_stops_at_the_first_failure() {
        static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
        fn record(c: &Cmd) -> Result<(), String> {
            SEEN.lock().push(c.program.clone());
            fail_on_b(c)
        }
        let cmds = [cmd("a", &[]), cmd("b", &[]), cmd("c", &[])];
        assert_eq!(run_with(&cmds, record), Err("b refused".into()));
        assert_eq!(*SEEN.lock(), ["a", "b"]);
        assert_eq!(run_with(&cmds[..1], pass), Ok(()));
    }

    #[test]
    fn the_runner_override_replaces_the_system_runner() {
        set_runner(Some(fail_on_b));
        let ok = run(&[cmd("a", &[])]);
        let err = run(&[cmd("b", &[])]);
        set_runner(None);
        assert_eq!(ok, Ok(()));
        assert_eq!(err, Err("b refused".into()));
    }

    #[cfg(unix)]
    #[test]
    fn the_system_runner_returns_trimmed_stderr() {
        let sh = |script: &str| cmd("sh", &["-c", script]);
        assert_eq!(system(&sh("exit 0")), Ok(()));
        assert_eq!(
            system(&sh("echo ' Resource busy ' >&2; exit 1")),
            Err("Resource busy".into())
        );
        assert_eq!(system(&sh("exit 2")), Err("sh failed".into()));
        let missing = system(&cmd("oryn-no-such-program", &[])).unwrap_err();
        assert!(
            missing.starts_with("oryn-no-such-program failed"),
            "{missing}"
        );
    }

    #[test]
    fn in_use_names_the_jobs_that_touch_the_volume() {
        let usb = vol("/media/USB", true, false);
        let jobs = vec![
            (
                "copy a".to_string(),
                vec![PathBuf::from("/home/a"), PathBuf::from("/media/USB/x")],
            ),
            ("copy b".to_string(), vec![PathBuf::from("/home/b")]),
            ("copy c".to_string(), vec![PathBuf::from("/media/USB")]),
            ("copy d".to_string(), vec![PathBuf::from("/media/USB2/y")]),
        ];
        assert_eq!(in_use(&usb, &jobs), ["copy a", "copy c"]);
        assert!(in_use(&usb, &[]).is_empty());
    }
}
