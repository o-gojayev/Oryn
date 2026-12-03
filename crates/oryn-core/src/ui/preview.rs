pub const MIN_WIDTH: f32 = 900.0;

#[derive(Debug, PartialEq, Eq)]
pub enum Subject<'a> {
    Folder { name: &'a str, items: usize },
    Several(usize),
    One(&'a str),
}

pub fn fits(window_width: f32) -> bool {
    window_width >= MIN_WIDTH
}

pub fn subject<'a>(
    cursor: Option<&'a str>,
    marked: &[&'a str],
    folder: &'a str,
    items: usize,
) -> Subject<'a> {
    match (marked, cursor) {
        ([one], _) => Subject::One(one),
        ([_, _, ..], _) => Subject::Several(marked.len()),
        ([], Some(name)) => Subject::One(name),
        ([], None) => Subject::Folder {
            name: folder,
            items,
        },
    }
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

    #[test]
    fn nothing_selected_shows_the_folder_and_its_item_count() {
        assert_eq!(
            subject(None, &[], "Projects", 12),
            Subject::Folder {
                name: "Projects",
                items: 12
            }
        );
        assert_eq!(
            subject(None, &[], "Empty", 0),
            Subject::Folder {
                name: "Empty",
                items: 0
            }
        );
    }

    #[test]
    fn the_cursor_item_is_shown_when_nothing_is_marked() {
        assert_eq!(
            subject(Some("cover.jpg"), &[], "Projects", 12),
            Subject::One("cover.jpg")
        );
    }

    #[test]
    fn one_marked_item_is_shown_even_when_the_cursor_is_on_another_item() {
        assert_eq!(
            subject(Some("cover.jpg"), &["mid.png"], "Projects", 12),
            Subject::One("mid.png")
        );
        assert_eq!(
            subject(None, &["mid.png"], "Projects", 12),
            Subject::One("mid.png")
        );
    }

    #[test]
    fn several_marked_items_show_their_count() {
        assert_eq!(
            subject(Some("a"), &["a", "b", "c"], "Projects", 12),
            Subject::Several(3)
        );
        assert_eq!(
            subject(None, &["a", "b"], "Projects", 12),
            Subject::Several(2)
        );
    }
}
