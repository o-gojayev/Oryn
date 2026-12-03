pub const MIN_WIDTH: f32 = 900.0;

pub fn fits(window_width: f32) -> bool {
    window_width >= MIN_WIDTH
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_fits_from_900_logical_pixels_up() {
        assert!(!fits(899.9));
        assert!(fits(900.0));
        assert!(fits(1400.0));
    }
}
