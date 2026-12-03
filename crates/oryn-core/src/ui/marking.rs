use super::selection::{Entry, Selection};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickMode {
    Replace,
    Toggle,
    Extend,
}

pub trait PickKeys {
    fn extends(&self) -> bool;
    fn toggles(&self) -> bool;
}

impl PickMode {
    pub fn from_keys(keys: &impl PickKeys) -> Self {
        if keys.extends() {
            Self::Extend
        } else if keys.toggles() {
            Self::Toggle
        } else {
            Self::Replace
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct RangeMarker {
    anchor: Option<usize>,
    base: Selection,
}

impl RangeMarker {
    pub fn anchor(&self) -> Option<usize> {
        self.anchor
    }

    pub fn move_anchor(&mut self, anchor: Option<usize>) {
        self.anchor = anchor;
    }

    pub fn retain<E: Entry>(&mut self, items: &[E]) {
        self.base.retain(items);
    }

    pub fn reset(&mut self) {
        self.anchor = None;
        self.base = Selection::default();
    }

    pub fn pick<E: Entry>(
        &mut self,
        selection: &mut Selection,
        items: &[E],
        cursor: usize,
        target: usize,
        mode: PickMode,
    ) {
        match mode {
            PickMode::Replace => {
                selection.clear();
                self.anchor = Some(target);
                self.base = Selection::default();
            }
            PickMode::Toggle => {
                if selection.is_empty() && cursor != target {
                    selection.insert_at(items, cursor);
                }
                selection.toggle_at(items, target);
                self.anchor = Some(target);
                self.base = selection.clone();
            }
            PickMode::Extend => {
                let anchor = match self.anchor {
                    Some(anchor) => anchor,
                    None => {
                        self.base = selection.clone();
                        cursor
                    }
                };
                self.anchor = Some(anchor);
                *selection = self.base.clone();
                selection.insert_range(items, anchor, target);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Item(&'static str);

    impl Entry for Item {
        fn base(&self) -> &str {
            self.0
        }
        fn is_dir(&self) -> bool {
            false
        }
        fn size(&self) -> u64 {
            1
        }
    }

    struct Keys(bool, bool);

    impl PickKeys for Keys {
        fn extends(&self) -> bool {
            self.0
        }
        fn toggles(&self) -> bool {
            self.1
        }
    }

    fn items() -> Vec<Item> {
        ["..", "a", "b", "c", "d", "e"]
            .into_iter()
            .map(Item)
            .collect()
    }

    fn names(sel: &Selection) -> Vec<&str> {
        let mut v: Vec<&str> = sel.names().collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn modes_come_from_the_held_keys() {
        assert_eq!(PickMode::from_keys(&Keys(false, false)), PickMode::Replace);
        assert_eq!(PickMode::from_keys(&Keys(false, true)), PickMode::Toggle);
        assert_eq!(PickMode::from_keys(&Keys(true, false)), PickMode::Extend);
        assert_eq!(PickMode::from_keys(&Keys(true, true)), PickMode::Extend);
    }

    #[test]
    fn extending_grows_and_shrinks_from_the_anchor() {
        let items = items();
        let mut sel = Selection::default();
        let mut m = RangeMarker::default();
        m.pick(&mut sel, &items, 2, 3, PickMode::Extend);
        assert_eq!(names(&sel), vec!["b", "c"]);
        assert_eq!(m.anchor(), Some(2));
        m.pick(&mut sel, &items, 3, 4, PickMode::Extend);
        assert_eq!(names(&sel), vec!["b", "c", "d"]);
        m.pick(&mut sel, &items, 4, 1, PickMode::Extend);
        assert_eq!(names(&sel), vec!["a", "b"]);
        m.pick(&mut sel, &items, 1, 0, PickMode::Extend);
        assert_eq!(names(&sel), vec!["a", "b"]);
    }

    #[test]
    fn extending_keeps_marks_made_before_the_anchor() {
        let items = items();
        let mut sel = Selection::default();
        sel.toggle("e");
        let mut m = RangeMarker::default();
        m.pick(&mut sel, &items, 1, 2, PickMode::Extend);
        assert_eq!(names(&sel), vec!["a", "b", "e"]);
        m.reset();
        assert_eq!(m.anchor(), None);
        m.pick(&mut sel, &items, 3, 3, PickMode::Extend);
        assert_eq!(names(&sel), vec!["a", "b", "c", "e"]);
    }

    #[test]
    fn replace_clears_and_sets_the_anchor() {
        let items = items();
        let mut sel = Selection::default();
        sel.toggle("a");
        let mut m = RangeMarker::default();
        m.pick(&mut sel, &items, 1, 3, PickMode::Replace);
        assert!(sel.is_empty());
        m.pick(&mut sel, &items, 3, 5, PickMode::Extend);
        assert_eq!(names(&sel), vec!["c", "d", "e"]);
    }

    #[test]
    fn toggling_adds_the_cursor_item_first_then_flips() {
        let items = items();
        let mut sel = Selection::default();
        let mut m = RangeMarker::default();
        m.pick(&mut sel, &items, 1, 3, PickMode::Toggle);
        assert_eq!(names(&sel), vec!["a", "c"]);
        m.pick(&mut sel, &items, 3, 1, PickMode::Toggle);
        assert_eq!(names(&sel), vec!["c"]);
        m.pick(&mut sel, &items, 1, 4, PickMode::Extend);
        assert_eq!(names(&sel), vec!["a", "b", "c", "d"]);
        m.pick(&mut sel, &items, 4, 0, PickMode::Toggle);
        assert_eq!(names(&sel), vec!["a", "b", "c", "d"]);
        let mut fresh = Selection::default();
        m.pick(&mut fresh, &items, 2, 2, PickMode::Toggle);
        assert_eq!(names(&fresh), vec!["b"]);
        m.pick(&mut fresh, &items, 2, 9, PickMode::Toggle);
        assert_eq!(names(&fresh), vec!["b"]);
    }
}
