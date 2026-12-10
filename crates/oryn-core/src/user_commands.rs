use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::bookmarks::check_name;
use crate::tools::launch::split_command;

const NOTHING: &str = "Select a file or folder first.";
const NO_OTHER: &str = "The other pane is inside an archive or on a server.";
const BROKEN: &str =
    "Your commands could not be read, so commands.json was kept as commands.json.bad.";
#[cfg(unix)]
const OPEN_TO_OTHERS: &str = "commands.json or its folder can be changed by other users, so your commands were not loaded. Make them writable only by you.";
const UNREADABLE: &str = "Your commands could not be read";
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

#[cfg(unix)]
fn trusted(file: &std::fs::File, path: &Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let me = unsafe { libc::geteuid() };
    let safe = |meta: std::io::Result<std::fs::Metadata>, owners: &[u32], mask: u32| {
        meta.is_ok_and(|m| owners.contains(&m.uid()) && m.mode() & mask == 0)
    };
    let dir = std::fs::metadata(path.parent().unwrap_or(Path::new(".")));
    let plain = file.metadata().is_ok_and(|m| m.is_file());
    if plain && safe(file.metadata(), &[me], 0o022) && safe(dir, &[me, 0], 0o002) {
        Ok(())
    } else {
        Err(OPEN_TO_OTHERS.into())
    }
}

#[cfg(not(unix))]
fn trusted(_: &std::fs::File, _: &Path) -> Result<(), String> {
    Ok(())
}

fn keep_tail(stderr: ChildStderr) -> mpsc::Receiver<Vec<u8>> {
    let (send, done) = mpsc::channel();
    std::thread::spawn(move || {
        let mut tail = Vec::new();
        let mut chunk = [0; 4096];
        let mut stderr = stderr;
        while let Ok(n @ 1..) = stderr.read(&mut chunk) {
            tail.extend_from_slice(&chunk[..n]);
            tail.drain(..tail.len().saturating_sub(TAIL_BYTES));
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

    pub fn start(&self, at: &Place) -> Result<Running, String> {
        let args = self.expand(at)?;
        let mut command = Command::new(&self.program);
        command
            .args(args)
            .current_dir(&at.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("Could not start \u{201c}{}\u{201d}: {e}", self.program))?;
        let tail = keep_tail(child.stderr.take().expect("stderr is piped"));
        Ok(Running {
            name: self.name.clone(),
            #[cfg(windows)]
            job: Job::around(&child),
            child,
            tail,
            status: None,
            stopped: false,
        })
    }
}

#[cfg(windows)]
struct Job(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
unsafe impl Send for Job {}

#[cfg(windows)]
impl Job {
    fn around(child: &Child) -> Option<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW};
        let job = Self(unsafe { CreateJobObjectW(None, windows::core::PCWSTR::null()) }.ok()?);
        unsafe { AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())) }.ok()?;
        Some(job)
    }

    fn end(&self) {
        let _ = unsafe { windows::Win32::System::JobObjects::TerminateJobObject(self.0, 1) };
    }
}

#[cfg(windows)]
impl Drop for Job {
    fn drop(&mut self) {
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
    }
}

pub struct Running {
    name: String,
    #[cfg(windows)]
    job: Option<Job>,
    child: Child,
    tail: mpsc::Receiver<Vec<u8>>,
    status: Option<ExitStatus>,
    stopped: bool,
}

impl Running {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn ended(&mut self) -> bool {
        let found = self.child.try_wait();
        self.status = found.as_ref().ok().copied().flatten();
        !matches!(found, Ok(None))
    }

    pub fn stop(&mut self) {
        if self.ended() {
            return;
        }
        self.stopped = true;
        #[cfg(unix)]
        unsafe {
            libc::kill(-(self.child.id() as libc::pid_t), libc::SIGKILL)
        };
        #[cfg(windows)]
        self.job.iter().for_each(Job::end);
        let _ = self.child.kill();
    }

    pub fn finish(self) -> Option<String> {
        let name = &self.name;
        if self.stopped {
            return Some(format!("Stopped \u{201c}{name}\u{201d}."));
        }
        let status = self.status.filter(|s| !s.success())?;
        let lines = last_lines(
            &self
                .tail
                .recv_timeout(Duration::from_millis(500))
                .unwrap_or_default(),
        );
        let how = match status.code() {
            Some(code) => format!("ended with error {code}"),
            None => "was stopped".to_string(),
        };
        Some(if lines.is_empty() {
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
        let mut open = std::fs::OpenOptions::new();
        open.read(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut open, libc::O_NONBLOCK);
        let mut file = match open.open(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            found => found.map_err(|e| format!("{UNREADABLE}: {e}"))?,
        };
        trusted(&file, path)?;
        let mut text = String::new();
        let read = file.read_to_string(&mut text).map_err(|e| e.to_string());
        read.and_then(|_| serde_json::from_str(&text).map_err(|e| e.to_string()))
            .map_err(|_| {
                let _ = std::fs::rename(path, path.with_extension("json.bad"));
                BROKEN.to_string()
            })
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        let text = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        let tmp = path.with_extension("json.tmp");
        let _ = std::fs::remove_file(&tmp);
        let mut open = std::fs::OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
        open.open(&tmp)?.write_all(&text)?;
        std::fs::rename(tmp, path)
    }

    pub fn load() -> Result<Self, String> {
        Self::path().map_or(Ok(Self::default()), |p| Self::load_from(&p))
    }

    pub fn save(&self) -> Result<(), String> {
        Self::path()
            .map_or(Ok(()), |p| self.save_to(&p))
            .map_err(|e| format!("Your commands could not be saved: {e}"))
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

    fn eventually(mut done: impl FnMut() -> bool) {
        let begun = std::time::Instant::now();
        while !done() {
            assert!(begun.elapsed() < Duration::from_secs(60), "timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn wait_end(running: &mut Running) {
        eventually(|| running.ended());
    }

    fn outcome_in(program: &UserCommand, at: &Place) -> Option<String> {
        match program.start(at) {
            Err(text) => Some(text),
            Ok(mut running) => {
                wait_end(&mut running);
                running.finish()
            }
        }
    }

    fn outcome(program: &UserCommand) -> Option<String> {
        let at = Place {
            dir: std::env::temp_dir(),
            ..Place::default()
        };
        outcome_in(program, &at)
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
            "sleep" => std::thread::sleep(Duration::from_secs(args[at + 2].parse().unwrap())),
            "parent" => {
                let sleeper = test_program("sleep", &[&args[at + 3]]);
                let mut child = Command::new(&sleeper.program)
                    .args(&sleeper.args)
                    .spawn()
                    .unwrap();
                fs::write(&args[at + 2], child.id().to_string()).unwrap();
                child.wait().unwrap();
            }
            _ => {
                let mut input = String::new();
                std::io::stdin().read_to_string(&mut input).unwrap();
                let cwd = std::env::current_dir().unwrap();
                fs::write(&args[at + 2], format!("{}|{input}", cwd.display())).unwrap();
            }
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
        let want: Vec<String> = std::iter::once("-rf")
            .chain(names)
            .map(|n| dir.join(n).to_string_lossy().into_owned())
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
        let err = outcome(&missing).unwrap();
        assert!(
            err.starts_with("Could not start \u{201c}oryn-no-such-program\u{201d}: "),
            "{err}"
        );
    }

    #[test]
    fn a_failing_program_reports_its_code_and_its_last_lines_of_errors() {
        assert_eq!(
            outcome(&test_program("fail", &[])).unwrap(),
            "\u{201c}Test\u{201d} ended with error 3: three / four / five"
        );
    }

    #[test]
    fn a_failing_program_with_no_error_text_reports_only_its_code() {
        assert_eq!(
            outcome(&test_program("quiet", &[])).unwrap(),
            "\u{201c}Test\u{201d} ended with error 2."
        );
    }

    #[test]
    fn a_flood_of_error_text_is_read_while_it_runs_and_cut_to_the_end() {
        assert_eq!(
            outcome(&test_program("flood", &[])).unwrap(),
            "\u{201c}Test\u{201d} ended with error 1: line 9998 / line 9999 / line 10000"
        );
    }

    #[test]
    fn a_program_that_ends_well_reports_nothing() {
        assert_eq!(outcome(&test_program("sleep", &["0"])), None);
    }

    #[test]
    fn stop_after_the_end_keeps_the_real_outcome() {
        let at = Place {
            dir: std::env::temp_dir(),
            ..Place::default()
        };
        let mut running = test_program("quiet", &[]).start(&at).unwrap();
        wait_end(&mut running);
        running.stop();
        assert_eq!(
            running.finish().unwrap(),
            "\u{201c}Test\u{201d} ended with error 2."
        );
    }

    #[test]
    fn a_running_program_can_be_stopped() {
        let begun = std::time::Instant::now();
        let at = Place {
            dir: std::env::temp_dir(),
            ..Place::default()
        };
        let mut running = test_program("sleep", &["60"]).start(&at).unwrap();
        assert_eq!(running.name(), "Test");
        assert!(!running.ended());
        running.stop();
        wait_end(&mut running);
        assert_eq!(running.finish().unwrap(), "Stopped \u{201c}Test\u{201d}.");
        assert!(begun.elapsed() < Duration::from_secs(30));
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
        assert_eq!(outcome_in(&program, &at), None);
        let text = fs::read_to_string(&out).unwrap();
        let (cwd, input) = text.split_once('|').unwrap();
        assert_eq!(
            fs::canonicalize(cwd).unwrap(),
            fs::canonicalize(tmp.path()).unwrap()
        );
        assert_eq!(input, "");
    }

    #[test]
    fn stopping_a_program_also_stops_what_it_started() {
        use sysinfo::{Pid, ProcessStatus, ProcessesToUpdate, System};
        let tmp = tempfile::tempdir().unwrap();
        let pid_file = tmp.path().join("pid");
        let at = Place {
            dir: tmp.path().to_path_buf(),
            ..Place::default()
        };
        let pid_path = pid_file.to_string_lossy();
        let quick = test_program("parent", &[&pid_path, "0"]);
        assert_eq!(outcome_in(&quick, &at), None);
        fs::remove_file(&pid_file).unwrap();
        let parent = test_program("parent", &[&pid_path, "300"]);
        let mut running = parent.start(&at).unwrap();
        let mut pid = 0;
        eventually(|| {
            let found = fs::read_to_string(&pid_file).ok();
            found
                .and_then(|t| t.trim().parse().ok())
                .map(|n| pid = n)
                .is_some()
        });
        let pid = Pid::from_u32(pid);
        let mut system = System::new().unwrap();
        let alive = |system: &mut System| {
            system.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
            system
                .process(pid)
                .is_some_and(|p| p.status() != ProcessStatus::Zombie)
        };
        assert!(alive(&mut system));
        running.stop();
        wait_end(&mut running);
        eventually(|| !alive(&mut system));
    }

    #[cfg(unix)]
    #[test]
    fn a_commands_file_that_cannot_be_opened_is_kept_and_named() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("commands.json");
        UserCommands::default().save_to(&file).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        let err = UserCommands::load_from(&file).unwrap_err();
        assert!(err.starts_with(UNREADABLE), "{err}");
        assert!(file.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_pipe_in_place_of_the_commands_file_is_refused_without_waiting() {
        use std::os::unix::ffi::OsStrExt;
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("commands.json");
        let name = std::ffi::CString::new(file.as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert_eq!(UserCommands::load_from(&file), Err(OPEN_TO_OTHERS.into()));
        assert!(file.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_commands_file_others_can_change_is_not_loaded() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("commands.json");
        let mut list = UserCommands::default();
        list.put(None, "Zip", "zip %s").unwrap();
        list.save_to(&file).unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&file), 0o600);
        assert_eq!(UserCommands::load_from(&file), Ok(list.clone()));
        for open in [0o620, 0o602] {
            fs::set_permissions(&file, fs::Permissions::from_mode(open)).unwrap();
            assert_eq!(UserCommands::load_from(&file), Err(OPEN_TO_OTHERS.into()));
            assert!(file.exists());
        }
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(UserCommands::load_from(&file), Err(OPEN_TO_OTHERS.into()));
        fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o770)).unwrap();
        assert_eq!(UserCommands::load_from(&file), Ok(list));
        fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_program_stopped_by_a_signal_says_it_was_stopped() {
        let killed = UserCommand {
            program: "sh".into(),
            ..command(&["-c", "echo bye >&2; kill -9 $$"])
        };
        assert_eq!(
            outcome(&killed).unwrap(),
            "\u{201c}Test\u{201d} was stopped: bye"
        );
    }
}
