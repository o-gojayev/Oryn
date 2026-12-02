use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Mac,
    Windows,
    Linux,
}

impl Os {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Os::Mac
        } else if cfg!(target_os = "windows") {
            Os::Windows
        } else {
            Os::Linux
        }
    }
}

pub fn split_command(text: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut quote: Option<char> = None;
    for c in text.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => word.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                in_word = true;
            }
            None if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            None => {
                word.push(c);
                in_word = true;
            }
        }
    }
    if quote.is_some() {
        return Err("Missing closing quote.".into());
    }
    if in_word {
        words.push(word);
    }
    match words.first() {
        Some(first) if !first.is_empty() => Ok(words),
        _ => Err("Enter a command.".into()),
    }
}

pub fn open_with_command(app: &str, file: &Path, os: Os) -> Result<(String, Vec<String>), String> {
    if app.trim().is_empty() {
        return Err("Enter an app name.".into());
    }
    match os {
        Os::Mac => Ok((
            "open".into(),
            vec!["-a".into(), app.trim().into(), path_arg(file)],
        )),
        Os::Windows | Os::Linux => with_file(split_command(app)?, file),
    }
}

pub fn editor_command(editor: &str, file: &Path, os: Os) -> Result<(String, Vec<String>), String> {
    if editor.trim().is_empty() {
        return Ok(match os {
            Os::Mac => ("open".into(), vec!["-t".into(), path_arg(file)]),
            Os::Windows => ("notepad.exe".into(), vec![path_arg(file)]),
            Os::Linux => ("xdg-open".into(), vec![path_arg(file)]),
        });
    }
    with_file(split_command(editor)?, file)
}

pub fn remember(recent: &mut Vec<String>, app: &str) {
    let app = app.trim();
    if app.is_empty() {
        return;
    }
    recent.retain(|r| r != app);
    recent.insert(0, app.to_string());
    recent.truncate(8);
}

fn path_arg(file: &Path) -> String {
    file.to_string_lossy().into_owned()
}

fn with_file(mut words: Vec<String>, file: &Path) -> Result<(String, Vec<String>), String> {
    let program = words.remove(0);
    words.push(path_arg(file));
    Ok((program, words))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const ALL: [Os; 3] = [Os::Mac, Os::Windows, Os::Linux];

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn current_is_mac_on_a_mac() {
        assert_eq!(Os::current(), Os::Mac);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn current_is_windows_on_windows() {
        assert_eq!(Os::current(), Os::Windows);
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    #[test]
    fn current_is_linux_elsewhere() {
        assert_eq!(Os::current(), Os::Linux);
    }

    #[test]
    fn split_separates_words_on_any_spaces() {
        assert_eq!(split_command("code -w").unwrap(), words(&["code", "-w"]));
        assert_eq!(
            split_command("  vim \t -u  NONE ").unwrap(),
            words(&["vim", "-u", "NONE"])
        );
    }

    #[test]
    fn split_groups_quoted_text_and_drops_the_quotes() {
        assert_eq!(
            split_command(r#""C:\Program Files\Sublime Text\subl.exe" -w"#).unwrap(),
            words(&[r"C:\Program Files\Sublime Text\subl.exe", "-w"])
        );
        assert_eq!(
            split_command("'my app' x").unwrap(),
            words(&["my app", "x"])
        );
    }

    #[test]
    fn split_keeps_backslashes_as_they_are() {
        assert_eq!(
            split_command(r"C:\tools\ed.exe --name a\b").unwrap(),
            words(&[r"C:\tools\ed.exe", "--name", r"a\b"])
        );
    }

    #[test]
    fn split_keeps_an_empty_quoted_argument() {
        assert_eq!(
            split_command(r#"ed "" x"#).unwrap(),
            words(&["ed", "", "x"])
        );
    }

    #[test]
    fn split_rejects_blank_text() {
        assert!(split_command("").is_err());
        assert!(split_command("   ").is_err());
        assert!(split_command(r#""""#).is_err());
    }

    #[test]
    fn split_rejects_an_unclosed_quote() {
        assert_eq!(
            split_command(r#""C:\Program Files\x.exe -w"#).unwrap_err(),
            "Missing closing quote."
        );
        assert!(split_command("'abc").is_err());
    }

    #[test]
    fn mac_open_with_keeps_the_app_name_as_one_argument() {
        let file = Path::new("/docs/a.txt");
        assert_eq!(
            open_with_command("Visual Studio Code", file, Os::Mac).unwrap(),
            (
                "open".to_string(),
                words(&["-a", "Visual Studio Code", "/docs/a.txt"])
            )
        );
    }

    #[test]
    fn mac_open_with_rejects_a_blank_app() {
        let file = Path::new("/docs/a.txt");
        assert!(open_with_command("  ", file, Os::Mac).is_err());
    }

    #[test]
    fn windows_and_linux_open_with_split_the_app_and_append_the_file() {
        let file = Path::new(r"C:\docs\a.txt");
        assert_eq!(
            open_with_command(
                r#""C:\Program Files\Sublime Text\subl.exe" -w"#,
                file,
                Os::Windows
            )
            .unwrap(),
            (
                r"C:\Program Files\Sublime Text\subl.exe".to_string(),
                words(&["-w", r"C:\docs\a.txt"])
            )
        );
        let file = Path::new("/home/me/a.txt");
        assert_eq!(
            open_with_command("gimp --new", file, Os::Linux).unwrap(),
            ("gimp".to_string(), words(&["--new", "/home/me/a.txt"]))
        );
    }

    #[test]
    fn windows_and_linux_open_with_reject_a_blank_app() {
        let file = Path::new("/a.txt");
        assert!(open_with_command("", file, Os::Windows).is_err());
        assert!(open_with_command(" ", file, Os::Linux).is_err());
    }

    #[test]
    fn blank_editor_uses_the_system_text_editor_on_each_os() {
        let file = Path::new("/docs/a.txt");
        for editor in ["", "   "] {
            assert_eq!(
                editor_command(editor, file, Os::Mac).unwrap(),
                ("open".to_string(), words(&["-t", "/docs/a.txt"]))
            );
            assert_eq!(
                editor_command(editor, file, Os::Windows).unwrap(),
                ("notepad.exe".to_string(), words(&["/docs/a.txt"]))
            );
            assert_eq!(
                editor_command(editor, file, Os::Linux).unwrap(),
                ("xdg-open".to_string(), words(&["/docs/a.txt"]))
            );
        }
    }

    #[test]
    fn custom_editor_gets_its_flags_and_the_file_on_each_os() {
        let file = PathBuf::from("/docs/a.txt");
        for os in ALL {
            assert_eq!(
                editor_command("myedit --wait", &file, os).unwrap(),
                ("myedit".to_string(), words(&["--wait", "/docs/a.txt"]))
            );
        }
    }

    #[test]
    fn custom_editor_with_an_unclosed_quote_is_an_error() {
        let file = Path::new("/docs/a.txt");
        for os in ALL {
            assert!(editor_command("\"code -w", file, os).is_err());
        }
    }

    #[test]
    fn remember_puts_the_app_first_without_duplicates() {
        let mut recent = words(&["b", "a"]);
        remember(&mut recent, "a");
        assert_eq!(recent, words(&["a", "b"]));
        remember(&mut recent, "  c  ");
        assert_eq!(recent, words(&["c", "a", "b"]));
    }

    #[test]
    fn remember_ignores_a_blank_app() {
        let mut recent = words(&["a"]);
        remember(&mut recent, "   ");
        assert_eq!(recent, words(&["a"]));
    }

    #[test]
    fn remember_keeps_the_eight_newest_apps() {
        let mut recent = Vec::new();
        for n in 1..=10 {
            remember(&mut recent, &format!("app{n}"));
        }
        assert_eq!(recent.len(), 8);
        assert_eq!(recent.first().map(String::as_str), Some("app10"));
        assert_eq!(recent.last().map(String::as_str), Some("app3"));
    }
}
