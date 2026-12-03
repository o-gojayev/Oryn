# Testing every button on Windows

Window tests run without a real window, so they miss defects that only the platform shows, such as a menu that is cut off or a drag that never starts. `scripts/press.ps1` checks the real window instead.

## Build

```powershell
cargo build -p oryn-app --features pictures
```

This app saves a picture of its own window. When `ORYN_PICTURE_DIR` is set and a file `<name>.want` appears in that folder, the app writes `<name>.png` next to it and removes the `.want` file. On an error it writes `<name>.err`. A build without the feature has none of this code. The pictures do not need a screen, so a disconnected session works.

## Run

```powershell
powershell -ExecutionPolicy Bypass -File scripts\press.ps1
```

| Parameter | Meaning | Default |
| --- | --- | --- |
| `-Exe` | The program to start | `target\debug\oryn.exe` |
| `-Out` | Folder for pictures, test files and data | `%TEMP%\oryn-press` |
| `-Only` | Only elements whose name matches a pattern, for example `Settings*` | all |
| `-Start` | Which window setups to use: `main`, `file`, `folder`, `empty`, `more`, `settings` | all |

The script uses its own data folder and two test folders under `-Out`. `-Out` must be empty, new or a folder from an earlier run, because its content is replaced. Eject is never pressed. Paste is pressed only when the clipboard holds files of the test folders, so your own files and text stay out of them. For each element it starts a fresh window, presses it, and ends only the process that it started. Over SSH there is no desktop, so run the script in the signed-in session, for example from a scheduled task.

## Result

Each press prints one line: what changed, `nothing changed`, `ENDED` when the program ended, `SKIPPED` when Paste was left alone because of the clipboard, or `MISSING` when the element was not found. `NOT READY` means that the window showed no buttons after the start, and `NO PICTURE` that a picture failed or did not come, for example in a build without the `pictures` feature. The exit code is 1 after any of these four. Pictures before (`-a`) and after (`-b`) each press are in a folder per setup under `-Out`. The Home, Desktop, Documents, Downloads and Trash entries get no pictures, because they show private folders.
