use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::thread;

use parking_lot::{Condvar, Mutex};

use crate::stats::Volume;

#[derive(Default)]
pub struct NetworkDrives {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    idle: Condvar,
}

#[derive(Default)]
struct State {
    drives: BTreeMap<PathBuf, Drive>,
    busy: BTreeSet<PathBuf>,
}

struct Drive {
    share: String,
    answer: Option<(u64, u64)>,
}

static NETWORK: LazyLock<NetworkDrives> = LazyLock::new(NetworkDrives::default);

pub fn network_volumes() -> Vec<Volume> {
    NETWORK.volumes(&pairs(), probe)
}

pub fn share_name(share: &str) -> String {
    let parts: Vec<&str> = share.trim_matches('\\').split('\\').collect();
    match parts.split_last() {
        Some((leaf, rest)) if !rest.is_empty() => format!("{leaf} (\\\\{})", rest.join("\\")),
        _ => share.into(),
    }
}

impl NetworkDrives {
    pub fn volumes<F>(&self, mounts: &[(PathBuf, String)], probe: F) -> Vec<Volume>
    where
        F: Fn(&Path) -> Option<(u64, u64)> + Clone + Send + 'static,
    {
        let mut state = self.shared.state.lock();
        let State { drives, busy } = &mut *state;
        drives.retain(|mount, _| mounts.iter().any(|(m, _)| m == mount));
        for (mount, share) in mounts {
            let drive = drives.entry(mount.clone()).or_insert_with(|| Drive {
                share: share.clone(),
                answer: None,
            });
            if drive.share != *share {
                *drive = Drive {
                    share: share.clone(),
                    answer: None,
                };
            }
            if busy.insert(mount.clone()) {
                spawn(
                    self.shared.clone(),
                    probe.clone(),
                    mount.clone(),
                    share.clone(),
                );
            }
        }
        drives
            .iter()
            .filter_map(|(mount, drive)| {
                let (total, free) = drive.answer?;
                Some(Volume {
                    name: share_name(&drive.share),
                    mount: mount.clone(),
                    total,
                    free,
                    removable: false,
                    network: true,
                })
            })
            .collect()
    }

    #[cfg(test)]
    fn wait_until_idle(&self, mount: &str) {
        let mut state = self.shared.state.lock();
        while state.busy.contains(Path::new(mount)) {
            self.shared.idle.wait(&mut state);
        }
    }
}

fn spawn<F>(shared: Arc<Shared>, probe: F, mount: PathBuf, share: String)
where
    F: Fn(&Path) -> Option<(u64, u64)> + Send + 'static,
{
    thread::spawn(move || {
        let answer = probe(&mount);
        let mut state = shared.state.lock();
        state.busy.remove(&mount);
        if let Some(drive) = state.drives.get_mut(&mount).filter(|d| d.share == share) {
            drive.answer = answer;
        }
        drop(state);
        shared.idle.notify_all();
    });
}

#[cfg(windows)]
use windows_drives::{pairs, probe};

#[cfg(not(windows))]
fn pairs() -> Vec<(PathBuf, String)> {
    Vec::new()
}

#[cfg(not(windows))]
fn probe(_: &Path) -> Option<(u64, u64)> {
    None
}

#[cfg(windows)]
mod windows_drives {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::NetworkManagement::WNet::WNetGetConnectionW;
    use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetLogicalDrives};

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn pairs() -> Vec<(PathBuf, String)> {
        let bits = unsafe { GetLogicalDrives() };
        (0..26u32)
            .filter(|&bit| bits & (1 << bit) != 0)
            .filter_map(|bit| {
                let letter = char::from(b'A' + bit as u8);
                let local = wide(OsStr::new(&format!("{letter}:")));
                let mut buf = [0u16; 1024];
                let mut len = buf.len() as u32;
                let status = unsafe {
                    WNetGetConnectionW(
                        PCWSTR(local.as_ptr()),
                        Some(PWSTR(buf.as_mut_ptr())),
                        &mut len,
                    )
                };
                if status.0 != 0 {
                    return None;
                }
                let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                Some((
                    PathBuf::from(format!("{letter}:\\")),
                    String::from_utf16_lossy(&buf[..end]),
                ))
            })
            .collect()
    }

    pub fn probe(mount: &Path) -> Option<(u64, u64)> {
        let path = wide(mount.as_os_str());
        let (mut free, mut total) = (0u64, 0u64);
        unsafe {
            GetDiskFreeSpaceExW(
                PCWSTR(path.as_ptr()),
                Some(&mut free as *mut u64),
                Some(&mut total as *mut u64),
                None,
            )
        }
        .ok()?;
        Some((total, free))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{self, Receiver, Sender};

    use super::*;

    type Sizes = Option<(u64, u64)>;

    struct Fake {
        gates: BTreeMap<PathBuf, Mutex<Receiver<Sizes>>>,
        calls: AtomicUsize,
    }

    impl Fake {
        fn answer(&self, mount: &Path) -> Sizes {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.gates[mount].lock().recv().ok().flatten()
        }
    }

    fn fake(mounts: &[&str]) -> (Arc<Fake>, BTreeMap<PathBuf, Sender<Sizes>>) {
        let mut gates = BTreeMap::new();
        let mut senders = BTreeMap::new();
        for mount in mounts {
            let (tx, rx) = mpsc::channel();
            gates.insert(PathBuf::from(mount), Mutex::new(rx));
            senders.insert(PathBuf::from(mount), tx);
        }
        let fake = Fake {
            gates,
            calls: AtomicUsize::new(0),
        };
        (Arc::new(fake), senders)
    }

    fn probe_of(fake: &Arc<Fake>) -> impl Fn(&Path) -> Sizes + Clone + Send + 'static {
        let fake = fake.clone();
        move |mount: &Path| fake.answer(mount)
    }

    fn answer(senders: &BTreeMap<PathBuf, Sender<Sizes>>, mount: &str, sizes: Sizes) {
        senders[Path::new(mount)].send(sizes).unwrap();
    }

    fn pair(mount: &str, share: &str) -> (PathBuf, String) {
        (PathBuf::from(mount), share.into())
    }

    fn drive(mount: &str, name: &str, total: u64, free: u64) -> Volume {
        Volume {
            name: name.into(),
            mount: PathBuf::from(mount),
            total,
            free,
            removable: false,
            network: true,
        }
    }

    #[test]
    fn network_drives_name_a_share_the_way_explorer_does() {
        assert_eq!(share_name("\\\\nas\\photos"), "photos (\\\\nas)");
        assert_eq!(
            share_name("\\\\nas\\photos\\2024"),
            "2024 (\\\\nas\\photos)"
        );
        assert_eq!(share_name("\\\\nas\\photos\\"), "photos (\\\\nas)");
        assert_eq!(share_name("\\\\nas"), "\\\\nas");
    }

    #[test]
    fn network_drives_answer_once_a_probe_returns_sizes() {
        let (fake, tx) = fake(&["Z:\\"]);
        let nd = NetworkDrives::default();
        let mounts = [pair("Z:\\", "\\\\nas\\photos")];

        assert!(nd.volumes(&mounts, probe_of(&fake)).is_empty());
        answer(&tx, "Z:\\", Some((100, 40)));
        nd.wait_until_idle("Z:\\");

        assert_eq!(
            nd.volumes(&mounts, probe_of(&fake)),
            [drive("Z:\\", "photos (\\\\nas)", 100, 40)]
        );
    }

    #[test]
    fn network_drives_that_do_not_answer_are_left_out_and_do_not_hold_up_the_others() {
        let (fake, tx) = fake(&["Z:\\", "Y:\\"]);
        let nd = NetworkDrives::default();
        let mounts = [
            pair("Z:\\", "\\\\nas\\photos"),
            pair("Y:\\", "\\\\nas\\docs"),
        ];

        assert!(nd.volumes(&mounts, probe_of(&fake)).is_empty());
        answer(&tx, "Y:\\", Some((50, 5)));
        nd.wait_until_idle("Y:\\");
        assert_eq!(
            nd.volumes(&mounts, probe_of(&fake)),
            [drive("Y:\\", "docs (\\\\nas)", 50, 5)]
        );

        answer(&tx, "Z:\\", Some((100, 40)));
        nd.wait_until_idle("Z:\\");
        assert_eq!(
            nd.volumes(&mounts, probe_of(&fake)),
            [
                drive("Y:\\", "docs (\\\\nas)", 50, 5),
                drive("Z:\\", "photos (\\\\nas)", 100, 40)
            ]
        );
    }

    #[test]
    fn network_drives_keep_the_last_size_while_a_slow_probe_runs() {
        let (fake, tx) = fake(&["Z:\\"]);
        let nd = NetworkDrives::default();
        let mounts = [pair("Z:\\", "\\\\nas\\photos")];

        nd.volumes(&mounts, probe_of(&fake));
        answer(&tx, "Z:\\", Some((100, 40)));
        nd.wait_until_idle("Z:\\");
        nd.volumes(&mounts, probe_of(&fake));

        assert_eq!(
            nd.volumes(&mounts, probe_of(&fake)),
            [drive("Z:\\", "photos (\\\\nas)", 100, 40)]
        );
    }

    #[test]
    fn network_drives_lose_the_last_size_when_a_probe_gives_no_answer() {
        let (fake, tx) = fake(&["Z:\\"]);
        let nd = NetworkDrives::default();
        let mounts = [pair("Z:\\", "\\\\nas\\photos")];

        nd.volumes(&mounts, probe_of(&fake));
        answer(&tx, "Z:\\", Some((100, 40)));
        nd.wait_until_idle("Z:\\");
        nd.volumes(&mounts, probe_of(&fake));
        answer(&tx, "Z:\\", None);
        nd.wait_until_idle("Z:\\");

        assert!(nd.volumes(&mounts, probe_of(&fake)).is_empty());
    }

    #[test]
    fn network_drives_leave_the_list_when_disconnected() {
        let (fake, tx) = fake(&["Z:\\"]);
        let nd = NetworkDrives::default();
        let mounts = [pair("Z:\\", "\\\\nas\\photos")];

        nd.volumes(&mounts, probe_of(&fake));
        answer(&tx, "Z:\\", Some((100, 40)));
        nd.wait_until_idle("Z:\\");
        assert_eq!(nd.volumes(&mounts, probe_of(&fake)).len(), 1);

        assert!(nd.volumes(&[], probe_of(&fake)).is_empty());
        assert!(nd.volumes(&mounts, probe_of(&fake)).is_empty());
    }

    #[test]
    fn network_drives_run_one_probe_per_drive_at_a_time() {
        let (fake, tx) = fake(&["Z:\\"]);
        let nd = NetworkDrives::default();
        let mounts = [pair("Z:\\", "\\\\nas\\photos")];

        nd.volumes(&mounts, probe_of(&fake));
        nd.volumes(&mounts, probe_of(&fake));
        answer(&tx, "Z:\\", Some((100, 40)));
        nd.wait_until_idle("Z:\\");

        assert_eq!(fake.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn network_drives_show_only_the_new_share_after_a_reconnect_on_the_same_letter() {
        let (fake, tx) = fake(&["Z:\\"]);
        let nd = NetworkDrives::default();
        let photos = [pair("Z:\\", "\\\\nas\\photos")];
        let docs = [pair("Z:\\", "\\\\nas\\docs")];

        nd.volumes(&photos, probe_of(&fake));
        answer(&tx, "Z:\\", Some((100, 40)));
        nd.wait_until_idle("Z:\\");
        assert_eq!(
            nd.volumes(&photos, probe_of(&fake)),
            [drive("Z:\\", "photos (\\\\nas)", 100, 40)]
        );

        assert!(nd.volumes(&docs, probe_of(&fake)).is_empty());
        answer(&tx, "Z:\\", Some((999, 1)));
        nd.wait_until_idle("Z:\\");
        assert!(nd.volumes(&docs, probe_of(&fake)).is_empty());
        answer(&tx, "Z:\\", Some((200, 150)));
        nd.wait_until_idle("Z:\\");
        assert_eq!(
            nd.volumes(&docs, probe_of(&fake)),
            [drive("Z:\\", "docs (\\\\nas)", 200, 150)]
        );
    }

    #[test]
    fn network_drives_drop_a_late_answer_for_the_share_it_was_not_asked_about() {
        let (fake, tx) = fake(&["Z:\\"]);
        let nd = NetworkDrives::default();
        let photos = [pair("Z:\\", "\\\\nas\\photos")];
        let docs = [pair("Z:\\", "\\\\nas\\docs")];

        nd.volumes(&photos, probe_of(&fake));
        assert!(nd.volumes(&docs, probe_of(&fake)).is_empty());
        answer(&tx, "Z:\\", Some((100, 40)));
        nd.wait_until_idle("Z:\\");

        assert!(nd.volumes(&docs, probe_of(&fake)).is_empty());
        answer(&tx, "Z:\\", Some((200, 150)));
        nd.wait_until_idle("Z:\\");
        assert_eq!(
            nd.volumes(&docs, probe_of(&fake)),
            [drive("Z:\\", "docs (\\\\nas)", 200, 150)]
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn network_drives_are_none_outside_windows() {
        assert!(pairs().is_empty());
        assert_eq!(probe(Path::new("/")), None);
    }

    #[cfg(windows)]
    #[test]
    fn network_drives_on_this_pc_get_explorer_names() {
        for (_, share) in pairs() {
            assert!(share.starts_with("\\\\"), "{share}");
            assert!(share_name(&share).contains(" (\\\\"), "{share}");
        }
    }
}
