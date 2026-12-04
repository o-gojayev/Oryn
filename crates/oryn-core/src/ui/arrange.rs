use crate::file_types::{self, FileType};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortField {
    #[default]
    Name,
    Ext,
    Size,
    Date,
    Dimensions,
    Length,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortOrder {
    pub field: SortField,
    pub ascending: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewMode {
    #[default]
    List,
    Grid,
    Columns,
}

impl ViewMode {
    pub fn name(self) -> &'static str {
        match self {
            ViewMode::List => "list",
            ViewMode::Grid => "grid",
            ViewMode::Columns => "columns",
        }
    }

    pub fn from_name(name: &str) -> Self {
        match name {
            "grid" => ViewMode::Grid,
            "columns" => ViewMode::Columns,
            _ => ViewMode::List,
        }
    }
}

impl Default for SortOrder {
    fn default() -> Self {
        Self {
            field: SortField::Name,
            ascending: true,
        }
    }
}

impl SortOrder {
    pub fn toggled(self, field: SortField) -> Self {
        if self.field == field {
            Self {
                field,
                ascending: !self.ascending,
            }
        } else {
            Self {
                field,
                ascending: true,
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FoldersOnTop {
    #[default]
    Always,
    Never,
    ExceptDate,
}

impl FoldersOnTop {
    pub fn applies(self, field: SortField) -> bool {
        match self {
            Self::Always => true,
            Self::Never => false,
            Self::ExceptDate => field != SortField::Date,
        }
    }
}

pub trait ArrangeEntry {
    fn base(&self) -> &str;
    fn is_dir(&self) -> bool;
    fn size(&self) -> u64;
    fn mtime_ms(&self) -> i64;
    fn pixels(&self) -> Option<u64> {
        None
    }
    fn length_ms(&self) -> Option<u64> {
        None
    }
}

pub fn fuzzy_score(base: &str, query: &str) -> i64 {
    let b = base.to_lowercase();
    let q = query.to_lowercase();
    if q.is_empty() {
        return 1;
    }
    if b.starts_with(&q) {
        return 1000 - b.chars().count() as i64;
    }
    if let Some(idx) = b.find(&q) {
        return 500 - b[..idx].chars().count() as i64;
    }
    let mut rest = b.as_str();
    for c in q.chars() {
        match rest.find(c) {
            Some(i) => rest = &rest[i + c.len_utf8()..],
            None => return 0,
        }
    }
    100
}

pub fn short_extension(base: &str, is_dir: bool) -> String {
    if is_dir {
        return "\u{2014}".into();
    }
    match base.rfind('.') {
        Some(i) if i > 0 && i < base.len() - 1 => {
            base[i + 1..].to_lowercase().chars().take(12).collect()
        }
        _ => "\u{2014}".into(),
    }
}

pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    natural_cmp_lowered(&a.to_lowercase(), &b.to_lowercase())
}

fn natural_cmp_lowered(mut x: &str, mut y: &str) -> Ordering {
    loop {
        match (x.chars().next(), y.chars().next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let ex = x.find(|ch: char| !ch.is_ascii_digit()).unwrap_or(x.len());
                let ey = y.find(|ch: char| !ch.is_ascii_digit()).unwrap_or(y.len());
                let (nx, ny) = (
                    x[..ex].trim_start_matches('0'),
                    y[..ey].trim_start_matches('0'),
                );
                let ord = nx.len().cmp(&ny.len()).then_with(|| nx.cmp(ny));
                if ord != Ordering::Equal {
                    return ord;
                }
                x = &x[ex..];
                y = &y[ey..];
            }
            (Some(c), Some(d)) => {
                if c != d {
                    return c.cmp(&d);
                }
                x = &x[c.len_utf8()..];
                y = &y[d.len_utf8()..];
            }
        }
    }
}

pub fn arrange<E: ArrangeEntry>(
    items: &[E],
    filter: &str,
    order: SortOrder,
    folders: FoldersOnTop,
    types: &[FileType],
) -> Vec<usize> {
    let filter = filter.trim();
    let allowed = |it: &E| file_types::matches(types, it.base(), it.is_dir());
    if !filter.is_empty() {
        let mut scored: Vec<(usize, i64)> = items
            .iter()
            .enumerate()
            .filter(|(_, it)| allowed(it))
            .filter_map(|(i, it)| {
                let score = fuzzy_score(it.base(), filter);
                (score > 0).then_some((i, score))
            })
            .collect();
        scored.sort_by_key(|s| std::cmp::Reverse(s.1));
        return scored.into_iter().map(|(i, _)| i).collect();
    }

    let folders_first = folders.applies(order.field);
    let mut rest: Vec<usize> = (0..items.len()).filter(|&i| allowed(&items[i])).collect();
    let lowered: Vec<String> = items.iter().map(|it| it.base().to_lowercase()).collect();
    let exts: Vec<String> = match order.field {
        SortField::Ext => items
            .iter()
            .map(|it| short_extension(it.base(), it.is_dir()))
            .collect(),
        _ => Vec::new(),
    };
    rest.sort_by(|&ia, &ib| {
        let (a, b) = (&items[ia], &items[ib]);
        if folders_first && a.is_dir() != b.is_dir() {
            return if a.is_dir() {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        let primary = match order.field {
            SortField::Name => Ordering::Equal,
            SortField::Ext => exts[ia].cmp(&exts[ib]),
            SortField::Size => a.size().cmp(&b.size()),
            SortField::Date => a.mtime_ms().cmp(&b.mtime_ms()),
            SortField::Dimensions | SortField::Length => {
                let by_pixels = order.field == SortField::Dimensions;
                let (x, y) = if by_pixels {
                    (a.pixels(), b.pixels())
                } else {
                    (a.length_ms(), b.length_ms())
                };
                match (x, y) {
                    (None, Some(_)) => return Ordering::Greater,
                    (Some(_), None) => return Ordering::Less,
                    _ => x.cmp(&y),
                }
            }
        };
        let ord = primary
            .then_with(|| natural_cmp_lowered(&lowered[ia], &lowered[ib]))
            .then_with(|| a.base().cmp(b.base()));
        if order.ascending {
            ord
        } else {
            ord.reverse()
        }
    });
    rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_names_round_trip_and_unknown_names_mean_list() {
        for view in [ViewMode::List, ViewMode::Grid, ViewMode::Columns] {
            assert_eq!(ViewMode::from_name(view.name()), view);
        }
        assert_eq!(ViewMode::from_name("other"), ViewMode::List);
    }

    #[test]
    fn natural_order_puts_numbers_in_sequence() {
        let mut v = vec!["file10.txt", "File2.txt", "file1.txt", "file02b", "a"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["a", "file1.txt", "File2.txt", "file02b", "file10.txt"]);
    }

    struct It(&'static str, bool, u64, i64);

    impl ArrangeEntry for It {
        fn base(&self) -> &str {
            self.0
        }
        fn is_dir(&self) -> bool {
            self.1
        }
        fn size(&self) -> u64 {
            self.2
        }
        fn mtime_ms(&self) -> i64 {
            self.3
        }
    }

    fn names(items: &[It], idx: Vec<usize>) -> Vec<&'static str> {
        idx.into_iter().map(|i| items[i].0).collect()
    }

    #[test]
    fn fuzzy_score_matches_the_web_scoring() {
        assert_eq!(fuzzy_score("test.ts", ""), 1);
        assert_eq!(fuzzy_score("apple", "app"), 995);
        assert_eq!(fuzzy_score("pineapple", "app"), 496);
        assert_eq!(fuzzy_score("axpxpxlxe", "apple"), 100);
        assert_eq!(fuzzy_score("apple", "banana"), 0);
    }

    #[test]
    fn filter_ranks_by_score() {
        let items = [
            It("app.ts", false, 0, 0),
            It("apple.png", false, 0, 0),
            It("zebra.txt", false, 0, 0),
        ];
        let order = SortOrder::default();
        assert_eq!(
            names(
                &items,
                arrange(&items, "app", order, FoldersOnTop::Always, &[])
            ),
            ["app.ts", "apple.png"]
        );
    }

    #[test]
    fn prepared_keys_sort_names_and_types_like_one_comparison_at_a_time() {
        let names: Vec<String> = (0..300)
            .map(|i| {
                let stem = ["Img", "img", "\u{c4}pfel", "\u{e4}pfel", "z", "Z"][i % 6];
                let ext = ["JPG", "jpg", "Txt", "", "tar.GZ"][i % 5];
                match ext {
                    "" => format!("{stem}{}", i / 4),
                    _ => format!("{stem}{}.{ext}", i / 4),
                }
            })
            .collect();
        let items: Vec<It> = names
            .iter()
            .enumerate()
            .map(|(i, n)| It(Box::leak(n.clone().into_boxed_str()), i % 11 == 0, 0, 0))
            .collect();
        let one_by_one = |by_ext: bool| {
            let mut idx: Vec<usize> = (0..items.len()).collect();
            idx.sort_by(|&x, &y| {
                let (a, b) = (&items[x], &items[y]);
                b.1.cmp(&a.1)
                    .then_with(|| match by_ext {
                        true => short_extension(a.0, a.1).cmp(&short_extension(b.0, b.1)),
                        false => Ordering::Equal,
                    })
                    .then_with(|| natural_cmp(a.0, b.0))
                    .then_with(|| a.0.cmp(b.0))
            });
            idx
        };
        for (field, by_ext) in [(SortField::Name, false), (SortField::Ext, true)] {
            let order = SortOrder {
                field,
                ascending: true,
            };
            let sorted = arrange(&items, "", order, FoldersOnTop::Always, &[]);
            assert_eq!(sorted, one_by_one(by_ext));
        }
    }

    #[test]
    fn sorts_by_each_field_with_folders_first() {
        let items = [
            It("z_folder", true, 50, 1000),
            It("a_folder", true, 10, 5000),
            It("file_b.png", false, 300, 1_767_225_600_000),
            It("file_a.txt", false, 100, 1_769_904_000_000),
            It("file_c.doc", false, 200, 0),
        ];
        let sort = |field, ascending| {
            names(
                &items,
                arrange(
                    &items,
                    "",
                    SortOrder { field, ascending },
                    FoldersOnTop::Always,
                    &[],
                ),
            )
        };
        assert_eq!(
            sort(SortField::Name, true),
            [
                "a_folder",
                "z_folder",
                "file_a.txt",
                "file_b.png",
                "file_c.doc"
            ]
        );
        assert_eq!(
            sort(SortField::Name, false),
            [
                "z_folder",
                "a_folder",
                "file_c.doc",
                "file_b.png",
                "file_a.txt"
            ]
        );
        assert_eq!(
            sort(SortField::Ext, true)[2..],
            ["file_c.doc", "file_b.png", "file_a.txt"]
        );
        assert_eq!(
            sort(SortField::Size, true)[2..],
            ["file_a.txt", "file_c.doc", "file_b.png"]
        );
        assert_eq!(
            sort(SortField::Date, true)[2..],
            ["file_c.doc", "file_b.png", "file_a.txt"]
        );
    }

    #[test]
    fn entries_without_media_facts_tie_on_dimensions_and_length() {
        let items = [It("b.txt", false, 1, 1), It("a.txt", false, 2, 2)];
        assert_eq!((items[0].pixels(), items[0].length_ms()), (None, None));
        for field in [SortField::Dimensions, SortField::Length] {
            let order = SortOrder {
                field,
                ascending: true,
            };
            let sorted = arrange(&items, "", order, FoldersOnTop::Always, &[]);
            assert_eq!(names(&items, sorted), ["a.txt", "b.txt"]);
        }
    }

    struct Media(&'static str, Option<u64>, Option<u64>);

    impl ArrangeEntry for Media {
        fn base(&self) -> &str {
            self.0
        }
        fn is_dir(&self) -> bool {
            false
        }
        fn size(&self) -> u64 {
            0
        }
        fn mtime_ms(&self) -> i64 {
            0
        }
        fn pixels(&self) -> Option<u64> {
            self.1
        }
        fn length_ms(&self) -> Option<u64> {
            self.2
        }
    }

    fn media_order(items: &[Media], field: SortField, ascending: bool) -> Vec<&'static str> {
        let order = SortOrder { field, ascending };
        let plain = &items[0];
        assert!(!plain.is_dir() && plain.size() == 0 && plain.mtime_ms() == 0);
        arrange(items, "", order, FoldersOnTop::Always, &[])
            .into_iter()
            .map(|i| items[i].0)
            .collect()
    }

    #[test]
    fn dimensions_and_length_sort_by_value_with_missing_values_last_both_ways() {
        let items = [
            Media("none.txt", None, None),
            Media("big.png", Some(20_000), None),
            Media("small.png", Some(100), None),
            Media("song.mp3", None, Some(3000)),
            Media("clip.mp4", None, Some(1000)),
            Media("also_none.txt", None, None),
        ];
        assert_eq!(
            media_order(&items, SortField::Dimensions, true),
            [
                "small.png",
                "big.png",
                "also_none.txt",
                "clip.mp4",
                "none.txt",
                "song.mp3"
            ]
        );
        assert_eq!(
            media_order(&items, SortField::Dimensions, false),
            [
                "big.png",
                "small.png",
                "song.mp3",
                "none.txt",
                "clip.mp4",
                "also_none.txt"
            ]
        );
        assert_eq!(
            media_order(&items, SortField::Length, true),
            [
                "clip.mp4",
                "song.mp3",
                "also_none.txt",
                "big.png",
                "none.txt",
                "small.png"
            ]
        );
        assert_eq!(
            media_order(&items, SortField::Length, false),
            [
                "song.mp3",
                "clip.mp4",
                "small.png",
                "none.txt",
                "big.png",
                "also_none.txt"
            ]
        );
    }

    #[test]
    fn the_new_sort_fields_save_by_name_and_old_names_still_load() {
        let order = SortOrder {
            field: SortField::Dimensions,
            ascending: true,
        };
        let text = serde_json::to_string(&order).unwrap();
        assert!(text.contains(r#""dimensions""#));
        assert_eq!(serde_json::from_str::<SortOrder>(&text).unwrap(), order);
        let length: SortOrder =
            serde_json::from_str(r#"{"field":"length","ascending":false}"#).unwrap();
        assert_eq!(length.field, SortField::Length);
        let old: SortOrder = serde_json::from_str(r#"{"field":"size","ascending":false}"#).unwrap();
        assert_eq!(old.field, SortField::Size);
    }

    #[test]
    fn folders_mix_with_files_when_not_kept_on_top() {
        let items = [
            It("old_folder", true, 0, 1000),
            It("new_file.txt", false, 400, 9000),
            It("new_folder", true, 0, 8000),
            It("old_file.txt", false, 100, 2000),
        ];
        let sort = |field, ascending, folders| {
            names(
                &items,
                arrange(&items, "", SortOrder { field, ascending }, folders, &[]),
            )
        };
        assert_eq!(
            sort(SortField::Date, false, FoldersOnTop::Always),
            ["new_folder", "old_folder", "new_file.txt", "old_file.txt"]
        );
        assert_eq!(
            sort(SortField::Date, false, FoldersOnTop::Never),
            ["new_file.txt", "new_folder", "old_file.txt", "old_folder"]
        );
        assert_eq!(
            sort(SortField::Date, false, FoldersOnTop::ExceptDate),
            ["new_file.txt", "new_folder", "old_file.txt", "old_folder"]
        );
        assert_eq!(
            sort(SortField::Name, true, FoldersOnTop::ExceptDate),
            ["new_folder", "old_folder", "new_file.txt", "old_file.txt"]
        );
        assert_eq!(
            sort(SortField::Name, true, FoldersOnTop::Never),
            ["new_file.txt", "new_folder", "old_file.txt", "old_folder"]
        );
        assert_eq!(
            sort(SortField::Size, true, FoldersOnTop::Never)[0..2],
            ["new_folder", "old_folder"]
        );
    }

    #[test]
    fn clicking_a_column_twice_reverses_it() {
        let o = SortOrder::default().toggled(SortField::Size);
        assert_eq!(
            o,
            SortOrder {
                field: SortField::Size,
                ascending: true
            }
        );
        assert!(!o.toggled(SortField::Size).ascending);
        assert_eq!(short_extension("Archive.TAR", false), "tar");
        assert_eq!(short_extension("folder", true), "\u{2014}");
    }

    #[test]
    fn types_narrow_the_list_before_the_text_filter_and_keep_the_parent() {
        let items = [
            It("pics", true, 0, 0),
            It("big.png", false, 900, 0),
            It("small.png", false, 10, 0),
            It("clip.mp4", false, 500, 0),
            It("song.mp3", false, 5, 0),
            It("data.xyz", false, 1, 0),
        ];
        let size = SortOrder {
            field: SortField::Size,
            ascending: false,
        };
        let go = |filter: &str, types: &[FileType]| {
            names(
                &items,
                arrange(&items, filter, size, FoldersOnTop::Always, types),
            )
        };
        assert_eq!(go("", &[FileType::Images]), ["big.png", "small.png"]);
        assert_eq!(
            go("", &[FileType::Images, FileType::Videos]),
            ["big.png", "clip.mp4", "small.png"]
        );
        assert_eq!(go("", &[FileType::Folders]), ["pics"]);
        assert_eq!(go("small", &[FileType::Images]), ["small.png"]);
        assert_eq!(go("song", &[FileType::Images]), Vec::<&str>::new());
        assert_eq!(go("", &[]).len(), items.len());
    }
}
