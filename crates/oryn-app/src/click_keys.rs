use gpui_kit::Modifiers;
use oryn_core::ui::marking::PickKeys;

pub struct ClickKeys {
    modifiers: Modifiers,
    mac: bool,
}

impl ClickKeys {
    pub fn new(modifiers: Modifiers) -> Self {
        Self::for_platform(modifiers, cfg!(target_os = "macos"))
    }

    pub fn for_platform(modifiers: Modifiers, mac: bool) -> Self {
        Self { modifiers, mac }
    }
}

impl PickKeys for ClickKeys {
    fn extends(&self) -> bool {
        self.modifiers.shift
    }

    fn toggles(&self) -> bool {
        if self.mac {
            self.modifiers.platform
        } else {
            self.modifiers.control
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oryn_core::ui::marking::PickMode;

    fn mode(modifiers: Modifiers, mac: bool) -> PickMode {
        PickMode::from_keys(&ClickKeys::for_platform(modifiers, mac))
    }

    #[test]
    fn command_toggles_on_mac_and_control_elsewhere() {
        let cmd = Modifiers::command();
        let ctrl = Modifiers {
            control: true,
            ..Default::default()
        };
        assert_eq!(mode(cmd, true), PickMode::Toggle);
        assert_eq!(mode(ctrl, true), PickMode::Replace);
        assert_eq!(mode(ctrl, false), PickMode::Toggle);
        assert_eq!(mode(cmd, false), PickMode::Replace);
    }

    #[test]
    fn shift_extends_and_no_keys_replace() {
        let shift = Modifiers {
            shift: true,
            ..Default::default()
        };
        assert_eq!(mode(shift, true), PickMode::Extend);
        assert_eq!(mode(Modifiers::none(), false), PickMode::Replace);
        assert_eq!(
            PickMode::from_keys(&ClickKeys::new(shift)),
            PickMode::Extend
        );
    }
}
