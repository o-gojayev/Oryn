use regex::Regex;

use crate::no_replace::rename_to_free_name;
use crate::open_in::{explain, Budget, Need};

use crate::tools::launch::Os;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaseTransform {
    #[default]
    None,
    Lower,
    Upper,
    Title,
    First,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NumberPosition {
    #[default]
    None,
    Prefix,
    Suffix,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultiRename {
    pub find: String,
    pub replace: String,
    pub regex: bool,
    pub prefix: String,
    pub suffix: String,
    pub case: CaseTransform,
    pub number: NumberPosition,
    pub start: u64,
    pub digits: usize,
}

impl Default for MultiRename {
    fn default() -> Self {
        Self {
            find: String::new(),
            replace: String::new(),
            regex: false,
            prefix: String::new(),
            suffix: String::new(),
            case: CaseTransform::None,
            number: NumberPosition::None,
            start: 1,
            digits: 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Day {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Day {
    pub fn today() -> Self {
        use chrono::Datelike;
        let now = chrono::Local::now();
        Self {
            year: now.year(),
            month: now.month(),
            day: now.day(),
        }
    }
}

pub fn split_name(base: &str) -> (&str, &str) {
    match base.rfind('.') {
        Some(i) if i > 0 && i < base.len() - 1 => (&base[..i], &base[i..]),
        _ => (base, ""),
    }
}

impl MultiRename {
    fn counter(&self, index: usize) -> String {
        format!("{:0width$}", self.start + index as u64, width = self.digits)
    }

    fn tokens(&self, text: &str, stem: &str, ext: &str, index: usize, day: Day) -> String {
        if text.is_empty() {
            return String::new();
        }
        let ymd = format!("{:04}-{:02}-{:02}", day.year, day.month, day.day);
        text.replace("[N]", stem)
            .replace("[E]", ext.trim_start_matches('.'))
            .replace("[C]", &self.counter(index))
            .replace("[YMD]", &ymd)
            .replace("[Y]", &day.year.to_string())
            .replace("[M]", &format!("{:02}", day.month))
            .replace("[D]", &format!("{:02}", day.day))
    }

    pub fn apply(&self, original: &str, index: usize, day: Day) -> String {
        self.apply_with(original, index, day, self.pattern().as_ref())
    }

    fn pattern(&self) -> Option<Regex> {
        (self.regex && !self.find.is_empty())
            .then(|| Regex::new(&self.find).ok())
            .flatten()
    }

    fn apply_with(
        &self,
        original: &str,
        index: usize,
        day: Day,
        pattern: Option<&Regex>,
    ) -> String {
        let (stem, ext) = split_name(original);
        let mut ext = ext.to_string();
        let mut result = stem.to_string();

        if !self.find.is_empty() {
            let rep = self.tokens(&self.replace, stem, &ext, index, day);
            if self.regex {
                if let Some(re) = pattern {
                    result = re.replace_all(&result, rep.as_str()).into_owned();
                }
            } else {
                result = result.replace(&self.find, &rep);
            }
        }

        match self.case {
            CaseTransform::None => {}
            CaseTransform::Lower => {
                result = result.to_lowercase();
                ext = ext.to_lowercase();
            }
            CaseTransform::Upper => {
                result = result.to_uppercase();
                ext = ext.to_uppercase();
            }
            CaseTransform::Title => result = title_case(&result),
            CaseTransform::First => {
                let lower = result.to_lowercase();
                let mut chars = lower.chars();
                result = match chars.next() {
                    Some(c) => c.to_uppercase().chain(chars).collect(),
                    None => String::new(),
                };
            }
        }

        match self.number {
            NumberPosition::None => {}
            NumberPosition::Prefix => result = format!("{}_{result}", self.counter(index)),
            NumberPosition::Suffix => result = format!("{result}_{}", self.counter(index)),
        }

        if !self.prefix.is_empty() {
            result = self.tokens(&self.prefix, stem, &ext, index, day) + &result;
        }
        if !self.suffix.is_empty() {
            result += &self.tokens(&self.suffix, stem, &ext, index, day);
        }
        result + &ext
    }
}

fn title_case(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut prev_word = false;
    for c in text.chars() {
        let word = c.is_alphanumeric() || c == '_';
        if word && !prev_word {
            out.extend(c.to_uppercase());
        } else {
            out.push(c);
        }
        prev_word = word;
    }
    out
}

pub fn duplicate_name(base: &str, is_dir: bool, exists: impl Fn(&str) -> bool) -> String {
    let (stem, ext) = if is_dir { (base, "") } else { split_name(base) };
    let mut candidate = format!("{stem} - Copy{ext}");
    let mut counter = 2;
    while exists(&candidate) {
        candidate = format!("{stem} - Copy {counter}{ext}");
        counter += 1;
    }
    candidate
}

pub fn numbered_name(base: &str, is_dir: bool, exists: impl Fn(&str) -> bool) -> String {
    numbered_name_from(base, is_dir, 2, exists).0
}

pub fn numbered_name_from(
    base: &str,
    is_dir: bool,
    from: u64,
    exists: impl Fn(&str) -> bool,
) -> (String, u64) {
    let (stem, ext) = if is_dir { (base, "") } else { split_name(base) };
    let mut counter = from;
    let mut candidate = format!("{stem} ({counter}){ext}");
    while exists(&candidate) {
        counter += 1;
        candidate = format!("{stem} ({counter}){ext}");
    }
    (candidate, counter)
}

const WINDOWS_FORBIDDEN: [char; 9] = ['\\', '/', ':', '*', '?', '"', '<', '>', '|'];

const WINDOWS_RESERVED: [&str; 28] = [
    "CON",
    "PRN",
    "AUX",
    "NUL",
    "COM1",
    "COM2",
    "COM3",
    "COM4",
    "COM5",
    "COM6",
    "COM7",
    "COM8",
    "COM9",
    "LPT1",
    "LPT2",
    "LPT3",
    "LPT4",
    "LPT5",
    "LPT6",
    "LPT7",
    "LPT8",
    "LPT9",
    "COM\u{b9}",
    "COM\u{b2}",
    "COM\u{b3}",
    "LPT\u{b9}",
    "LPT\u{b2}",
    "LPT\u{b3}",
];

pub fn validate_name(name: &str) -> Result<&str, String> {
    validate_name_for(name, Os::current())
}

pub fn validate_name_for(name: &str, os: Os) -> Result<&str, String> {
    check_name(name.trim(), os)
}

pub fn check_name(name: &str, os: Os) -> Result<&str, String> {
    let bare = name.trim();
    if bare.is_empty() {
        return Err("Enter a name.".into());
    }
    if bare == "." || bare == ".." {
        return Err(format!("\u{201c}{bare}\u{201d} can't be used as a name."));
    }
    if os != Os::Windows {
        if name.contains('/') {
            return Err("Names can't contain a slash.".into());
        }
        if name.contains('\0') {
            return Err("Names can't contain a control character (U+0000).".into());
        }
        return Ok(name);
    }
    if let Some(c) = name.chars().find(|c| WINDOWS_FORBIDDEN.contains(c)) {
        return Err(format!("Names can't contain \u{201c}{c}\u{201d}."));
    }
    if let Some(c) = name.chars().find(|c| c.is_control()) {
        return Err(format!(
            "Names can't contain a control character (U+{:04X}).",
            c as u32
        ));
    }
    let stem = name.split('.').next().unwrap_or(name).trim();
    if WINDOWS_RESERVED
        .iter()
        .any(|r| r.eq_ignore_ascii_case(stem))
    {
        return Err(format!("Windows reserves the name \u{201c}{stem}\u{201d}."));
    }
    if name.ends_with('.') {
        return Err("Names can't end with a dot on Windows.".into());
    }
    if name.ends_with(' ') {
        return Err("Names can't end with a space on Windows.".into());
    }
    Ok(name)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planned {
    pub old: String,
    pub new: String,
    pub problem: Option<&'static str>,
}

pub fn plan(names: &[String], opts: &MultiRename, day: Day, others: &[String]) -> Vec<Planned> {
    let pattern = opts.pattern();
    let news: Vec<String> = names
        .iter()
        .enumerate()
        .map(|(i, n)| opts.apply_with(n, i, day, pattern.as_ref()))
        .collect();
    let mut counts = std::collections::HashMap::new();
    for n in &news {
        *counts.entry(n.to_lowercase()).or_insert(0usize) += 1;
    }
    let renamed: std::collections::HashSet<String> =
        names.iter().map(|n| n.to_lowercase()).collect();
    let staying: std::collections::HashSet<String> = others
        .iter()
        .filter(|o| !renamed.contains(&o.to_lowercase()))
        .map(|o| o.to_ascii_lowercase())
        .collect();
    names
        .iter()
        .zip(news)
        .map(|(old, new)| {
            let problem = if check_name(&new, Os::current()).is_err() {
                Some("invalid name")
            } else if counts[&new.to_lowercase()] > 1 {
                Some("duplicate name")
            } else if staying.contains(&new.to_ascii_lowercase()) {
                Some("already exists")
            } else {
                None
            };
            Planned {
                old: old.clone(),
                new,
                problem,
            }
        })
        .collect()
}

struct Staged {
    tmp: String,
    old: String,
    new: String,
}

fn free_temp(
    dir: &std::path::Path,
    stamp: u32,
    i: usize,
    avoid: &std::collections::HashSet<String>,
) -> String {
    (0..)
        .map(|n| format!(".oryn-rename-{stamp}-{i}-{n}"))
        .find(|name| {
            !avoid.contains(&name.to_lowercase())
                && std::fs::symlink_metadata(dir.join(name)).is_err()
        })
        .expect("an unused temporary name")
}

fn stranded_message(message: String, stranded: &[(String, String)]) -> String {
    stranded.iter().fold(message, |m, (old, now)| {
        format!("{m} \"{old}\" is now \"{now}\".")
    })
}

pub(crate) type Mover<'a> = &'a dyn Fn(&std::path::Path, &std::path::Path) -> std::io::Result<()>;

fn give_back(
    dir: &std::path::Path,
    staged: &[Staged],
    landed: usize,
    mv: Mover,
) -> Vec<(String, String)> {
    let mut stranded = Vec::new();
    let mut back = Vec::new();
    for (i, s) in staged.iter().enumerate() {
        if i >= landed || mv(&dir.join(&s.new), &dir.join(&s.tmp)).is_ok() {
            back.push(s);
        } else {
            stranded.push((s.old.clone(), s.new.clone()));
        }
    }
    for s in back {
        if mv(&dir.join(&s.tmp), &dir.join(&s.old)).is_err() {
            stranded.push((s.old.clone(), s.tmp.clone()));
        }
    }
    stranded
}

fn landing_message(dir: &std::path::Path, old: &str, new: &str, e: &std::io::Error) -> String {
    let text = if e.kind() == std::io::ErrorKind::AlreadyExists {
        format!("\u{201c}{new}\u{201d} already exists.")
    } else {
        format!("{old}: {e}.")
    };
    explain(
        &[
            (dir.join(new).as_path(), Need::Change),
            (dir.join(old).as_path(), Need::Change),
        ],
        &text,
        &Budget::start(),
    )
}

fn direct_is_safe(moves: &[&Planned]) -> bool {
    let olds: std::collections::HashSet<String> =
        moves.iter().map(|p| p.old.to_lowercase()).collect();
    moves.iter().all(|p| !olds.contains(&p.new.to_lowercase()))
}

type Outcome = (Vec<(String, String)>, Option<String>);

fn apply_direct(dir: &std::path::Path, moves: &[&Planned], mv: Mover) -> Option<Outcome> {
    let rename = |from: &str, to: &str| mv(&dir.join(from), &dir.join(to));
    let pairs = |moves: &[&Planned]| -> Vec<(String, String)> {
        moves
            .iter()
            .map(|p| (p.old.clone(), p.new.clone()))
            .collect()
    };
    for (landed, p) in moves.iter().enumerate() {
        let Err(e) = rename(&p.old, &p.new) else {
            continue;
        };
        let mut left = moves[..landed].to_vec();
        left.retain(|done| rename(&done.new, &done.old).is_err());
        if left.is_empty() {
            return None;
        }
        let stranded = pairs(&left);
        let message = stranded_message(landing_message(dir, &p.old, &p.new, &e), &stranded);
        return Some((stranded, Some(message)));
    }
    Some((pairs(moves), None))
}

pub fn apply_plan(
    dir: &std::path::Path,
    planned: &[Planned],
) -> (Vec<(String, String)>, Option<String>) {
    apply_plan_with(dir, planned, &rename_to_free_name)
}

pub(crate) fn apply_plan_with(
    dir: &std::path::Path,
    planned: &[Planned],
    mv: Mover,
) -> (Vec<(String, String)>, Option<String>) {
    if let Some(bad) = planned.iter().find(|p| p.problem.is_some()) {
        let e = format!("{}: {}", bad.new, bad.problem.unwrap_or("problem"));
        return (Vec::new(), Some(e));
    }
    let moves: Vec<&Planned> = planned.iter().filter(|p| p.old != p.new).collect();
    if direct_is_safe(&moves) {
        if let Some(outcome) = apply_direct(dir, &moves, mv) {
            return outcome;
        }
    }
    let stamp = std::process::id();
    let avoid: std::collections::HashSet<String> = planned
        .iter()
        .flat_map(|p| [p.old.to_lowercase(), p.new.to_lowercase()])
        .collect();
    let mut staged: Vec<Staged> = Vec::new();
    for (i, p) in moves.iter().enumerate() {
        let tmp = free_temp(dir, stamp, i, &avoid);
        if let Err(e) = mv(&dir.join(&p.old), &dir.join(&tmp)) {
            let stranded = give_back(dir, &staged, 0, mv);
            let text = format!("{}: {e}.", p.old);
            let text = explain(
                &[(dir.join(&p.old).as_path(), Need::Change)],
                &text,
                &Budget::start(),
            );
            let message = stranded_message(text, &stranded);
            return (stranded, Some(message));
        }
        staged.push(Staged {
            tmp,
            old: p.old.clone(),
            new: p.new.clone(),
        });
    }
    if let Some(p) = moves
        .iter()
        .find(|p| std::fs::symlink_metadata(dir.join(&p.new)).is_ok())
    {
        let stranded = give_back(dir, &staged, 0, mv);
        let taken = format!("\u{201c}{}\u{201d} already exists.", p.new);
        let message = stranded_message(taken, &stranded);
        return (stranded, Some(message));
    }
    for (landed, s) in staged.iter().enumerate() {
        if let Err(e) = mv(&dir.join(&s.tmp), &dir.join(&s.new)) {
            let stranded = give_back(dir, &staged, landed, mv);
            let message = stranded_message(landing_message(dir, &s.old, &s.new, &e), &stranded);
            return (stranded, Some(message));
        }
    }
    let renamed = staged.into_iter().map(|s| (s.old, s.new)).collect();
    (renamed, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Day = Day {
        year: 2026,
        month: 3,
        day: 7,
    };

    #[test]
    fn split_keeps_dotfiles_whole() {
        assert_eq!(split_name("a.txt"), ("a", ".txt"));
        assert_eq!(split_name(".bashrc"), (".bashrc", ""));
        assert_eq!(split_name("trailing."), ("trailing.", ""));
        assert_eq!(split_name("a.tar.gz"), ("a.tar", ".gz"));
    }

    #[test]
    fn default_options_keep_name() {
        assert_eq!(
            MultiRename::default().apply("photo.JPG", 0, DAY),
            "photo.JPG"
        );
    }

    #[test]
    fn find_replace_plain_and_regex() {
        let plain = MultiRename {
            find: "IMG".into(),
            replace: "trip-[C]".into(),
            ..Default::default()
        };
        assert_eq!(plain.apply("IMG_IMG.png", 2, DAY), "trip-03_trip-03.png");
        let re = MultiRename {
            find: r"\d+".into(),
            replace: "#".into(),
            regex: true,
            ..Default::default()
        };
        assert_eq!(re.apply("a1b22.txt", 0, DAY), "a#b#.txt");
        let bad = MultiRename {
            find: "(".into(),
            regex: true,
            ..Default::default()
        };
        assert_eq!(bad.apply("x(.txt", 0, DAY), "x(.txt");
    }

    #[test]
    fn case_transforms() {
        let mk = |case| MultiRename {
            case,
            ..Default::default()
        };
        assert_eq!(
            mk(CaseTransform::Lower).apply("Hello World.TXT", 0, DAY),
            "hello world.txt"
        );
        assert_eq!(
            mk(CaseTransform::Upper).apply("Hello world.txt", 0, DAY),
            "HELLO WORLD.TXT"
        );
        assert_eq!(
            mk(CaseTransform::Title).apply("hello big-world.txt", 0, DAY),
            "Hello Big-World.txt"
        );
        assert_eq!(
            mk(CaseTransform::First).apply("hELLO World.txt", 0, DAY),
            "Hello world.txt"
        );
        assert_eq!(mk(CaseTransform::First).apply(".txt", 0, DAY), ".txt");
    }

    #[test]
    fn numbering_and_tokens() {
        let opts = MultiRename {
            number: NumberPosition::Prefix,
            start: 9,
            digits: 3,
            prefix: "[YMD] ".into(),
            suffix: " [Y]-[M]-[D] [E]".into(),
            ..Default::default()
        };
        assert_eq!(
            opts.apply("a.md", 1, DAY),
            "2026-03-07 010_a 2026-03-07 md.md"
        );
        let suffix = MultiRename {
            number: NumberPosition::Suffix,
            ..Default::default()
        };
        assert_eq!(suffix.apply("n", 0, DAY), "n_01");
        let name = MultiRename {
            prefix: "[N]-".into(),
            ..Default::default()
        };
        assert_eq!(name.apply("x.y", 0, DAY), "x-x.y");
    }

    #[test]
    fn today_is_plausible() {
        let d = Day::today();
        assert!(d.year >= 2024 && (1..=12).contains(&d.month) && (1..=31).contains(&d.day));
    }

    #[test]
    fn duplicate_names_count_up() {
        let taken = ["a - Copy.txt", "a - Copy 2.txt"];
        assert_eq!(
            duplicate_name("a.txt", false, |n| taken.contains(&n)),
            "a - Copy 3.txt"
        );
        assert_eq!(duplicate_name("dir.d", true, |_| false), "dir.d - Copy");
        assert_eq!(duplicate_name(".env", false, |_| false), ".env - Copy");
    }

    #[test]
    fn a_plan_gives_each_name_what_apply_gives_it_and_flags_only_ascii_case_clashes() {
        let names: Vec<String> = (0..50).map(|i| format!("img_{i}.JPG")).collect();
        let opts = MultiRename {
            find: r"img_(\d+)".into(),
            replace: "photo-$1-[C]".into(),
            regex: true,
            case: CaseTransform::Lower,
            ..Default::default()
        };
        let p = plan(&names, &opts, DAY, &[]);
        for (i, (planned, name)) in p.iter().zip(&names).enumerate() {
            assert_eq!(planned.new, opts.apply(name, i, DAY));
        }
        assert_eq!(p[7].new, "photo-7-08.jpg");
        let others = vec!["PHOTO-7-08.JPG".to_string()];
        let p = plan(&names, &opts, DAY, &others);
        let flagged: Vec<usize> = (0..p.len()).filter(|&i| p[i].problem.is_some()).collect();
        assert_eq!(flagged, [7]);
        let umlaut = MultiRename {
            find: "img_0".into(),
            replace: "\u{e4}".into(),
            ..Default::default()
        };
        let p = plan(&names[..1], &umlaut, DAY, &["\u{c4}.JPG".to_string()]);
        assert_eq!(p[0].new, "\u{e4}.JPG");
        assert_eq!(p[0].problem, None);
        let broken = MultiRename {
            find: "(".into(),
            replace: "x".into(),
            regex: true,
            ..Default::default()
        };
        assert_eq!(plan(&names[..1], &broken, DAY, &[])[0].new, "img_0.JPG");
    }

    #[test]
    fn numbered_names_can_start_after_the_numbers_known_to_be_taken() {
        let taken = ["a (5).txt"];
        assert_eq!(
            numbered_name_from("a.txt", false, 5, |n| taken.contains(&n)),
            ("a (6).txt".to_string(), 6)
        );
        assert_eq!(
            numbered_name_from("dir.d", true, 3, |_| false),
            ("dir.d (3)".to_string(), 3)
        );
    }

    #[test]
    fn plan_flags_problems() {
        let names: Vec<String> = ["a.txt", "b.txt"].iter().map(|s| s.to_string()).collect();
        let same = MultiRename {
            find: "a".into(),
            replace: "b".into(),
            ..Default::default()
        };
        let p = plan(&names, &same, DAY, &[]);
        assert_eq!(p[0].problem, Some("duplicate name"));
        let others = vec!["c.txt".to_string(), "a.txt".to_string()];
        let clash = MultiRename {
            find: "b".into(),
            replace: "c".into(),
            ..Default::default()
        };
        let p = plan(&names, &clash, DAY, &others);
        assert_eq!(p[1].problem, Some("already exists"));
        let swap = MultiRename {
            find: "a".into(),
            replace: "x/y".into(),
            ..Default::default()
        };
        let p = plan(&names, &swap, DAY, &others);
        assert_eq!(p[0].problem, Some("invalid name"));
        assert!(apply_plan(std::path::Path::new("/nonexistent"), &p)
            .1
            .is_some());
    }

    #[test]
    fn apply_plan_swaps_names() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("1.txt"), "one").unwrap();
        std::fs::write(tmp.path().join("2.txt"), "two").unwrap();
        let planned = vec![
            Planned {
                old: "1.txt".into(),
                new: "2.txt".into(),
                problem: None,
            },
            Planned {
                old: "2.txt".into(),
                new: "1.txt".into(),
                problem: None,
            },
        ];
        let (renamed, error) = apply_plan(tmp.path(), &planned);
        assert_eq!(renamed.len(), 2);
        assert_eq!(error, None);
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("1.txt")).unwrap(),
            "two"
        );
        let missing = vec![Planned {
            old: "nope".into(),
            new: "x".into(),
            problem: None,
        }];
        assert!(apply_plan(tmp.path(), &missing).1.is_some());
    }

    fn pair(old: &str, new: &str) -> Planned {
        Planned {
            old: old.into(),
            new: new.into(),
            problem: None,
        }
    }

    fn read(dir: &std::path::Path, name: &str) -> String {
        std::fs::read_to_string(dir.join(name)).unwrap()
    }

    fn plant_before(
        dir: &std::path::Path,
        name: &'static str,
        content: &'static str,
    ) -> impl Fn(&std::path::Path, &std::path::Path) -> std::io::Result<()> {
        let dir = dir.to_path_buf();
        move |from, to| {
            if to == dir.join(name) {
                std::fs::write(to, content).unwrap();
            }
            rename_to_free_name(from, to)
        }
    }

    #[test]
    fn a_file_that_appears_on_a_new_name_during_the_batch_is_kept() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a.txt"), "first").unwrap();
        std::fs::write(tmp.path().join("b.txt"), "second").unwrap();
        let planned = vec![pair("a.txt", "c.txt"), pair("b.txt", "d.txt")];
        let mv = plant_before(tmp.path(), "d.txt", "intruder");
        let (stranded, error) = apply_plan_with(tmp.path(), &planned, &mv);
        assert!(stranded.is_empty());
        assert_eq!(error.unwrap(), "\u{201c}d.txt\u{201d} already exists.");
        assert_eq!(read(tmp.path(), "d.txt"), "intruder");
        assert_eq!(read(tmp.path(), "a.txt"), "first");
        assert_eq!(read(tmp.path(), "b.txt"), "second");
        assert!(!tmp.path().join("c.txt").exists());
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 3);
    }

    #[test]
    fn a_file_that_appears_on_an_old_name_while_names_go_back_is_kept() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a.txt"), "first").unwrap();
        std::fs::write(tmp.path().join("b.txt"), "second").unwrap();
        let planned = vec![pair("a.txt", "b.txt"), pair("b.txt", "d.txt")];
        let late = plant_before(tmp.path(), "a.txt", "intruder");
        let dir = tmp.path().to_path_buf();
        let mv = move |from: &std::path::Path, to: &std::path::Path| {
            if to == dir.join("d.txt") {
                std::fs::write(to, "blocker").unwrap();
            }
            late(from, to)
        };
        let (stranded, error) = apply_plan_with(tmp.path(), &planned, &mv);
        assert_eq!(stranded.len(), 1);
        assert_eq!(stranded[0].0, "a.txt");
        assert!(error.unwrap().contains("\"a.txt\" is now \".oryn-rename-"));
        assert_eq!(read(tmp.path(), "a.txt"), "intruder");
        assert_eq!(read(tmp.path(), &stranded[0].1), "first");
        assert_eq!(read(tmp.path(), "b.txt"), "second");
        assert_eq!(read(tmp.path(), "d.txt"), "blocker");
    }

    #[test]
    fn a_batch_with_no_name_taken_from_the_batch_moves_each_file_once() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a.txt"), "first").unwrap();
        std::fs::write(tmp.path().join("b.txt"), "second").unwrap();
        let planned = vec![pair("a.txt", "c.txt"), pair("b.txt", "d.txt")];
        let targets = std::cell::RefCell::new(Vec::new());
        let mv = |from: &std::path::Path, to: &std::path::Path| {
            targets.borrow_mut().push(to.to_path_buf());
            rename_to_free_name(from, to)
        };
        let (renamed, error) = apply_plan_with(tmp.path(), &planned, &mv);
        assert_eq!(error, None);
        assert_eq!(
            renamed,
            [
                ("a.txt".to_string(), "c.txt".to_string()),
                ("b.txt".to_string(), "d.txt".to_string())
            ]
        );
        assert_eq!(targets.borrow().len(), 2);
        assert!(targets
            .borrow()
            .iter()
            .all(|to| !to.to_string_lossy().contains(".oryn-rename-")));
        assert_eq!(read(tmp.path(), "c.txt"), "first");
        assert_eq!(read(tmp.path(), "d.txt"), "second");
        assert!(!tmp.path().join("a.txt").exists());
    }

    #[test]
    fn a_direct_rename_that_cannot_give_a_file_back_names_its_new_name() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a.txt"), "first").unwrap();
        std::fs::write(tmp.path().join("b.txt"), "second").unwrap();
        let planned = vec![pair("a.txt", "c.txt"), pair("b.txt", "d.txt")];
        let late = plant_before(tmp.path(), "a.txt", "intruder");
        let dir = tmp.path().to_path_buf();
        let mv = move |from: &std::path::Path, to: &std::path::Path| {
            if to == dir.join("d.txt") {
                std::fs::write(to, "blocker").unwrap();
            }
            late(from, to)
        };
        let (stranded, error) = apply_plan_with(tmp.path(), &planned, &mv);
        assert_eq!(stranded, [("a.txt".to_string(), "c.txt".to_string())]);
        assert_eq!(
            error.unwrap(),
            "\u{201c}d.txt\u{201d} already exists. \"a.txt\" is now \"c.txt\"."
        );
        assert_eq!(read(tmp.path(), "a.txt"), "intruder");
        assert_eq!(read(tmp.path(), "c.txt"), "first");
        assert_eq!(read(tmp.path(), "b.txt"), "second");
        assert_eq!(read(tmp.path(), "d.txt"), "blocker");
    }

    #[test]
    fn a_chain_of_renames_goes_through_temporary_names() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a.txt"), "first").unwrap();
        std::fs::write(tmp.path().join("b.txt"), "second").unwrap();
        let planned = vec![pair("a.txt", "b.txt"), pair("b.txt", "c.txt")];
        let targets = std::cell::RefCell::new(Vec::new());
        let mv = |from: &std::path::Path, to: &std::path::Path| {
            targets.borrow_mut().push(to.to_path_buf());
            rename_to_free_name(from, to)
        };
        let (renamed, error) = apply_plan_with(tmp.path(), &planned, &mv);
        assert_eq!(error, None);
        assert_eq!(renamed.len(), 2);
        assert!(targets
            .borrow()
            .iter()
            .any(|to| to.to_string_lossy().contains(".oryn-rename-")));
        assert_eq!(read(tmp.path(), "b.txt"), "first");
        assert_eq!(read(tmp.path(), "c.txt"), "second");
        assert!(!tmp.path().join("a.txt").exists());
    }

    #[test]
    fn a_change_of_letter_case_keeps_the_file() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a.txt"), "first").unwrap();
        let (renamed, error) = apply_plan(tmp.path(), &[pair("a.txt", "A.txt")]);
        assert_eq!(error, None);
        assert_eq!(renamed, [("a.txt".to_string(), "A.txt".to_string())]);
        assert_eq!(read(tmp.path(), "A.txt"), "first");
    }

    #[test]
    fn a_new_name_that_looks_like_a_temporary_name_is_not_used_as_one() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a.txt"), "first").unwrap();
        std::fs::write(tmp.path().join("b.txt"), "second").unwrap();
        let looks = format!(".oryn-rename-{}-0-0", std::process::id());
        let planned = vec![pair("a.txt", &looks), pair("b.txt", "a.txt")];
        let (renamed, error) = apply_plan(tmp.path(), &planned);
        assert_eq!(error, None);
        assert_eq!(renamed.len(), 2);
        assert_eq!(read(tmp.path(), &looks), "first");
        assert_eq!(read(tmp.path(), "a.txt"), "second");
    }

    #[test]
    fn an_old_name_that_looks_like_a_temporary_name_is_not_used_as_one() {
        let tmp = tempfile::tempdir().unwrap();
        let looks = format!(".oryn-rename-{}-1-0", std::process::id());
        std::fs::write(tmp.path().join("a.txt"), "first").unwrap();
        std::fs::write(tmp.path().join(&looks), "second").unwrap();
        let planned = vec![pair("a.txt", "x.txt"), pair(&looks, "a.txt")];
        let (_, error) = apply_plan(tmp.path(), &planned);
        assert_eq!(error, None);
        assert_eq!(read(tmp.path(), "x.txt"), "first");
        assert_eq!(read(tmp.path(), "a.txt"), "second");
    }

    #[test]
    fn a_temporary_name_taken_on_disk_is_skipped() {
        let tmp = tempfile::tempdir().unwrap();
        let name = ".oryn-rename-7-0-0";
        std::fs::write(tmp.path().join(name), "x").unwrap();
        let avoid = std::collections::HashSet::new();
        assert_eq!(free_temp(tmp.path(), 7, 0, &avoid), ".oryn-rename-7-0-1");
    }

    #[test]
    fn numbered_names_count_up() {
        let taken = ["report (2).txt"];
        assert_eq!(
            numbered_name("report.txt", false, |_| false),
            "report (2).txt"
        );
        assert_eq!(
            numbered_name("report.txt", false, |n| taken.contains(&n)),
            "report (3).txt"
        );
        assert_eq!(numbered_name("dir.d", true, |_| false), "dir.d (2)");
        assert_eq!(numbered_name("notes", false, |_| false), "notes (2)");
        assert_eq!(numbered_name(".env", false, |_| false), ".env (2)");
    }

    #[test]
    fn names_are_validated() {
        assert_eq!(validate_name("  ok.txt "), Ok("ok.txt"));
        assert!(validate_name("").is_err());
        assert!(validate_name("..").is_err());
        assert!(validate_name("a/b").is_err());
    }

    #[test]
    fn stranded_files_are_named_in_the_message() {
        assert_eq!(
            stranded_message(
                "notes.txt: boom.".into(),
                &[("a.txt".into(), ".oryn-rename-1-0-0".into())]
            ),
            "notes.txt: boom. \"a.txt\" is now \".oryn-rename-1-0-0\"."
        );
        assert_eq!(stranded_message("x.".into(), &[]), "x.");
    }

    #[test]
    fn give_back_restores_a_landed_file() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("b.txt"), "one").unwrap();
        let staged = vec![Staged {
            tmp: "t0".into(),
            old: "a.txt".into(),
            new: "b.txt".into(),
        }];
        assert!(give_back(tmp.path(), &staged, 1, &rename_to_free_name).is_empty());
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("a.txt")).unwrap(),
            "one"
        );
        assert!(!tmp.path().join("b.txt").exists());
    }

    #[test]
    fn give_back_keeps_a_file_whose_old_name_was_taken() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("t0"), "one").unwrap();
        std::fs::write(tmp.path().join("a.txt"), "taken").unwrap();
        let staged = vec![Staged {
            tmp: "t0".into(),
            old: "a.txt".into(),
            new: "b.txt".into(),
        }];
        assert_eq!(
            give_back(tmp.path(), &staged, 0, &rename_to_free_name),
            [("a.txt".to_string(), "t0".to_string())]
        );
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("t0")).unwrap(),
            "one"
        );
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("a.txt")).unwrap(),
            "taken"
        );
    }

    #[test]
    fn give_back_names_the_new_name_when_a_landed_file_cannot_leave_it() {
        let tmp = tempfile::tempdir().unwrap();
        let staged = vec![Staged {
            tmp: "t0".into(),
            old: "a.txt".into(),
            new: "b.txt".into(),
        }];
        assert_eq!(
            give_back(tmp.path(), &staged, 1, &rename_to_free_name),
            [("a.txt".to_string(), "b.txt".to_string())]
        );
    }

    #[test]
    fn give_back_names_the_temporary_name_when_the_old_name_cannot_be_used() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("t0"), "one").unwrap();
        let long = "x".repeat(300);
        let staged = vec![Staged {
            tmp: "t0".into(),
            old: long.clone(),
            new: "b.txt".into(),
        }];
        assert_eq!(
            give_back(tmp.path(), &staged, 0, &rename_to_free_name),
            [(long, "t0".to_string())]
        );
    }

    #[test]
    fn windows_refuses_forbidden_characters_and_shows_the_one_it_found() {
        for c in ['\\', '/', ':', '*', '?', '"', '<', '>', '|'] {
            let name = format!("what{c}.txt");
            assert_eq!(
                validate_name_for(&name, Os::Windows),
                Err(format!("Names can't contain \u{201c}{c}\u{201d}."))
            );
        }
        assert_eq!(
            validate_name_for("bad/name.txt", Os::Windows),
            Err("Names can't contain \u{201c}/\u{201d}.".into())
        );
    }

    #[test]
    fn windows_refuses_control_characters_and_names_them_by_code() {
        assert_eq!(
            validate_name_for("a\u{7}b.txt", Os::Windows),
            Err("Names can't contain a control character (U+0007).".into())
        );
    }

    #[test]
    fn windows_refuses_reserved_device_names_in_any_case_and_with_extensions() {
        for name in [
            "CON",
            "prn.txt",
            "Aux",
            "NUL.tar.gz",
            "com1",
            "COM9.log",
            "lpt1",
            "LPT9.txt",
        ] {
            let stem = name.split('.').next().unwrap();
            assert_eq!(
                validate_name_for(name, Os::Windows),
                Err(format!("Windows reserves the name \u{201c}{stem}\u{201d}."))
            );
        }
    }

    #[test]
    fn windows_allows_names_that_only_start_with_a_reserved_word() {
        for name in [
            "CONTRACT.txt",
            "console.txt",
            "COM10",
            "LPT0.txt",
            "my CON.txt",
        ] {
            assert_eq!(validate_name_for(name, Os::Windows), Ok(name));
        }
    }

    #[test]
    fn windows_refuses_a_name_that_ends_with_a_dot() {
        let msg = Err("Names can't end with a dot on Windows.".into());
        assert_eq!(validate_name_for("draft.", Os::Windows), msg);
        assert_eq!(validate_name_for("a.b.", Os::Windows), msg);
        assert_eq!(validate_name_for(".hidden", Os::Windows), Ok(".hidden"));
    }

    #[test]
    fn windows_keeps_the_empty_dot_and_dot_dot_refusals() {
        assert!(validate_name_for("", Os::Windows).is_err());
        assert!(validate_name_for(".", Os::Windows).is_err());
        assert!(validate_name_for("..", Os::Windows).is_err());
    }

    #[test]
    fn macos_and_linux_allow_every_name_except_empty_dot_dot_and_slash() {
        for os in [Os::Mac, Os::Linux] {
            for name in [
                "what?.txt",
                "a: b.txt",
                "CON",
                "draft.",
                "NUL.tar.gz",
                "a\\b",
                "a*b\"<>|",
                "tab\there",
                "a\u{7}b",
            ] {
                assert_eq!(validate_name_for(name, os), Ok(name));
            }
            assert!(validate_name_for("", os).is_err());
            assert!(validate_name_for(".", os).is_err());
            assert!(validate_name_for("..", os).is_err());
            assert_eq!(
                validate_name_for("bad/name.txt", os),
                Err("Names can't contain a slash.".into())
            );
        }
    }

    #[test]
    fn windows_refuses_the_superscript_device_names() {
        for name in ["COM¹.txt", "com².log", "LPT³", "LPT¹ .txt", "COM³ .txt"] {
            let stem = name.split('.').next().unwrap().trim();
            assert_eq!(
                validate_name_for(name, Os::Windows),
                Err(format!("Windows reserves the name \u{201c}{stem}\u{201d}."))
            );
        }
    }

    #[test]
    fn windows_allows_names_that_look_like_the_superscript_device_names() {
        for name in ["COM⁴.txt", "COM¹0.txt", "COM¹x", "LPT¹-2.txt"] {
            assert_eq!(validate_name_for(name, Os::Windows), Ok(name));
        }
    }

    #[test]
    fn check_name_keeps_the_spaces_that_the_dialog_trims() {
        assert_eq!(
            check_name("draft ", Os::Windows),
            Err("Names can't end with a space on Windows.".into())
        );
        assert_eq!(check_name(" draft", Os::Windows), Ok(" draft"));
        assert_eq!(validate_name_for("draft ", Os::Windows), Ok("draft"));
        assert_eq!(check_name("draft ", Os::Mac), Ok("draft "));
    }

    #[test]
    fn a_nul_character_is_refused_on_macos_and_linux() {
        for os in [Os::Mac, Os::Linux] {
            assert_eq!(
                check_name("a\0b.txt", os),
                Err("Names can't contain a control character (U+0000).".into())
            );
            assert_eq!(check_name("tab\there", os), Ok("tab\there"));
        }
    }

    #[test]
    fn spaces_only_and_dots_with_spaces_are_refused_on_every_system() {
        for os in [Os::Mac, Os::Linux, Os::Windows] {
            assert_eq!(check_name("   ", os), Err("Enter a name.".into()));
            assert_eq!(
                check_name(" .. ", os),
                Err("\u{201c}..\u{201d} can't be used as a name.".into())
            );
        }
    }

    #[test]
    fn plan_refuses_a_nul_name_on_every_system() {
        let names = vec!["notes.txt".to_string()];
        let opts = MultiRename {
            find: "notes".into(),
            replace: "a\0b".into(),
            ..Default::default()
        };
        assert_eq!(
            plan(&names, &opts, DAY, &[])[0].problem,
            Some("invalid name")
        );
    }

    #[test]
    fn plan_refuses_a_trailing_space_only_where_windows_drops_it() {
        let names = vec!["plain".to_string()];
        let opts = MultiRename {
            find: "plain".into(),
            replace: "draft ".into(),
            ..Default::default()
        };
        let expected = cfg!(windows).then_some("invalid name");
        assert_eq!(plan(&names, &opts, DAY, &[])[0].problem, expected);
    }
}
