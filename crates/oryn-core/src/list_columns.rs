pub const NAME_MIN: f32 = 110.0;
const NAME_EASY: f32 = 120.0;
const NAME_LEAST: f32 = 56.0;
pub const PAD: f32 = 16.0;
pub const GAP: f32 = 12.0;

const FOLDER: (f32, f32) = (240.0, 64.0);
const DIMS: (f32, f32) = (100.0, 88.0);
const LENGTH: (f32, f32) = (70.0, 56.0);
const DATE: (f32, f32) = (180.0, 94.0);
const SHORT_DATE: (f32, f32) = (94.0, 56.0);
const SIZE: (f32, f32) = (85.0, 85.0);
const TIGHT_SIZE: (f32, f32) = (85.0, 68.0);

const STEPS: [Step; 3] = [
    (NAME_EASY, DATE, SIZE, false),
    (NAME_MIN, DATE, TIGHT_SIZE, false),
    (NAME_MIN, SHORT_DATE, TIGHT_SIZE, true),
];

type Range = (f32, f32);
type Step = (f32, Range, Range, bool);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    pub folder: bool,
    pub dims: bool,
    pub length: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ListColumns {
    pub folder: Option<f32>,
    pub dims: Option<f32>,
    pub length: Option<f32>,
    pub date: Option<f32>,
    pub size: Option<f32>,
    pub short_date: bool,
}

impl ListColumns {
    pub fn fit(width: f32, wanted: Wanted) -> Self {
        let Wanted {
            folder,
            dims,
            length,
        } = wanted;
        let sets = [
            (dims, length, true),
            (false, length, true),
            (false, false, true),
            (false, false, false),
        ];
        let last = (
            (false, false, false),
            (NAME_LEAST, SHORT_DATE, TIGHT_SIZE, true),
        );
        sets.into_iter()
            .flat_map(|set| STEPS.map(|step| (set, step)))
            .chain([last])
            .find_map(
                |((dims, length, date), (name, date_range, size_range, short_date))| {
                    let ranges = [
                        folder.then_some(FOLDER),
                        dims.then_some(DIMS),
                        length.then_some(LENGTH),
                        date.then_some(date_range),
                        Some(size_range),
                    ];
                    let [folder, dims, length, date, size] = share(width - name, ranges)?;
                    Some(Self {
                        folder,
                        dims,
                        length,
                        date,
                        size,
                        short_date,
                    })
                },
            )
            .unwrap_or_default()
    }
}

fn share(beside_name: f32, ranges: [Option<Range>; 5]) -> Option<[Option<f32>; 5]> {
    let shown = ranges.iter().flatten();
    let gaps = GAP * shown.clone().count() as f32;
    let full: f32 = shown.clone().map(|r| r.0).sum();
    let least: f32 = shown.map(|r| r.1).sum();
    let room = beside_name - PAD * 2.0 - gaps;
    if room < least {
        return None;
    }
    let part = ((room - least) / (full - least).max(1.0)).min(1.0);
    Some(ranges.map(|r| r.map(|(full, least)| least + (full - least) * part)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Wanted = Wanted {
        folder: false,
        dims: true,
        length: true,
    };

    fn taken(c: ListColumns) -> f32 {
        [c.folder, c.dims, c.length, c.date, c.size]
            .into_iter()
            .flatten()
            .map(|w| w + GAP)
            .sum::<f32>()
            + PAD * 2.0
    }

    #[test]
    fn a_wide_list_has_full_columns() {
        let c = ListColumns::fit(900.0, ALL);
        assert_eq!(
            (c.dims, c.length, c.date, c.size, c.short_date),
            (Some(100.0), Some(70.0), Some(180.0), Some(85.0), false)
        );
        assert_eq!(c.folder, None);
    }

    #[test]
    fn a_narrow_list_shortens_the_date_before_it_drops_it() {
        let plain = Wanted::default();
        assert!(!ListColumns::fit(342.0, plain).short_date);
        let c = ListColumns::fit(295.0, plain);
        assert!(c.short_date && c.date.unwrap() >= 56.0 && c.size.unwrap() >= 68.0);
        let c = ListColumns::fit(240.0, plain);
        assert!(c.date.is_none() && c.size.is_some());
        assert_eq!(ListColumns::fit(100.0, plain), ListColumns::default());
    }

    #[test]
    fn the_columns_always_leave_room_for_the_name() {
        for folder in [false, true] {
            for width in 100..1200 {
                let width = width as f32;
                let c = ListColumns::fit(width, Wanted { folder, ..ALL });
                if c.date.is_some() {
                    assert!(taken(c) + NAME_MIN <= width + 0.01, "{width} {c:?}");
                }
                if c != ListColumns::default() {
                    assert!(taken(c) + NAME_LEAST <= width + 0.01, "{width} {c:?}");
                }
            }
        }
    }
}
