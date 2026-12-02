use std::path::{Path, PathBuf};

use super::*;
use oryn_core::eject::{in_use, plan_here, run};
use oryn_core::stats::volume_label;

impl Workspace {
    pub(super) fn eject_drive(&mut self, _: &EjectDrive, _: &mut Window, cx: &mut Context<Self>) {
        let mount = self.picked_drive.take().or_else(|| self.active_drive(cx));
        match mount {
            Some(mount) => self.eject_mount(mount, cx),
            None => self.notify_active(
                "The current folder is not on a removable or network drive.".into(),
                cx,
            ),
        }
    }

    fn active_drive(&self, cx: &App) -> Option<PathBuf> {
        let here = self.active_pane().read(cx).destination().to_path_buf();
        self.volumes
            .iter()
            .filter(|v| ejectable(v) && here.starts_with(&v.mount))
            .max_by_key(|v| v.mount.as_os_str().len())
            .map(|v| v.mount.clone())
    }

    pub(super) fn eject_mount(&mut self, mount: PathBuf, cx: &mut Context<Self>) {
        let Some(volume) = self.volumes.iter().find(|v| v.mount == mount).cloned() else {
            return;
        };
        let name = volume_label(&volume, Os::current());
        let jobs = self.job_paths();
        let busy = in_use(&volume, &jobs);
        if !busy.is_empty() {
            let text = format!("Can't eject {name}: {} is using it.", busy.join("; "));
            self.notify_active(text, cx);
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { run(&plan_here(&volume)) })
                .await;
            let _ = this.update(cx, |ws, cx| ws.finish_eject(&mount, &name, result, cx));
        })
        .detach();
    }

    fn finish_eject(
        &mut self,
        mount: &Path,
        name: &str,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        if let Err(message) = result {
            self.notify_active(format!("Can't eject {name}: {message}"), cx);
            return;
        }
        let home = home_dir();
        let panes: Vec<_> = self.tabs.iter().flatten().cloned().collect();
        for pane in panes {
            pane.update(cx, |p, cx| {
                if p.destination().starts_with(mount) {
                    p.navigate(home.clone(), cx);
                }
            });
        }
        self.volumes.retain(|v| v.mount != mount);
        cx.notify();
    }
}
