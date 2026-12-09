use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{ChildStderr, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::bookmarks::check_name;
use crate::json_store;
use crate::tools::launch::split_command;

const NOTHING: &str = "Select a file or folder first.";
const NO_OTHER: &str = "The other pane is inside an archive or on a server.";
const BROKEN: &str =
    "Your commands could not be read, so commands.json was kept as commands.json.bad.";
const TAIL_BYTES: usize = 2048;
const TAIL_LINES: usize = 3;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserCommand {
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserCommands {
    pub list: Vec<UserCommand>,
}

#[derive(Default)]
pub struct Place {
    pub file: Option<PathBuf>,
    pub selected: Vec<PathBuf>,
    pub dir: PathBuf,
    pub other: Option<PathBuf>,
}

#[derive(PartialEq)]
enum Piece<'a> {
    Text(&'a str),
    File,
    Selected,
    Dir,
    Other,
}

fn pieces(arg: &str) -> Result<Vec<Piece<'_>>, String> {
    let mut out = Vec::new();
    let mut rest = arg;
    while let Some(at) = rest.find('%') {
        out.push(Piece::Text(&rest[..at]));
        let mut after = rest[at + 1..].chars();
        out.push(match after.next() {
            Some('f') => Piece::File,
            Some('s') => Piece::Selected,
            Some('d') => Piece::Dir,
            Some('o') => Piece::Other,
            Some('%') => Piece::Text("%"),
            other => return Err(unknown(other)),
        });
        rest = after.as_str();
    }
    out.push(Piece::Text(rest));
    Ok(out)
}

fn unknown(letter: Option<char>) -> String {
    let code: String = std::iter::once('%').chain(letter).collect();
    format!(
        "\u{201c}{code}\u{201d} is not a placeholder. Use %f, %s, %d, %o, or %% for a percent sign."
    )
}

fn quote(word: &str) -> String {
    if !word.is_empty() && !word.contains(|c: char| c.is_whitespace() || c == '"' || c == '\'') {
        return word.to_string();
    }
    format!("\"{}\"", word.replace('"', "\"'\"'\""))
}

fn keep_tail(stderr: Option<ChildStderr>) -> mpsc::Receiver<Vec<u8>> {
    let (send, done) = mpsc::channel();
    std::thread::spawn(move || {
        let mut tail = Vec::new();
        let mut chunk = [0; 4096];
        if let Some(mut stderr) = stderr {
            while let Ok(n @ 1..) = stderr.read(&mut chunk) {
                tail.extend_from_slice(&chunk[..n]);
                tail.drain(..tail.len().saturating_sub(TAIL_BYTES));
            }
        }
        let _ = send.send(tail);
    });
    done
}

fn last_lines(tail: &[u8]) -> String {
    let text = String::from_utf8_lossy(tail);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines[lines.len().saturating_sub(TAIL_LINES)..].join(" / ")
}

impl UserCommand {
    pub fn line(&self) -> String {
        std::iter::once(&self.program)
            .chain(&self.args)
            .map(|word| quote(word))
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn expand(&self, at: &Place) -> Result<Vec<OsString>, String> {
        let mut out = Vec::new();
        for arg in &self.args {
            let pieces = pieces(arg)?;
            let items = if pieces.contains(&Piece::Selected) {
                if at.selected.is_empty() {
                    return Err(NOTHING.into());
                }
                at.selected.as_slice()
            } else {
                std::slice::from_ref(&at.dir)
            };
            for item in items {
                let mut value = OsString::new();
                for piece in &pieces {
                    value.push(match piece {
                        Piece::Text(text) => OsStr::new(text),
                        Piece::File => at.file.as_deref().ok_or(NOTHING)?.as_os_str(),
                        Piece::Selected => item.as_os_str(),
                        Piece::Dir => at.dir.as_os_str(),
                        Piece::Other => at.other.as_deref().ok_or(NO_OTHER)?.as_os_str(),
                    });
                }
                out.push(value);
            }
        }
        Ok(out)
    }

    pub fn run(&self, at: &Place, wait: Duration) -> Result<(), String> {
        let args = self.expand(at)?;
        let mut command = Command::new(&self.program);
        command
            .args(args)
            .current_dir(&at.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("Could not start \u{201c}{}\u{201d}: {e}", self.program))?;
        let tail = keep_tail(child.stderr.take());
        let deadline = Instant::now() + wait;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                _ => {
                    std::thread::spawn(move || child.wait());
                    return Ok(());
                }
            }
        };
        if status.success() {
            return Ok(());
        }
        let lines = last_lines(
            &tail
                .recv_timeout(Duration::from_millis(500))
                .unwrap_or_default(),
        );
        let how = match status.code() {
            Some(code) => format!("ended with error {code}"),
            None => "was stopped".to_string(),
        };
        let name = &self.name;
        Err(if lines.is_empty() {
            format!("\u{201c}{name}\u{201d} {how}.")
        } else {
            format!("\u{201c}{name}\u{201d} {how}: {lines}")
        })
    }
}

impl UserCommands {
    pub fn path() -> Option<PathBuf> {
        crate::services::fs_config::data_dir()
            .ok()
            .map(|d| d.join("commands.json"))
    }

    pub fn load_from(path: &Path) -> Result<Self, String> {
        let found = path.exists();
        match json_store::load::<Self>(path, |_| true) {
            Some(commands) => Ok(commands),
            None if found => Err(BROKEN.into()),
            None => Ok(Self::default()),
        }
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        json_store::save(path, self)
    }

    pub fn load() -> Result<Self, String> {
        Self::path().map_or(Ok(Self::default()), |p| Self::load_from(&p))
    }

    pub fn save(&self) {
        if let Some(p) = Self::path() {
            let _ = self.save_to(&p);
        }
    }

    pub fn put(&mut self, index: Option<usize>, name: &str, line: &str) -> Result<usize, String> {
        let others = self
            .list
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != index)
            .map(|(_, c)| c.name.as_str());
        let name = check_name("command", name, others)?;
        let mut args = split_command(line)?;
        let program = args.remove(0);
        args.iter().try_for_each(|arg| pieces(arg).map(drop))?;
        let command = UserCommand {
            name,
            program,
            args,
        };
        match index {
            Some(i) => {
                self.list[i] = command;
                Ok(i)
            }
            None => {
                self.list.push(command);
                Ok(self.list.len() - 1)
            }
        }
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.list.len() {
            self.list.remove(index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;

    const PROGRAM: &str = "oryn-test-program";

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn command(args: &[&str]) -> UserCommand {
        UserCommand {
            name: "Test".into(),
            program: "tool".into(),
            args: words(args),
        }
    }

    fn place() -> Place {
        Place {
            file: Some(PathBuf::from("/work/a b.txt")),
            selected: vec![PathBuf::from("/work/a b.txt"), PathBuf::from("/work/c")],
            dir: PathBuf::from("/work"),
            other: Some(PathBuf::from("/other side")),
        }
    }

    fn expanded(args: &[&str], at: &Place) -> Result<Vec<String>, String> {
        command(args).expand(at).map(|list| {
            list.into_iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        })
    }

    fn test_program(mode: &str, rest: &[&str]) -> UserCommand {
        let test = module_path!().split_once("::").unwrap().1;
        let mut args = words(&["--exact"]);
        args.push(format!("{test}::program_for_tests"));
        args.extend(words(&[PROGRAM, mode]));
        args.extend(words(rest));
        UserCommand {
            name: "Test".into(),
            program: std::env::current_exe()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            args,
        }
    }

    fn start(program: &UserCommand, wait: Duration) -> Result<(), String> {
        let at = Place {
            dir: std::env::temp_dir(),
            ..Place::default()
        };
        program.run(&at, wait)
    }

    #[test]
    fn program_for_tests() {
        let args: Vec<String> = std::env::args().collect();
        let Some(at) = args.iter().position(|a| a == PROGRAM) else {
            return;
        };
        let mut err = std::io::stderr();
        match args[at + 1].as_str() {
            "fail" => {
                err.write_all(b"one\ntwo\n\nthree\n  four  \nfive\n")
                    .unwrap();
                std::process::exit(3);
            }
            "quiet" => std::process::exit(2),
            "flood" => {
                for n in 1..=10_000 {
                    writeln!(err, "line {n}").unwrap();
                }
                std::process::exit(1);
            }
            "sleep" => std::thread::sleep(Duration::from_secs(1)),
            "where" => {
                let mut input = String::new();
                std::io::stdin().read_to_string(&mut input).unwrap();
                let cwd = std::env::current_dir().unwrap();
                fs::write(&args[at + 2], format!("{}|{input}", cwd.display())).unwrap();
            }
            _ => {}
        }
    }

    #[test]
    fn each_placeholder_takes_its_value() {
        assert_eq!(
            expanded(&["-f", "%f", "--in=%d", "%o", "100%%", "%%s"], &place()).unwrap(),
            words(&[
                "-f",
                "/work/a b.txt",
                "--in=/work",
                "/other side",
                "100%",
                "%s"
            ])
        );
    }

    #[test]
    fn an_argument_of_only_percent_s_gives_one_argument_per_item() {
        assert_eq!(
            expanded(&["x", "%s", "y"], &place()).unwrap(),
            words(&["x", "/work/a b.txt", "/work/c", "y"])
        );
    }

    #[test]
    fn percent_s_inside_a_longer_argument_repeats_it_for_each_item() {
        assert_eq!(
            expanded(&["--in=%s:%d"], &place()).unwrap(),
            words(&["--in=/work/a b.txt:/work", "--in=/work/c:/work"])
        );
    }

    #[test]
    fn hostile_names_pass_as_single_full_paths() {
        let names = [
            "a b.txt",
            "say \"hi\".txt",
            "it's.txt",
            "x;rm -rf y",
            "$(touch pwned)",
            "`id`",
            "-rf",
            "--help",
            "a\nb",
        ];
        let dir = PathBuf::from("/work");
        let at = Place {
            file: Some(dir.join("-rf")),
            selected: names.iter().map(|n| dir.join(n)).collect(),
            dir: dir.clone(),
            other: None,
        };
        let want: Vec<String> = std::iter::once("/work/-rf".to_string())
            .chain(names.iter().map(|n| format!("/work/{n}")))
            .collect();
        assert_eq!(expanded(&["%f", "%s"], &at).unwrap(), want);
    }

    #[test]
    fn a_name_that_looks_like_a_placeholder_is_not_expanded_again() {
        let at = Place {
            file: Some(PathBuf::from("/work/%d %s %%.txt")),
            selected: vec![PathBuf::from("/work/%o")],
            dir: PathBuf::from("/work"),
            other: None,
        };
        assert_eq!(
            expanded(&["%f", "%s"], &at).unwrap(),
            words(&["/work/%d %s %%.txt", "/work/%o"])
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_is_not_valid_text_keeps_its_bytes() {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        let name = OsStr::from_bytes(b"caf\xe9.txt");
        let at = Place {
            selected: vec![Path::new("/work").join(name)],
            ..Place::default()
        };
        let args = command(&["%s"]).expand(&at).unwrap();
        assert_eq!(args[0].clone().into_vec(), b"/work/caf\xe9.txt".to_vec());
    }

    #[test]
    fn an_unknown_placeholder_or_a_lone_percent_is_refused() {
        assert_eq!(
            expanded(&["%x"], &place()).unwrap_err(),
            "\u{201c}%x\u{201d} is not a placeholder. Use %f, %s, %d, %o, or %% for a percent sign."
        );
        assert!(expanded(&["50%"], &place())
            .unwrap_err()
            .starts_with("\u{201c}%\u{201d} is not"));
        assert!(expanded(&["%S"], &place()).is_err());
    }

    #[test]
    fn nothing_under_the_cursor_asks_for_a_selection() {
        let empty = Place {
            dir: PathBuf::from("/work"),
            ..Place::default()
        };
        assert_eq!(expanded(&["%f"], &empty).unwrap_err(), NOTHING);
        assert_eq!(expanded(&["%s"], &empty).unwrap_err(), NOTHING);
        assert_eq!(expanded(&["%d"], &empty).unwrap(), words(&["/work"]));
    }

    #[test]
    fn percent_o_needs_the_other_pane_on_this_computer() {
        let at = Place {
            other: None,
            ..place()
        };
        assert_eq!(expanded(&["%o"], &at).unwrap_err(), NO_OTHER);
        assert!(expanded(&["%d"], &at).is_ok());
    }

    #[test]
    fn put_adds_then_replaces_and_checks_the_name_and_the_line() {
        let mut list = UserCommands::default();
        assert_eq!(
            list.put(None, " Zip ", "zip -r \"my archive.zip\" %s"),
            Ok(0)
        );
        assert_eq!(
            list.list[0],
            UserCommand {
                name: "Zip".into(),
                program: "zip".into(),
                args: words(&["-r", "my archive.zip", "%s"]),
            }
        );
        list.put(None, "Open", "open %f").unwrap();
        assert_eq!(
            list.put(None, "zip", "x"),
            Err("A command named \u{201c}zip\u{201d} already exists.".into())
        );
        assert_eq!(
            list.put(None, " ", "x"),
            Err("Enter a command name.".into())
        );
        assert_eq!(list.put(None, "New", "  "), Err("Enter a command.".into()));
        assert_eq!(
            list.put(None, "New", "\"x"),
            Err("Missing closing quote.".into())
        );
        assert!(list.put(None, "New", "x %q").unwrap_err().contains("%q"));
        assert!(list.put(Some(1), "ZIP", "x").is_err());
        assert_eq!(list.put(Some(0), "ZIP", "tar -cf a.tar %s"), Ok(0));
        assert_eq!(list.list[0].name, "ZIP");
        assert_eq!(list.list[0].program, "tar");
        assert_eq!(list.put(None, "Last", "y"), Ok(2));
        assert_eq!(list.list.len(), 3);
    }

    #[test]
    fn the_line_reads_back_as_the_same_words() {
        let tricky = UserCommand {
            name: "Test".into(),
            program: "C:\\Program Files\\x.exe".into(),
            args: words(&["-a", "", "two words", "say \"hi\"", "it's", "a\"b'c", "%s"]),
        };
        let line = tricky.line();
        assert_eq!(
            line,
            "\"C:\\Program Files\\x.exe\" -a \"\" \"two words\" \"say \"'\"'\"hi\"'\"'\"\" \"it's\" \"a\"'\"'\"b'c\" %s"
        );
        let mut again = UserCommands::default();
        again.put(None, "Test", &line).unwrap();
        assert_eq!(again.list[0], tricky);
    }

    #[test]
    fn remove_drops_by_index_and_ignores_a_bad_index() {
        let mut list = UserCommands::default();
        list.put(None, "A", "a").unwrap();
        list.put(None, "B", "b").unwrap();
        list.remove(0);
        list.remove(5);
        assert_eq!(list.list.len(), 1);
        assert_eq!(list.list[0].name, "B");
    }

    #[test]
    fn commands_survive_a_save_and_a_load() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("commands.json");
        assert_eq!(UserCommands::load_from(&file), Ok(UserCommands::default()));
        let mut list = UserCommands::default();
        list.put(None, "Zip", "zip -r out.zip %s").unwrap();
        list.save_to(&file).unwrap();
        assert_eq!(UserCommands::load_from(&file), Ok(list));
    }

    #[test]
    fn a_broken_file_is_set_aside_with_a_plain_message() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("commands.json");
        fs::write(&file, "{ \"list\": [ { \"name\": 1 } ] }").unwrap();
        assert_eq!(UserCommands::load_from(&file), Err(BROKEN.into()));
        assert!(!file.exists());
        assert!(tmp.path().join("commands.json.bad").exists());
    }

    #[test]
    fn a_program_that_cannot_start_says_so() {
        let missing = UserCommand {
            program: "oryn-no-such-program".into(),
            ..command(&[])
        };
        let err = start(&missing, Duration::from_secs(5)).unwrap_err();
        assert!(
            err.starts_with("Could not start \u{201c}oryn-no-such-program\u{201d}: "),
            "{err}"
        );
    }

    #[test]
    fn a_failing_program_reports_its_code_and_its_last_lines_of_errors() {
        let err = start(&test_program("fail", &[]), Duration::from_secs(60)).unwrap_err();
        assert_eq!(
            err,
            "\u{201c}Test\u{201d} ended with error 3: three / four / five"
        );
    }

    #[test]
    fn a_failing_program_with_no_error_text_reports_only_its_code() {
        let err = start(&test_program("quiet", &[]), Duration::from_secs(60)).unwrap_err();
        assert_eq!(err, "\u{201c}Test\u{201d} ended with error 2.");
    }

    #[test]
    fn a_flood_of_error_text_is_read_while_it_runs_and_cut_to_the_end() {
        let err = start(&test_program("flood", &[]), Duration::from_secs(60)).unwrap_err();
        assert_eq!(
            err,
            "\u{201c}Test\u{201d} ended with error 1: line 9998 / line 9999 / line 10000"
        );
    }

    #[test]
    fn a_program_that_ends_well_reports_nothing() {
        assert_eq!(
            start(&test_program("none", &[]), Duration::from_secs(60)),
            Ok(())
        );
    }

    #[test]
    fn a_program_still_running_after_the_wait_is_left_to_run() {
        let begun = Instant::now();
        assert_eq!(
            start(&test_program("sleep", &[]), Duration::from_millis(50)),
            Ok(())
        );
        assert!(begun.elapsed() < Duration::from_millis(900));
    }

    #[test]
    fn a_program_runs_in_the_given_folder_with_empty_input() {
        let tmp = tempfile::tempdir().unwrap();
        let out = tmp.path().join("where.txt");
        let program = test_program("where", &[&out.to_string_lossy()]);
        let at = Place {
            dir: tmp.path().to_path_buf(),
            ..Place::default()
        };
        program.run(&at, Duration::from_secs(60)).unwrap();
        let text = fs::read_to_string(&out).unwrap();
        let (cwd, input) = text.split_once('|').unwrap();
        assert_eq!(
            fs::canonicalize(cwd).unwrap(),
            fs::canonicalize(tmp.path()).unwrap()
        );
        assert_eq!(input, "");
    }

    #[cfg(unix)]
    #[test]
    fn a_program_stopped_by_a_signal_says_it_was_stopped() {
        let killed = UserCommand {
            program: "sh".into(),
            ..command(&["-c", "echo bye >&2; kill -9 $$"])
        };
        let err = start(&killed, Duration::from_secs(60)).unwrap_err();
        assert_eq!(err, "\u{201c}Test\u{201d} was stopped: bye");
    }
}
