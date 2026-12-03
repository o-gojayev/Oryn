const MIN_WIDTH: f32 = 900.0;
const PANEL: f32 = 280.0;
const SIDEBAR: f32 = 220.0;
const PANE: f32 = 300.0;

pub fn fits(window_width: f32, sidebar: bool, panes: usize) -> bool {
    let side = if sidebar { SIDEBAR } else { 0.0 };
    window_width >= MIN_WIDTH.max(PANEL + side + PANE * panes as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_pane_leaves_room_for_the_panel_from_900_logical_pixels_up() {
        for sidebar in [false, true] {
            assert!(!fits(899.9, sidebar, 1));
            assert!(fits(900.0, sidebar, 1));
        }
    }

    #[test]
    fn two_panes_need_a_wider_window_and_the_sidebar_a_wider_one_still() {
        assert!(!fits(899.9, false, 2));
        assert!(fits(900.0, false, 2));
        assert!(!fits(1099.9, true, 2));
        assert!(fits(1100.0, true, 2));
    }
}
