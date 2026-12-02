pub const RESET_MS: u64 = 1000;

fn fold_char(c: char, out: &mut String) {
    for c in c.to_lowercase() {
        let mapped = match c {
            '\u{300}'..='\u{36f}' => "",
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
            'æ' => "ae",
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
            'ď' | 'đ' => "d",
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
            'ĝ' | 'ğ' => "g",
            'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
            'ł' => "l",
            'ñ' | 'ń' | 'ň' => "n",
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
            'œ' => "oe",
            'ř' => "r",
            'ś' | 'ş' | 'š' => "s",
            'ß' => "ss",
            'ţ' | 'ť' => "t",
            'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
            'ý' | 'ÿ' => "y",
            'ź' | 'ż' | 'ž' => "z",
            other => {
                out.push(other);
                continue;
            }
        };
        out.push_str(mapped);
    }
}

pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        fold_char(c, &mut out);
    }
    out
}

fn scan(names: &[String], from: usize, hit: impl Fn(&str) -> bool) -> Option<usize> {
    let len = names.len();
    (0..len)
        .map(|offset| (from + offset) % len)
        .find(|&ix| hit(&names[ix]))
}

fn fold_all(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| fold(n)).collect()
}

fn best(names: &[String], wanted: &str, from: usize) -> Option<usize> {
    scan(names, from, |n| n.starts_with(wanted))
        .or_else(|| scan(names, from, |n| n.contains(wanted)))
}

pub fn find(names: &[&str], typed: &str, from: usize) -> Option<usize> {
    let wanted = fold(typed);
    if wanted.is_empty() || names.is_empty() {
        return None;
    }
    let folded = fold_all(names);
    best(&folded, &wanted, from % folded.len())
}

pub fn jump(names: &[&str], typed: &str, cursor: usize) -> Option<usize> {
    let wanted = fold(typed);
    let first = wanted.chars().next()?;
    let folded = fold_all(names);
    if folded.is_empty() {
        return None;
    }
    let repeated = wanted.chars().count() > 1 && wanted.chars().all(|c| c == first);
    if repeated && scan(&folded, 0, |n| n.starts_with(&wanted)).is_none() {
        let single = first.to_string();
        let from = (cursor + 1) % folded.len();
        let next = scan(&folded, from, |n| n.starts_with(&single));
        if next.is_some() {
            return next;
        }
    }
    best(&folded, &wanted, 0)
}

#[derive(Debug, Default, Clone)]
pub struct TypeBuffer {
    text: String,
    last_ms: u64,
}

impl TypeBuffer {
    pub fn push(&mut self, c: char, now_ms: u64) -> String {
        if now_ms.saturating_sub(self.last_ms) >= RESET_MS {
            self.text.clear();
        }
        self.text.push(c);
        self.last_ms = now_ms;
        self.text.clone()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn clear(&mut self) {
        self.text.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 6] = [
        "alpha.txt",
        "readme.md",
        "report.pdf",
        "rotor.rs",
        "élan.txt",
        "notes-re.txt",
    ];

    #[test]
    fn folding_ignores_case_and_accents() {
        assert_eq!(fold("ÉLAN"), "elan");
        assert_eq!(fold("Straße"), "strasse");
        assert_eq!(fold("Ça va, ñandú, Øl, Łódź"), "ca va, nandu, ol, lodz");
        assert_eq!(fold("e\u{301}"), "e");
        assert_eq!(fold("plain-1.txt"), "plain-1.txt");
    }

    #[test]
    fn every_accent_group_folds_to_its_base_letter() {
        let pairs = [
            ("àáâãäåāăą", "aaaaaaaaa"),
            ("æœ", "aeoe"),
            ("çćĉċč", "ccccc"),
            ("ďđ", "dd"),
            ("èéêëēĕėęě", "eeeeeeeee"),
            ("ĝğ", "gg"),
            ("ìíîïĩīĭįı", "iiiiiiiii"),
            ("ł", "l"),
            ("ñńň", "nnn"),
            ("òóôõöøōŏő", "ooooooooo"),
            ("ř", "r"),
            ("śşš", "sss"),
            ("ţť", "tt"),
            ("ùúûüũūŭůűų", "uuuuuuuuuu"),
            ("ýÿ", "yy"),
            ("źżž", "zzz"),
        ];
        for (accented, plain) in pairs {
            assert_eq!(fold(accented), plain);
            assert_eq!(fold(&accented.to_uppercase()), plain);
        }
    }

    #[test]
    fn prefix_match_comes_before_contains() {
        assert_eq!(find(&NAMES, "re", 0), Some(1));
        assert_eq!(find(&NAMES, "rep", 0), Some(2));
        assert_eq!(find(&NAMES, "notes", 0), Some(5));
    }

    #[test]
    fn contains_match_is_the_fallback() {
        assert_eq!(find(&NAMES, "txt", 0), Some(0));
        assert_eq!(find(&NAMES, "txt", 1), Some(4));
        assert_eq!(find(&NAMES, "dme", 0), Some(1));
    }

    #[test]
    fn matching_wraps_around_from_the_start_index() {
        assert_eq!(find(&NAMES, "r", 3), Some(3));
        assert_eq!(find(&NAMES, "r", 4), Some(1));
        assert_eq!(find(&NAMES, "a", 99), Some(0));
    }

    #[test]
    fn accented_names_are_found_by_the_plain_letter() {
        assert_eq!(find(&NAMES, "e", 0), Some(4));
        assert_eq!(find(&NAMES, "É", 0), Some(4));
    }

    #[test]
    fn nothing_matches_gives_none() {
        assert_eq!(find(&NAMES, "zzz", 0), None);
        assert_eq!(find(&NAMES, "", 0), None);
        assert_eq!(find(&[], "a", 0), None);
    }

    #[test]
    fn a_repeated_letter_moves_to_the_next_name_with_it() {
        assert_eq!(jump(&NAMES, "r", 0), Some(1));
        assert_eq!(jump(&NAMES, "rr", 1), Some(2));
        assert_eq!(jump(&NAMES, "rrr", 2), Some(3));
        assert_eq!(jump(&NAMES, "rrrr", 3), Some(1));
    }

    #[test]
    fn a_real_double_letter_prefix_wins_over_cycling() {
        let names = ["rain", "rrr.txt", "rock"];
        assert_eq!(jump(&names, "rr", 0), Some(1));
    }

    #[test]
    fn a_repeated_letter_with_no_next_name_falls_back_to_contains() {
        let names = ["alpha", "a-ee-b"];
        assert_eq!(jump(&names, "ee", 0), Some(1));
        assert_eq!(jump(&names, "zz", 0), None);
        assert_eq!(jump(&[], "zz", 0), None);
        assert_eq!(jump(&names, "", 0), None);
    }

    #[test]
    fn jump_narrows_from_the_top() {
        assert_eq!(jump(&NAMES, "re", 3), Some(1));
        assert_eq!(jump(&NAMES, "rep", 1), Some(2));
    }

    #[test]
    fn the_buffer_grows_while_typing_and_resets_after_a_pause() {
        let mut buf = TypeBuffer::default();
        assert!(buf.is_empty());
        assert_eq!(buf.push('r', 5000), "r");
        assert_eq!(buf.push('e', 5400), "re");
        assert!(!buf.is_empty());
        assert_eq!(buf.push('x', 6399), "rex");
        assert_eq!(buf.push('r', 7399), "r");
        buf.clear();
        assert!(buf.is_empty());
    }
}
