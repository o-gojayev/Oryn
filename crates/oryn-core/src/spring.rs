use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Delay {
    Short,
    #[default]
    Normal,
    Long,
}

impl Delay {
    pub const ALL: [Delay; 3] = [Delay::Short, Delay::Normal, Delay::Long];

    pub fn duration(self) -> Duration {
        Duration::from_millis(match self {
            Delay::Short => 400,
            Delay::Normal => 700,
            Delay::Long => 1200,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Delay::Short => "Short",
            Delay::Normal => "Normal",
            Delay::Long => "Long",
        }
    }
}

#[derive(Debug, Default)]
pub struct SpringTimer {
    target: Option<PathBuf>,
}

impl SpringTimer {
    pub fn hover(&mut self, path: &Path) -> bool {
        if self.target.as_deref() == Some(path) {
            return false;
        }
        self.target = Some(path.to_path_buf());
        true
    }

    pub fn leave(&mut self, path: &Path) -> bool {
        if self.target.as_deref() != Some(path) {
            return false;
        }
        self.target = None;
        true
    }

    pub fn take(&mut self) -> Option<PathBuf> {
        self.target.take()
    }

    pub fn clear(&mut self) {
        self.target = None;
    }

    pub fn target(&self) -> Option<&Path> {
        self.target.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_delays_are_400_700_and_1200_ms_and_normal_is_the_default() {
        let ms: Vec<u128> = Delay::ALL
            .iter()
            .map(|d| d.duration().as_millis())
            .collect();
        assert_eq!(ms, [400, 700, 1200]);
        assert_eq!(Delay::default(), Delay::Normal);
        let labels: Vec<_> = Delay::ALL.iter().map(|d| d.label()).collect();
        assert_eq!(labels, ["Short", "Normal", "Long"]);
    }

    #[test]
    fn hovering_a_new_folder_starts_a_timer_and_hovering_it_again_does_not() {
        let mut timer = SpringTimer::default();
        assert!(timer.hover(Path::new("/a")));
        assert!(!timer.hover(Path::new("/a")));
        assert_eq!(timer.target(), Some(Path::new("/a")));
    }

    #[test]
    fn moving_to_another_folder_restarts_the_timer_for_that_folder() {
        let mut timer = SpringTimer::default();
        assert!(timer.hover(Path::new("/a")));
        assert!(timer.hover(Path::new("/b")));
        assert_eq!(timer.target(), Some(Path::new("/b")));
        assert!(!timer.leave(Path::new("/a")));
        assert_eq!(timer.take(), Some(PathBuf::from("/b")));
    }

    #[test]
    fn leaving_cancels_only_the_folder_that_is_armed() {
        let mut timer = SpringTimer::default();
        timer.hover(Path::new("/a"));
        assert!(!timer.leave(Path::new("/b")));
        assert_eq!(timer.target(), Some(Path::new("/a")));
        assert!(timer.leave(Path::new("/a")));
        assert_eq!(timer.target(), None);
        assert_eq!(timer.take(), None);
    }

    #[test]
    fn taking_the_target_spends_it_and_clear_drops_it() {
        let mut timer = SpringTimer::default();
        timer.hover(Path::new("/a"));
        assert_eq!(timer.take(), Some(PathBuf::from("/a")));
        assert!(timer.hover(Path::new("/a")));
        timer.clear();
        assert_eq!(timer.target(), None);
    }

    #[test]
    fn delays_are_saved_in_camel_case() {
        assert_eq!(serde_json::to_string(&Delay::Long).unwrap(), "\"long\"");
        assert_eq!(
            serde_json::from_str::<Delay>("\"short\"").unwrap(),
            Delay::Short
        );
    }
}
