const TAIL: &str = " (os error ";

pub fn plain_error(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((open, end)) = quoted(rest) {
        strip_into(&mut plain, &rest[..open]);
        plain.push_str(&rest[open..end]);
        rest = &rest[end..];
    }
    strip_into(&mut plain, rest);
    plain
}

fn quoted(text: &str) -> Option<(usize, usize)> {
    let open = text.find(['\u{201c}', '"'])?;
    let close = match text[open..].starts_with('"') {
        true => '"',
        false => '\u{201d}',
    };
    let body = open + text[open..].chars().next()?.len_utf8();
    let len = text[body..].find(close)?;
    Some((open, body + len + close.len_utf8()))
}

fn strip_into(plain: &mut String, text: &str) {
    let mut rest = text;
    while let Some(at) = rest.find(TAIL) {
        plain.push_str(&rest[..at]);
        let after = &rest[at + TAIL.len()..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        let closed = digits > 0 && after[digits..].starts_with(')');
        if closed && !continues_name(&after[digits + 1..]) {
            rest = &after[digits + 1..];
            if plain.ends_with('.') {
                rest = rest.strip_prefix('.').unwrap_or(rest);
            }
        } else {
            plain.push_str(TAIL);
            rest = after;
        }
    }
    plain.push_str(rest);
}

fn continues_name(rest: &str) -> bool {
    let mut chars = rest.chars();
    match chars.next() {
        Some('.') => chars.next().is_some_and(is_name_char),
        Some(c) => is_name_char(c),
        None => false,
    }
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

#[cfg(test)]
mod tests {
    use super::plain_error;

    #[test]
    fn the_os_number_at_the_end_goes() {
        assert_eq!(
            plain_error("readme.md: The system cannot find the file specified. (os error 2)"),
            "readme.md: The system cannot find the file specified."
        );
        assert_eq!(
            plain_error("No such file or directory (os error 2)"),
            "No such file or directory"
        );
    }

    #[test]
    fn a_full_stop_before_the_number_is_kept_once() {
        assert_eq!(
            plain_error("The disk is full. (os error 28)"),
            "The disk is full."
        );
        assert_eq!(
            plain_error("The disk is full (os error 28)."),
            "The disk is full."
        );
        assert_eq!(
            plain_error("old.txt: Access is denied. (os error 5)."),
            "old.txt: Access is denied."
        );
        assert_eq!(
            plain_error("Access is denied. (os error 5). report.docx is open in Word."),
            "Access is denied. report.docx is open in Word."
        );
    }

    #[test]
    fn the_number_in_the_middle_of_a_text_goes_and_the_rest_stays() {
        assert_eq!(
            plain_error("Access denied (os error 5). Close the program first."),
            "Access denied. Close the program first."
        );
    }

    #[test]
    fn every_number_in_a_text_goes() {
        assert_eq!(plain_error("one (os error 2) two (os error 3)"), "one two");
    }

    #[test]
    fn a_name_that_looks_like_the_tail_stays() {
        assert_eq!(
            plain_error(
                "Could not move \u{201c}a (os error 2).txt\u{201d}: No such file (os error 2)"
            ),
            "Could not move \u{201c}a (os error 2).txt\u{201d}: No such file"
        );
        assert_eq!(plain_error("a (os error 2)b.txt"), "a (os error 2)b.txt");
        assert_eq!(
            plain_error("a (os error 2)-copy.txt"),
            "a (os error 2)-copy.txt"
        );
        assert_eq!(plain_error("a (os error 2)_.txt"), "a (os error 2)_.txt");
    }

    #[test]
    fn a_quoted_name_that_ends_like_the_tail_stays_whole() {
        assert_eq!(
            plain_error("Opened \u{201c}a (os error 2)\u{201d}."),
            "Opened \u{201c}a (os error 2)\u{201d}."
        );
        assert_eq!(
            plain_error("Undid Rename \"a (os error 2)\". (os error 5)"),
            "Undid Rename \"a (os error 2)\"."
        );
        assert_eq!(
            plain_error("\u{201c}b (os error 3)\u{201d}: Access denied (os error 5). Close it."),
            "\u{201c}b (os error 3)\u{201d}: Access denied. Close it."
        );
        assert_eq!(
            plain_error("\"x\" and \u{201c}y\u{201d} (os error 2)"),
            "\"x\" and \u{201c}y\u{201d}"
        );
    }

    #[test]
    fn a_quote_that_never_closes_does_not_protect_the_tail() {
        assert_eq!(plain_error("Lost \u{201c}a (os error 2)"), "Lost \u{201c}a");
        assert_eq!(plain_error("Lost \"a (os error 2)"), "Lost \"a");
    }

    #[test]
    fn text_without_a_complete_tail_stays() {
        assert_eq!(plain_error("Copied 0 items."), "Copied 0 items.");
        assert_eq!(plain_error("x (os error abc)"), "x (os error abc)");
        assert_eq!(plain_error("x (os error 2"), "x (os error 2");
        assert_eq!(plain_error("x (os error )"), "x (os error )");
        assert_eq!(plain_error(""), "");
    }
}
