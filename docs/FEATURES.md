# Oryn features

## Workspace

- Two independent panes, each with its own tabs, history and selection. Switch with Tab, or go single-pane with Ctrl+\\.
- List, grid and column views. Grid view shows image thumbnails.
- A sidebar with favourites, drives, saved servers and colour tags. Add a folder to Favourites with + or Ctrl+D, remove it with the × on hover, and click a section title to collapse it.
- Breadcrumbs, Go to Folder (Ctrl+L or the pencil in the path bar), a filter box per pane, and a command palette (Ctrl+P) that runs any command or jumps to a typed path such as `~/Downloads`.
- The More menu (…) holds view, sort and hidden-file options and the folder commands.
- Git status letters and tag colours appear next to each file.
- Oryn reopens the folders you had open last time.
- Folders refresh on their own when files change on disk.
- Three interface sizes: 12, 14 or 16 px main text, and everything else follows. Switch with Ctrl+=, Ctrl+- and Ctrl+0, or in Settings.
- Six accent colours and the other preferences live in Settings (Ctrl+,).

## File operations

- Enter or double-click opens a file in its default app. Archives (`.zip`, `.7z`, `.tar`, `.tar.gz`, `.tar.bz2`, `.tar.xz`, `.tar.zst`) open like folders; you can preview, open and copy out the files inside.
- Cut, Copy and Paste (Ctrl+X, Ctrl+C, Ctrl+V), Swap Panes (Ctrl+U), Open in Terminal, and Properties (Alt+Enter).
- Change Permissions in Properties on macOS and Linux: read, write and execute for owner, group and others, with the octal value, and Apply to the contents for a folder (folders get the permissions, files never gain execute, links are skipped). It runs in the background, can be cancelled and lists items it could not change. Setuid, setgid and sticky are kept. On Windows, Change Attributes sets Read-only and Hidden.
- Copy or move to the other pane (F5, F6), drag and drop between panes and onto folders, duplicate, rename, new file and new folder.
- Conflicts ask whether to skip or replace before anything is overwritten.
- Long operations run in the background with a progress bar, Pause and Cancel buttons. A paused job shows Paused and can still be cancelled.
- Verify after copy (Settings, or Copy and verify in the copy dialog for one job) reads each copy back and compares its BLAKE3 hash with the source before the file counts as done. A mismatch is listed as failed, the bad copy is removed, a file already at the target stays as it was and a move keeps the original. Verify covers copies between folders on this computer, not files inside archives or on servers. Files of 64 MB or more are written to disk before they are put in place.
- An optional speed limit (Settings, Copy and move: 10, 50 or 100 MB/s) for copies and moves between folders on this computer. Server transfers are not limited.
- Move to Trash or delete permanently, with an optional confirmation.
- Batch rename with a live preview.
- Compress a selection to ZIP, or use Compress As… to pick ZIP, TAR.GZ, TAR.XZ or TAR.ZST and Fast, Normal or Smallest compression. Extract `.zip`, `.7z`, `.tar`, `.tar.gz`, `.tar.bz2`, `.tar.xz` and `.tar.zst` archives into a new folder. An extract stays inside that folder, refuses archives that unpack to far more than their size, and removes the folder when it fails or is cancelled.
- Resize and Convert Pictures: fit PNG, JPEG, WebP, GIF and BMP pictures into a largest size, convert to PNG, JPEG (with a quality) or lossless WebP, and remove location and camera data. New files go to the other pane or next to the originals, which are never replaced unless you pick Replace.
- Split a file into parts of 10 MB, 100 MB, 700 MB, 4 GB minus 1 byte (FAT32) or any size you type, with a `.sha256` file that `sha256sum -c` accepts. Join Files on the `.001` part puts them back together, checks the result against that file and asks before it replaces a file of the same name.
- Compress with Password… locks a ZIP with AES-256 (the default) or ZipCrypto. A password-protected ZIP, from Oryn or another app, asks for its password once when you open, preview, copy out or extract it. A file locked with another password asks for that one by name and the stopped extract or copy runs again. Oryn keeps the passwords in memory only while the archive is open, never saves them, and deletes the files it unpacked to open or preview when you leave the archive.
- Encrypt… and Decrypt… use the age format (`.age`) with a passphrase or with age and SSH (`ssh-ed25519`, `ssh-rsa`) public keys. Folders are packed into a `.tar` first. Opening or previewing a `.age` file decrypts a private copy that is deleted when you quit. A wrong key, a cancel or a damaged file leaves no output.
- Select by mask, by extension, invert, or select all.

## Quick View

Press F3 or Ctrl+Y. Arrow keys step through the folder.

- Code with syntax highlighting, plain text, and rendered Markdown.
- PDFs, drawn page by page as you scroll.
- Images and office documents: the text of Word (.docx, .doc, .rtf), PowerPoint (.pptx, .ppt) and OpenDocument (.odt, .odp) files, and the sheets of Excel (.xlsx, .xls, .xlsb) and .ods workbooks.
- Audio with playback and video with a preview frame, each with an Open button.
- A hex view for any file (Tab).

## Power tools

- **Search** (Ctrl+Shift+F) by name or contents, with regex and case options.
- **Find and replace** (Ctrl+Shift+H) across files, with a preview before writing.
- **Git** (Ctrl+Shift+G): status, stage, unstage, discard, commit, diff, branches, pull and push.
- **Compare folders** (Ctrl+Shift+D) and sync them in either direction or mirror them.
- **Duplicates** (Ctrl+Shift+U) finds identical files by content and moves extras to the Trash.
- **Empty Folders** (Find Empty Folders in the command palette) lists folders with nothing in them, including folders that hold only empty folders, and moves the ticked ones to the Trash with one Undo.
- **Checksums** (Ctrl+Shift+K): SHA-256, SHA-512 and BLAKE3, hashed side by side, with a field to paste an expected value. SHA-1 and MD5 are added when you pick their chip or paste a value of their length, and are marked as not secure, for matching old checksums only. Create checksum file writes `<name>.sha256` (or `.sha512`, `.b3`, `.sha1`, `.md5`) for the selected files and the files inside selected folders, in the format `sha256sum -c` reads. Open Checksums on a checksum file (a name ending in one of those extensions or in `.blake3`, `.sha256sum` and the like, `SHA256SUMS`, `MD5SUMS`, `B3SUMS`, `BLAKE3SUMS` and the like, any of these with `.txt` added, `CHECKSUMS` or `checksums.txt`) to check every file it lists, with a progress bar: each shows OK, FAILED, MISSING, UNREADABLE or INVALID LINE, with a summary. A line whose path leaves the folder, through `..`, an absolute path or a link that points outside, is marked invalid and not read, and anything that is not a regular file, such as a pipe or a device, is not opened. A file swapped for another file, a pipe or a link between the check and the read is reported, not read. Names that are not UTF-8 are written and read byte for byte. When you pick SHA-1 or MD5, only that algorithm is added, and only files that changed since they were hashed are read again. A list larger than 64 MiB, or one with no checksums, is hashed like any other file instead.
- **Disk space** (Ctrl+Shift+S) shows what takes up room in a folder.
- **Tags**: colour-tag files and list everything with a tag.
- **SFTP, FTPS and FTP** (Ctrl+Shift+R): saved profiles, host key check on first SFTP connect, browse, download and upload. FTPS uses explicit TLS (AUTH TLS) and checks the server certificate against the built-in list of trusted roots; an untrusted certificate stops the connection before the password is sent. Plain FTP shows a warning that the password and files travel unencrypted. FTP and FTPS use passive mode and password login; the port follows the protocol (22 or 21).
- **User commands** (Settings, Commands): run your own program on the selected files. In its arguments, `%f` is the file under the cursor, `%s` is each selected item as its own argument, `%d` is the active pane's folder, `%o` is the other pane's folder and `%%` is a percent sign. Each command is in the command palette as "Run: name" and can get its own keys on the Keyboard page. It runs in the active pane's folder without a shell, so names with spaces, quotes or `;` reach the program as they are. While a command runs, the palette has "Stop: name" to end it and anything it started. An error from the program shows in the status bar with the last lines it wrote. Commands are off inside archives and on servers.

## Terminal

Ctrl+\` or F9 opens a terminal drawer in the active pane's folder. It follows the pane as you move, restarts after the shell exits, and supports paste.

## Updates

Oryn checks GitHub for a newer release when it starts and shows an Update button in the header. Click it and choose Update and restart: Oryn downloads the build for your system, checks it against the release's SHA-256 checksums, puts it in place and restarts. On macOS it replaces the whole Oryn.app and checks its code signature first. Copies installed by a package manager, such as the `.deb`, are updated from the package manager instead, and the button opens the release page. Turn the check off in Settings.
