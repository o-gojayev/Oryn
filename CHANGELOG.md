# Changelog

All notable changes to **Oryn** are documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## [Unreleased]

### Added
- Ctrl+= (or Ctrl++, also on the number pad) makes the whole interface larger, Ctrl+- makes it smaller and Ctrl+0 puts it back to 14 px. On macOS the keys use Cmd. The choice is kept after a restart. The commands are also in the command palette and on the Keyboard page.

### Changed
- Interface scale in Settings is now Interface size with three choices: 12, 14 or 16 px. That is the size of the main text, and rows, buttons, icons and columns follow it. 14 px is the default. A scale of 80% or 90% becomes 12 px, 100% or 110% becomes 14 px, and 125% or 150% becomes 16 px.
- Text in the whole app uses the same three steps: 12 px for dates and notes, 14 px for names and buttons and 16 px for titles, instead of ten sizes from 10.5 to 18 px. The terminal text is 14 px.
- The size of the icons in Grid View is now Ctrl+Alt+= and Ctrl+Alt+- (Cmd+Option on macOS), because Ctrl+= and Ctrl+- scale the interface. Ctrl with the mouse wheel works as before.

### Fixed
- The list no longer cuts its dates or pushes the size to the edge when the interface is large or the window is small. The columns share the room there is, and a tight list writes the date shorter, such as `19:03`, `Yesterday` or `28 Sep`. When even that does not fit, Dimensions, Length and then the date make way so file names stay readable. The path in the status bar no longer touches the Terminal button.
- A long path in the path bar hides whole parent folders instead of cutting a name in half.

## [0.0.19] - 2026-12-10

### Added
- 7z, tar.bz2, tar.xz and tar.zst archives (also `.tbz2`, `.txz` and `.tzst`) open like folders, and you can preview, copy out and extract the files inside. Compress As… in the command palette and the context menu makes ZIP, TAR.GZ, TAR.XZ or TAR.ZST at Fast, Normal or Smallest compression. Tab reaches each choice and the arrow keys change it. Every extract keeps names inside the new folder and never follows a link out of it, skips devices and pipes, and stops an archive that unpacks to more than 1000 times its size (at least 256 MB, at most 5 GB) or holds more than 50,000 items. A damaged, cancelled or stopped extract removes the folder it made. A password-protected 7z says that it can't be opened yet. RAR is not supported. (#419)
- Resize and Convert Pictures. Select PNG, JPEG, WebP, GIF or BMP pictures and pick the largest size (1280, 1920, 2560, 3840 or a size you type like 1920x1080), the format (the same, PNG, JPEG or WebP), the JPEG quality and where the new files go: the other pane's folder or next to the originals. The aspect stays and smaller pictures are never enlarged. A turned phone photo is turned in its pixels, so it stays upright everywhere. Remove location and camera data is on by default and leaves no EXIF, GPS or XMP in the new file. Turn it off to keep the EXIF. WebP is saved lossless, and an animated GIF keeps its first picture. The originals stay as they are. When a name is taken it asks to skip, keep both or replace, and says when Replace would write over the originals. A picture too big to open safely (over 32768 pixels a side or 512 MB of pixels) is refused and the rest go on. Several pictures are made at once as a background job with progress and Cancel, and a cancelled or failed picture leaves no half-written file.
- Change Permissions in Properties (Alt+Enter) on macOS and Linux: tick read, write and execute for the owner, the group and others, or type the octal value, and the two stay in step. For a folder, Apply to the contents gives the folders inside the same permissions and gives files the read and write bits, and files keep execute only where they have it now and it is ticked. It runs as a background job with progress and Cancel, lists each item it could not change and goes on with the rest, skips links and never changes what they point to. Setuid, setgid and sticky stay as they are. On Windows, Change Attributes sets or clears Read-only and Hidden. (#416)
- Split File and Join Files. Split File cuts one file into `name.001`, `name.002` and so on in the other pane's folder, or next to the file when the other pane can't take new files. Pick 10 MB, 100 MB, 700 MB or FAT32 (4 GB minus 1 byte), or type a size like 1.5 GB. It also writes `name.sha256`, which `sha256sum -c` accepts once the parts are joined. Join Files on the `.001` part finds the other parts in order, names one that is missing, joins them into the other pane's folder and checks the result against `name.sha256`. A result that doesn't match is not kept. When a file with the joined name is already there, it asks whether to keep both or replace it. Split never replaces a file. Both run as background jobs with progress and Cancel.
- Password-protected ZIP. Compress with Password… in the command palette and the context menu asks for the password twice and a lock: AES-256 (the default, strong, but Windows and macOS need 7-Zip, Oryn or a similar app to open it, and file names stay visible without the password) or ZipCrypto (opens almost anywhere, but weak). Tab reaches the lock choice and the arrow keys change it. An encrypted ZIP, AES or ZipCrypto, asks for its password once when you open, preview, copy out of or extract it. A wrong password says so and asks again. A file locked with another password asks for that password by name, and an extract or copy it stopped leaves no half-done output and runs again once you type it. A ZIP replaced by another with the same name asks again. The passwords stay in memory only while the archive is open, are cleared after that and are never written to settings, logs or recent lists. Files Oryn unpacked from a locked ZIP to open or preview them are deleted when you leave the archive or quit, and leftovers older than a day are swept at start.
- Encrypt… and Decrypt… in the context menu and the command palette use the age format (`.age`). Encrypt with a passphrase (scrypt) typed twice, or with public keys: `age1…`, `ssh-ed25519` and `ssh-rsa` keys, or paths to files of keys, separated by commas. A folder is packed into a `.tar` first. Decrypt reads binary and armored files and asks for the passphrase, or for an age or SSH private key file you type or choose. On macOS and Linux, decrypted files are readable only by you. A wrong passphrase or key says so and asks again, and nothing is written. Opening or previewing a `.age` file asks for the key and shows a private decrypted copy that is deleted when you quit. The work goes to a work file that is renamed only when the whole file checks out, so a cancel, a wrong key or a damaged file leaves no output. A result that already exists asks to skip, keep both or replace. Large files stream and the job can be paused and cancelled.
- FTP and FTPS servers. The server tool (Ctrl+Shift+R) has SFTP, FTPS and FTP buttons, and the port follows the choice (22 or 21). Saved servers, the server pane, copy out, upload and move work the same as with SFTP. FTPS uses explicit TLS and checks the server certificate, so an untrusted certificate stops the connection with a plain message and the password is not sent. Plain FTP shows a warning that the password and files travel unencrypted. Servers saved before keep working as SFTP. Links on the server to folders open as folders, and removing a link leaves its target. A server that stops answering times out after 30 seconds, a transfer that moves under 4 KB in 30 seconds stops, and a download the server breaks off keeps the file it was going to replace. Names from the server with `/`, `\`, `..`, a line break or a NUL are skipped, and so are links whose name and target cannot be told apart.
- Checksums has BLAKE3 next to SHA-256 and SHA-512, and the three are hashed side by side, so a large file is done sooner than before. SHA-1 and MD5 are added when you pick them or paste a value of their length, and are marked as not secure, for matching old checksums only.
- Create checksum file writes a `.sha256`, `.sha512`, `.b3`, `.sha1` or `.md5` file for the selected files and folders, in the format `sha256sum -c` reads. Open Checksums on such a file, or on a `SHA256SUMS`-style file, to check every listed file. Each shows OK, FAILED or MISSING with a summary. Paths that leave the folder, including links that point outside, are marked invalid instead of read, and pipes and devices are never opened.
- The copy dialog has Copy and verify (Move and verify for a move). It verifies that one job, and its Retry, when Verify after copy is off in Settings. It is not offered for files inside archives or on servers, and is refused for a server destination. (#413)
- A speed limit for copies and moves in Settings, Copy and move: Off, 10, 50 or 100 MB/s. It applies to copies between folders on this computer that start after the change, not to server transfers. (#413)
- User commands. Settings has a new Commands page to add, edit and remove your own commands: a name and a program with its arguments. In the arguments, `%f` is the file under the cursor, `%s` is each selected item, `%d` is the active pane's folder, `%o` is the other pane's folder and `%%` is a percent sign. Each command shows in the command palette as "Run: name" and on the Keyboard page, where it can get its own keys. It runs in the active pane's folder without a shell, and each value is its own argument, so names with spaces, quotes or `;` reach the program as they are. While a command runs, the palette has "Stop: name" to end it and anything it started. If the program can't start or stops with an error, the last lines of its error output show in the status bar. Commands are saved in commands.json in the data folder, only you can change that file, and Oryn does not load it if other users can. Commands are off inside archives and on servers. (#414)

### Changed
- Verify after copy uses BLAKE3 and hashes the source while it copies, so the source is read once. A mismatch is listed as failed, the bad copy is removed, a file already at the target stays as it was and a move keeps the original. (#413)
- Files of 64 MB or more are written to disk before they get their final name, so a crash or power loss cannot leave an empty file in place. (#413)

### Fixed
- Checksums hashes many small files about four times faster, and checking a checksum file reads each file once, even when the list could be SHA-256 or BLAKE3. Picking SHA-1 or MD5 hashes only that algorithm, and only files that changed are hashed again.
- Checksum files keep file names that are not UTF-8 byte for byte, so such files check out instead of showing as missing. More list names are read, such as `SHA256SUMS.txt`, `*.sha256sum`, `*.blake3` and `BLAKE3SUMS`.
- Checking a checksum file shows a progress bar measured against the listed files. A file that is swapped for a pipe or a link while it is being checked is reported instead of read, and on Windows a folder whose path cannot be resolved is still checked.
- Download in the server tool writes to a work file first, so a download that fails or breaks off keeps the local file it would replace. Before, that file was emptied at the start.
- On Windows, Checksums now also compares the volume and file index of the file it opens with the file it checked, so a file of the same size and times swapped in between is reported as replaced instead of hashed. (#428)

## [0.0.18] - 2026-12-05

### Added
- Custom keyboard shortcuts. Settings has a new Keyboard page that lists every command with its keys. Click the keys of a command and press new ones. If another command uses them, a prompt offers Replace or Cancel. Each changed command has Reset, and Reset All puts every command back. Changes are saved in keymap.json in the data folder and show in the command palette and menus.

### Changed
- Clearer header and sidebar. The big folder title is gone and the toolbar icons sit in the header in its place, so the file list is taller. Below 1280 px the icons keep their own row. Toolbar buttons look like the buttons on the right, several icons are redrawn, drives get a coloured tile and section titles are larger. Sections are renamed: Pinned folders, Disks, Saved searches and Servers.
- On macOS, Move to Trash uses the system directly instead of asking Finder, so there is no wait, no sound and no request to control Finder. Put Back knows the exact name each item got in the Trash.
- Undo and Redo of a batch rename are much faster (4,000 files: 43 s before, 0.3 s now) and run in the background, so the window stays usable.
- Batch Rename, Keep Both, measuring selected folders, tags after a move, thumbnails and sorting now grow in step with the number of items, so large folders and selections are much faster.

### Fixed
- Move to another disk keeps tags and the resource fork. If extra data cannot be written, the copy stops and the source stays. Replace Text writes into the same file, so it keeps its tags, hard links and mode, and a file with two names is changed once. If a write fails, the old text is put back. (#331)
- Work files get a free name that fits the disk. A file of yours named like a work file, such as `.a.txt.oryn-part`, is no longer replaced or deleted by a copy, upload, extract or Replace Text, and copies of files with very long names work. (#325)
- Skip and Keep Both never replace a file, even one that another program creates at the target name during a copy, move or upload.
- Extract writes every item or names what is missing. Names that differ only in case, tar hard links and symlinks, zip symlinks and names like `C:x` are handled, and Compress keeps links inside a folder.
- An archive inside a folder whose name has a dotted capital I now opens, and a real folder named like `photos.zip` is treated as a folder.
- A file whose name ends like a system error, such as `a (os error 2)`, keeps its whole name in messages.

## [0.0.17] - 2026-12-04

### Fixed
- Find Duplicates checks every byte of the files it groups. Before, files over 2 MB were compared by size and three small samples, so two files that differed in the middle could be shown as copies and the only copy could be sent to the trash. Files that cannot be read are left out.
- A link that is copied or moved onto a folder of the same name no longer removes that folder. The item fails with "A folder with this name is already here, so it was not replaced." and the folder and its contents stay.
- A copy no longer writes through a folder in the destination that is a link. With Replace the link is removed, not its target, and a real folder is made in its place. With Skip the link is kept and nothing is written through it.
- Merging into a folder that already exists no longer gives it the mode and time of the source folder, so a private folder stays private.
- Replacing a file with one from a server writes to a temporary file first. Cancelling or losing the connection keeps the old file as it was.
- Copying "A.txt" and "a.txt" from a server to a disk that ignores case stops with an error that names both files, and a move keeps the server folder. Before, the second file replaced the first.
- Moving to a server removes only the files it sent. A file added to the local folder during the upload stays.
- A broken link in a server folder is copied as a link. Before, it was skipped and lost on a move.
- A move with Skip that keeps an existing local file no longer deletes the folder on the server.

## [0.0.16] - 2026-12-04

### Added
- A File types button in the toolbar, next to the view buttons, opens a menu with All and the seven types (Folders, Images, Videos, Audio, Documents, Archives, Code). A check mark shows the chosen ones, and picking a type works like its chip in the row. The button looks active while the pane has a type filter, so a filter stays visible when the row is hidden.

### Changed
- The file type row is hidden by default. Turn it on in Settings under Files and folders with Show type filters. A settings file that already has the row keeps its choice.
- Hiding the file type row in Settings no longer clears a chosen type.
- Bookmarks, Searches, Remote and Tags in the sidebar, and the Sync browsing, Flat view, Remote servers and Shelf buttons in the toolbar, are hidden until you turn them on in the new Sidebar and Toolbar sections of Settings. A hidden button still shows while its feature is on. Favorites always stays in the sidebar.
- Settings are now sorted into Appearance, Files and folders, Layout, Sidebar and Toolbar, with an icon and a summary for every section, and rows grouped into cards with a title and a description.
- The ".." item at the top of each folder is gone. Go up with the Parent folder button, Backspace or Alt+Up.

### Fixed
- A damaged tags or favorites file is kept with a `.bad` ending. Before, the next save replaced it and everything in it was lost.
- The tab stays readable in a small window. The Remote servers and Terminal buttons leave the header there, as both are also in the sidebar and the status bar.
- The More button no longer looks active while another menu is open.
- The toolbar moves to a second line in a small window. Before, its last buttons were cut off.
- The grid fills the window as soon as it opens and when the window changes size. Before, it showed one column until the next click or key.
- The grid shows the right number of columns at every interface scale, and the arrow keys move by that same count.
- Text on accent buttons is white or near black, whichever reads better, in normal and hover state for every accent.
- Danger buttons in dialogs and tools use one darker red with white text that reads clearly, in normal and hover state.
- The settings dialog keeps the same height in every section at 150% in a 900 by 560 window, and its section list scrolls when needed.
- Confirm, batch rename and other dialogs fit a 900 by 560 window at 150%, and their buttons stay visible with the body scrolling.
- The Synced badge no longer covers the Size column header.
- Folder, drive and file type icons, and the off switch, read clearly on the card in the light theme.
- The selected accent swatch and the selected tag filter have a visible ring in the light theme.
- A running job panel and a failure panel no longer overlap.
- The current folder crumb and the Settings button stay visible in a 900 by 560 window, with the sidebar open and many tabs.
- The View choice under Settings > Files and folders sets the view for every folder without a saved view, in every tab, and it is kept after a restart. It no longer saves a view for the current folder.
- Reopen Closed Tab puts the tab after the pinned tabs, and Unpin Tab no longer crashes.
- Batch Rename says "Select files from one folder." and does not open when the selected files are in different folders.
- A folder that fails to open no longer changes Back and Forward.
- Enter on a path in the command palette says when the folder does not exist, and reveals the file when the path is a file.
- The Copy and Move dialogs accept "~" and "~/folder".

## [0.0.15] - 2026-12-03

### Added
- The sidebar shows Home, Trash and the folders under Home (Desktop, Documents, Downloads, Pictures, Music, Movies, Videos and other favourites) on coloured tiles, and files in the grid show a sheet with a coloured band and the letters of their type, such as PDF or XLSX. Both read well in the light and dark theme. Pictures with a thumbnail still show the picture.
- A selection bar under the files shows how many items are selected and their size, with Cut, Copy, Delete and More buttons that act on the selected items, and a Paste button that pastes into the folder you are in. It sits below the list, so it never covers the last row, and you can turn it off in Settings under Look.
- A preview panel on the right shows the picture or preview, name, type, size, dimensions, dates and tags of the file under the cursor. Turn it on with the toolbar button or in Settings. With nothing under the cursor it shows the folder and its item count, with several selected items it shows their count, and it hides itself when the window is too narrow for it and the file lists.
- Settings are split into sections (Look, Files and folders, Deleting, Copy and move, Window, Editor and terminal, Updates) with a search field above them that lists matching settings from every section.
- A Row height setting under Look chooses Compact (24), Normal (30) or Roomy (38) rows for the list view in both panes and every tab. The change shows at once, Page Up and Page Down in the list follow it, and the choice is kept after a restart.
- A Theme row in Settings under Look chooses Light, Dark or System. Dark stays the default, and System follows the computer while Oryn runs.
- Set Modified Date (command palette and context menu) sets the modified date of the selected files and folders, typed as `2026-12-02 14:05:09`, `2026-12-02 14:05` or `2026-12-02` in local time, and Undo and Redo give each item its date back, unless it changed in the meantime.
- Files can be dragged out of the list, the grid and the columns view into other programs, such as the desktop, File Explorer, Finder, a browser or a chat. All selected items go along when you drag one of them, and the other program gets the real files. Items on the Shelf can be dragged out on Windows too.
- On Windows, files copied or cut in Oryn can be pasted in File Explorer, on the desktop and in an e-mail, and a cut in File Explorer now moves the files when you paste in Oryn. The paths still go to the clipboard as text.
- A middle click on a folder, the `..` row, a favourite, a folder bookmark or a drive opens it in a new tab beside the current one, and the current tab stays active. A middle click on a tab closes it, and the context menu and the command palette have Open in New Tab for the selected folders.
- Mapped network drives on Windows (such as Z:) now show in the sidebar and on Home, named like `photos (\\nas) (Z:)` with their size and free space, and can be ejected. A drive that does not answer does not hold up the list.

### Fixed
- Keyboard shortcuts work again after a click beside an open menu. Before, they did nothing until you clicked a file list. Reopen Closed Tab and Jump to Folder have their icons in the command palette.
- A move or copy no longer loses files in rare cases: a partly failed move to another disk keeps an Undo step for the files that moved, a file edited after its copy stays in the source, a link cannot replace the copy of a folder with a name that differs only in case, a copy to a temporary name on Windows leaves other programs' files alone, and Redo leaves a parked file that was edited.
- Extracting a ZIP with many files is faster. Each file gets its date when it is written, so it is no longer opened a second time.
- Renaming many files at once is faster. Each file goes straight to its new name, unless that is the old name of another file in the same rename.
- Moving a folder to a free name on the same disk is now instant, even when it holds many files. Undo of such a move no longer reads the whole folder. Undo and Redo of earlier steps keep working after a folder was moved to another disk, and still stop when another program replaced the folder.
- On a Mac, a copy of a folder to a new name on the same disk is made in one step when the disk can do it, which is much faster. A folder with more than 10,000 items, or with special items such as pipes, is copied the usual way, so it can still be paused and cancelled.
- On Windows, a copy of a local file is now done by Windows. The copy keeps the alternate data streams, such as the mark of a file downloaded from the web. Progress, pause, cancel and verify work as before.
- A move that copies (to another disk, into a folder that already has items, or to a server) now removes from the source only the files that arrived unchanged. A file added or edited during the copy, a pipe or socket, and a second item that lands on a name already taken in the same move stay in the source, and the result lists what stayed.
- Undo of a copy is refused when its original is gone or changed since the copy, and says the copy was kept. A failed Undo puts back the files it had set aside, or says where one is left, and Redo brings back the text or picture of a pasted file when Oryn kept it, or says so when the file is too large to keep or the history ran out of room for it.
- Items of one Copy, Move, New Folder with Selection or Trash restore no longer replace each other when they share a name, also when the names differ only in case. The later item gets a free numbered name instead of replacing the earlier one.
- Stage and Discard in Git act only on the file you pick, also when its name has brackets or a `*`, such as `[id].tsx`, so `i.tsx` or other `.txt` files are no longer touched, and a rename that Git shows as unstaged no longer closes the app.
- Files that a Paste has moved no longer count as cut, also when another program creates a new file with the same name right after the move.
- A file dragged inside Oryn in the Columns view lands in the folder under the pointer, and that folder is highlighted, as in the list and the grid.
- When Batch Rename stops halfway and a file stays under another name, Undo now gives this file its old name back.
- Batch Rename and Rename refuse names that Windows cannot store before anything is renamed: `COM¹` to `COM³` and `LPT¹` to `LPT³` (also with an extension or a space before the dot), a name that ends with a space, and on macOS and Linux a name with a NUL character. Names such as `COM10.txt`, names with tabs or backslashes on macOS and Linux, and a leading space stay valid.
- A cut keeps its place on the clipboard until all of its files have moved, so moving only one of them, which then leaves the list, or cancelling a move in the queue, no longer empties the clipboard, and a Paste while the same cut is still moving says that the files are already being moved instead of moving them twice. A folder that cannot be read for a moment no longer counts as a missing file, and a Windows file name with a broken character reaches other programs unchanged.
- Batch Rename and Rename can no longer replace a file that another program creates under a new name while they work. Every step now refuses a name that is taken, also while the names go back after an error, and the name of a file's own hard link is refused. A name that looks like the temporary name of Batch Rename works, and changing only the case of a name works next to a hard link of the file, also in a folder that can be written but not listed. A disk that cannot refuse a taken name by itself gets the check right before each rename, so a file created between the check and the rename can still be replaced there.
- On Windows, Escape after a drag that left the window now returns the pane to the folder where the drag began, with its history as it was, as it already did inside the window. A drop outside the window keeps the folder the drag opened.
- Quitting no longer stops a running copy or move without a word. Quit (Cmd+Q, Ctrl+Q), the window's close button and the system close button ask first how many jobs are not finished: Keep working (Enter or Escape) lets them finish, and Quit anyway cancels the running jobs, drops the waiting ones and quits once the running ones have stopped.
- Compress leaves out the system files that Mac and Windows add to folders (`.DS_Store`, `Thumbs.db` and the `._` files of Finder), and Extract skips the `__MACOSX` folder that a Mac zip carries, so Windows and Linux users no longer see them.
- One value in settings.json that Oryn cannot read reset every setting to its default, and the next change wrote the defaults over the file. Now only that setting falls back to its default and the others keep their values. A file that is not valid JSON opens with the defaults and is kept as settings.json.bad next to it, so the next save does not destroy it.
- Tab could leave Batch Rename, a tool, the palette or a dialog and move the focus to the file list behind it, so the next keys went to the wrong place. The focus now stays inside: after the last field Tab goes back to the first, Shift+Tab goes the other way, and a dialog with one field keeps the focus.
- Batch Rename can no longer overwrite a file. When one rename fails, every file gets its old name back, and when a new name was taken after the dialog opened, nothing is renamed and the dialog names the file in the way.
- The terminal panel stayed empty and ignored typing on Windows, because PowerShell waits for the terminal to answer a cursor position request before it shows a prompt. The terminal now answers those requests, so the prompt appears on Windows, and programs on macOS and Linux that ask for the cursor position get an answer too.
- Undo after Batch Rename gives every file its old name back in one step, and Redo gives the new names again, also when names swap or move up by one or only the case changes. The step is named "Batch Rename of 3 items" (or "1 item"), and when a file was changed or removed, or an old or new name is taken, Undo or Redo changes nothing and names the file in the way.
- Rename could overwrite a file whose name differed only in upper and lower case on a case-sensitive disk, and said that a name was taken when only its letter case changed for letters outside ASCII. A taken name now always says it already exists, both files stay as they are, and changing only the case of a name works for every alphabet, folder and link. A link whose target is gone can be renamed.
- The Sync browsing button in the title bar showed an empty square, and some commands had no icon: File History, Empty Folders and System Stats in the tools list, and Open With, Open in Editor, Set Editor, Add Bookmark, Paste as File, Eject and Flat View in menus and the command palette. They now show their icons on every system.
- Renaming a file selects only its name, so a new name no longer replaces the extension. The same holds for a pasted file and for a copy under a new name. Folder names and names such as `.env` stay fully selected.
- The rows of the sidebar were squeezed when they did not all fit in the window. They now keep their height and the sidebar scrolls.
- Long descriptions in Settings were cut off at the right edge. They now wrap to the next line.
- A context menu taller than the window cut off its last entries, so they could not be seen or clicked. A menu now stays inside the window, scrolls with the wheel and the arrow keys, and refits when the window gets smaller.
- Disk Space wrote "1 files" for a folder with one file. It now says "1 file".
- On Windows a long drive name hid the drive letter in the sidebar. The letter is now always visible and the name is cut before it.
- The first two rows of the grid view sat closer together than the rows below them. All rows now have the same spacing.
- The Short, Normal and Long delay choices sat below Check for updates. They now sit right under Open folders while dragging, are dimmed and cannot be changed while it is off, and a screen reader names them as a group.
- The context menu and the more menu showed the Mac shift symbol on Windows and Linux (⇧F5). They now read Shift+F5, Shift+Del and Shift+F7 there, and keep the symbol on macOS.
- Compress and Extract keep the modified date of files and folders: a zip made by Compress no longer dates every entry 1 January 1980, and extracting a zip, tar or tar.gz gives the files and folders the dates stored in the archive instead of the time of extraction.
- In a narrow pane the list view hid the file sizes, and the dates did not line up with their header. The columns now shrink together, long dates are shortened and the size always stays visible.
- On Windows the shortcuts on punctuation keys (Ctrl+, Ctrl+` Ctrl+\ Ctrl+= Ctrl+-) work with every keyboard layout, such as Ukrainian or Russian, and keep working when you switch layouts while Oryn is open.
- The list jumped back to the cursor each time the folder was read again, so a folder that another program writes to could not be read while it grew. A refresh no longer scrolls the list or the grid, a Shift selection goes on from its start, and the "Can't open this folder" error goes away once the folder comes back.
- When a file could not be moved to the Trash, the message showed internal error text with error numbers and the full path. It now says in plain words what happened and why, for example `Could not move report.txt to the Trash: the source is in use by another process.`
- Replacing a file no longer loses the old one. A copy is written next to the target and put in its place only when it is complete and verified, so a cancel, a read error, a full disk or a failed verify leaves the old file as it was and no part file behind. Copying a file onto itself through a link or a hard link is refused and the file does not change.
- In a narrow pane the Date modified header was cut off on the left and could lose its sort arrow. It now says "Date" when the full name does not fit, keeps the arrow visible, and every column header is cut at the end, never at the start.
- Deleting a name that ends with a space or a backslash removed a different file on macOS and Linux: the space and the backslash were cut off the path, so `report ` deleted `report`. Such names now delete only themselves. Permanently deleting an item that no longer exists now reports an error instead of success.
- A long error in a dialog, such as a rename that fails with a long name, ran over the buttons. The error now wraps onto more lines and the buttons move below it.
- Hidden files still showed when Show hidden files was off. An item with the Windows Hidden attribute or the macOS hidden flag now stays out of the list, Flat View, the column view and search, with everything inside a hidden folder. The folder you open is still listed. The setting description names the flag of each system.
- Rename refused names that macOS and Linux allow, such as `what?.txt`, `a: b.txt`, `CON` and `draft.`, while new file, new folder and Batch Rename accepted names that Windows cannot use. All four now follow the same rules for each system: on Windows a name with a reserved character, a control character, a reserved device name such as `NUL` or `COM1`, or a trailing dot is refused with the reason, and Batch Rename marks it as an invalid name and keeps its Rename button off. Renaming a file whose name ends with a backslash on macOS and Linux now renames that file and not another one without the backslash.
- The last row of Settings was cut off and could not be scrolled fully into view, and scrolled rows touched the title. Settings now scroll to the end, show lines below the title and above Done, and have a draggable scroll bar, and Page Up, Page Down, Home, End and the arrow keys scroll them.
- Select All, Invert, Select by Mask and Select by Extension marked files hidden by a text filter or a type chip, so Delete, Copy or Move could act on files you could not see. They now work only on the rows you can see, in the list, Flat View and the first column of columns view. A second Select All clears only the visible marks, and marks made before the filter stay.
- The status bar said "1 items" for a folder with one item, and a long message or a long path ran over the Terminal button. It now says "1 item", cuts long text short before the Terminal button, and keeps the button its size. After a failed job it says only how many items failed; the reasons stay in the list of failed items.
- Messages about copied, renamed and selected files say "1 item" and "2 items" instead of "1 item(s)".
- Delete, Move to Trash, Move, Copy, Rename and Batch Rename now name the program that has a file open when they fail on Windows, for example "report.docx is open in Microsoft Word." Oryn only looks for the program. It closes nothing and changes no file.
- A file dragged in from another program and dropped on a folder now lands in that folder, in the list, the grid and the columns view, and the folder lights up under the pointer. It also works on favourites, folder bookmarks and drives in the sidebar, and a file already in the folder is not copied onto itself.
- In columns view a narrow pane cut off the details panel (preview, kind, size, date) at its edge. The panel now shrinks to the width of the pane and its text stays inside, and a new folder column is scrolled into view when you select it.
- The mouse side buttons did nothing. Back and Forward now step through the history of the pane under the pointer, as the toolbar buttons do, and that pane becomes the active one. Over the sidebar, the toolbar or the path they act on the active pane.
- A copy or a move to another disk that is too small for the items no longer starts and fills the disk. The failed list says how much space is needed and how much is free, and Retry runs the copy anyway.
- With thousands of files selected, every frame took tens of milliseconds, so scrolling and typing lagged. A frame with all files selected now costs about the same as one with a single file selected, in the list, the grid and the columns view.
- A screen reader could not read the path above the panes or the folder title. Each part of the path and the title now has its text as its name.
- Compress keeps the permissions of your files, so a text file can no longer be run after Extract. When a file or folder cannot be read or has gone, Compress stops, names it and leaves no zip behind, instead of leaving it out. A backslash in a file name on macOS and Linux stays in the name.
- Tags now follow a file when you rename or move it, and when you rename or move a folder the tags of everything inside follow it. Batch Rename keeps each file's tags, also when two names swap, Undo and Redo bring them back with the file, a move that replaces a file or merges into a folder gives the tags to the files that landed, and an open Tags panel no longer brings back the old name.
- Oryn forgot the window size and position and always opened at 1440 x 900 in the middle of the screen. The window now reopens with the size and place it had when you closed it, and a maximized window opens maximized. When the saved place is on no connected display, the window opens in the middle of the main screen with its saved size, and it is never smaller than 900 x 560.
- Extract gives a TAR entry the exact date its extended header holds, with its fraction of a second, instead of the whole-second date of the old header. An entry without a date, such as a second copy of a file, leaves the time of extraction, and no longer takes the date of an earlier entry with the same path.
- Messages about a failed copy, move, rename, new folder or undo no longer show the system's error number, such as `(os error 2)`, in the failure list, the status bar, the dialogs and the folder error. The sentence the system gives stays as it is.
- Undo and Redo work after a Batch Rename that turns `e` and an accent into `é`, which Undo used to refuse as a name in the way, and Redo of a Set Modified Date on two names of one file no longer fails. A file that a failed Undo or Redo of a Batch Rename could not put back is found under its new name by the next try, and the list shows it at once.
- Paste on Windows moves files only when the cut on the clipboard is of the same files, so files that were only copied are no longer moved when another program cuts other files in between, and a file list in the old 8-bit form counts as no files instead of showing garbled names.
- A middle click on a row that disappeared at the same moment no longer closes Oryn.
- In columns view only folders are highlighted when files from another program are dragged over them. A drop on a file still lands in the folder of its column.
- When a change of case only cannot finish and cannot be taken back, the message names the file as it is now. Renaming a file to its own name leaves the disk alone.

## [0.0.14] - 2026-12-02

### Added
- Pinned tabs. Right-click a tab and choose Pin Tab (also in the command palette) to move it to the left, where it shows only the folder icon and a short name and has no close button. Close Tab, the new Close Other Tabs and the new Close Tabs to the Right skip pinned tabs, and Unpin Tab makes a tab normal again. Pinned tabs and their folders come back after a restart in the same order, on each side. A pinned folder that no longer exists opens the nearest parent that does, with a notice. A pinned tab can go to other folders, and Back to Pinned Folder returns to its home.
- Type to jump to a file. With the file list focused, typing letters moves the cursor to the first item whose name starts with them, and typing more letters narrows it ("re" finds readme.md before report.pdf). The match ignores case and accents, so "e" finds "élan.txt". Typing the same letter again moves to the next item that starts with it. When no name starts with the text, the first name that contains it is used, and when nothing matches the cursor stays and the text shows in red. The typed text shows in a small badge at the bottom of the pane and clears after about a second without typing, or when you press an arrow key, Escape or open another folder. Space keeps its Quick Look meaning until you start typing, and shortcuts with Ctrl, Cmd or Alt are not caught.
- Open folders by hovering while dragging. Hold a drag over a folder row, a grid tile or a path segment for about 0.7 seconds and that folder opens in the same pane, and the drag goes on, so you can keep going deeper and drop there. The folder pulses while it is about to open, and moving away before the delay cancels it. Escape cancels the drag and returns the pane to the folder where the opening started. After a drop the pane stays in the folder where the items landed. Settings has a switch, Open folders while dragging, and a delay of Short (0.4 s), Normal (0.7 s) or Long (1.2 s). Dropping a file on a folder or on the empty space of the pane it came from no longer crashes.
- Saved searches. The Search panel has a Save Search button that stores the search under a name: the folder, the name and text fields, the Match case, Regex and Hidden files switches, and the size and modified filters. Saved searches list in the sidebar under Searches. Clicking one opens the search panel with its fields filled in and runs it again, so the results are live. Right-click one to Rename it, Edit it (the panel opens filled in and does not run) or Remove it. Date filters stay relative: "7d" always means the last 7 days from the moment you run it. Saved searches are kept in `saved_searches.json` in the data folder and are there after a restart.
- New Folder with Selection. The context menu on a selection, the command palette and Ctrl+Alt+N (Cmd+Ctrl+N on macOS) create a folder in the current folder, move the selected items into it (or the item under the cursor when nothing is marked) and open Rename on the new folder. The name is "New Folder", or the shared start of the item names when it is at least three characters long (for example "IMG_2024" for IMG_2024_01.jpg and IMG_2024_02.jpg), and a taken name gets a number. One Undo moves the items back and removes the folder, and Redo does it again. It is refused inside archives and server folders, and two items with the same name (possible in Flat View) are refused.
- Make Link and Show Link Target. Make Link (command palette and context menu) creates a symbolic link to each selected item in the other pane's folder, or next to the item when both panes show the same folder. The name is "photo link.jpg" for a file and "Docs link" for a folder, and a taken name gets a number, such as "photo link (2).jpg". It can be undone and redone, and undo removes only the link. Links show a small arrow badge in the list, grid and column views, and a link whose target is gone shows dimmed with a red arrow. Properties shows where a link points, and Show Link Target moves the cursor to the target, even in another folder, or says that the target is gone. On Windows, when creating links is not allowed, Oryn says to turn on Developer Mode or run as administrator.
- Type filter chips above the file list: All, Folders, Images, Videos, Audio, Documents, Archives and Code. Click a chip to show only that type, click it again to turn it off, and turn on several at once. All clears them. The chips work with the text filter, sorting and Flat View, stay on while you browse, and the status bar reads "12 of 340 items" while one is on. Each file type is decided by its extension. Turn the row off with Show type filters in Settings.
- Copy Contents (context menu on a file, and the command palette) puts the content of the selected file on the clipboard: the text of a text file, or the picture of a PNG, JPEG, GIF, WebP or BMP file. With several text files selected, their texts are joined, each under a `==> name <==` header line. Text over 10 MB, binary files that are not images, several images, folders and files inside archives or on servers are refused with a message. A notice says what was copied, for example "Copied 120 lines" or "Copied image 1920×1080".
- Back and forward history lists. Right-click or press and hold (half a second) the Back or Forward button to list the folders in that direction, nearest first, up to 15, each with its folder name and its parent. Clicking a row, or Up, Down and Enter, jumps straight there and moves the history as if the button had been pressed that many times. Go Back To… and Go Forward To… in the command palette show the same lists. Folders that no longer exist are dimmed and cannot be chosen.
- Paste as File. When the clipboard holds text or an image and no files, Paste (Ctrl+V, Cmd+V on macOS) in a pane creates a file in the current folder: text becomes `Pasted text.txt` and an image becomes `Pasted image.png` (other image formats are converted to PNG). A taken name gets a number, such as `Pasted text (2).txt`, and nothing is ever overwritten. The new file gets the cursor and its name is open for editing. Paste as File in the command palette and in the context menu does the same on purpose, even after you copied files in Oryn. Files copied in Oryn or in another app still paste as files, and newer text or an image from another app wins over an older Oryn copy. Archives and server folders refuse as before.
- Trash view. The new Trash item in the sidebar, or Open Trash in the command palette, lists what is in the system Trash or Recycle Bin with its name, original folder, date deleted and size. Click, Ctrl+click (Cmd+click on macOS) and Shift+click select rows. Restore puts the selected items back where they came from and creates the folder again if it is gone. If a name is taken, a dialog asks for Replace, Keep Both or Skip. Delete Permanently and Empty Trash ask first and cannot be undone. It works with the Recycle Bin on Windows and the freedesktop trash on Linux. On macOS it lists `~/.Trash` and knows the original folder only for items Oryn moved there, so other items show "Original location unknown" and cannot be restored from Oryn; Oryn needs access to the Trash folder in System Settings, Privacy and Security.
- Flat View. It lists every file in the current folder and all its subfolders in one list, with a Folder column that shows where each file lives. Turn it on from the command palette, the more menu or the Flat View button in the title bar, and off the same way. Sorting, the filter, marks, copy, move, delete, rename and Quick View work as in the normal list, and sorting by name goes by the file name. The folders are read in the background and the rows appear as they come, with "Listing files…" in the status bar. Escape stops the walk. It skips hidden folders when hidden files are off, does not follow links and stops at 100,000 files with a note in the status bar. Leaving the folder or turning the view off returns to the normal list, and Column view gives way to the list while Flat View is on.
- Copy Path As. A "Copy Path As…" item in the context menu opens the command palette on the Copy Path commands, and each one is also a palette command: Name, Name Without Extension, Parent Folder, Quoted Path, Shell-Escaped Path, POSIX Path, Windows Path, File URL and Path Relative to the Other Pane. With several items selected, each path goes on its own line, and a notice says "Copied 3 paths". Quoting and escaping follow the platform shell (POSIX quoting on macOS and Linux, PowerShell quoting on Windows), and file URLs percent-encode spaces and non-ASCII characters. Copy Path still copies the full path.
- Reopen Closed Tab (Ctrl+Shift+T, Cmd+Shift+T on macOS, or the command palette) brings back the last closed tab in the same pane, at its old position, with its folder, back and forward history, view and cursor. It works several times in a row, newest first, for the last 20 closed tabs of each pane. A tab whose folder is gone reopens at the nearest parent that still exists. The list is saved in the data folder and is there after a restart.
- Eject for removable and network drives. A drive row in the sidebar shows an eject button, and right-clicking it offers Eject. Eject Drive in the command palette ejects the drive of the active folder. Eject flushes and unmounts the drive (macOS: diskutil, Linux: udisksctl unmount and power-off when available, else umount, Windows: safe removal, or disconnect for a network drive). Panes and tabs on the drive move to the home folder and the drive leaves the sidebar at once. If a copy or move uses the drive, Eject refuses and names the job. If the system refuses, for example because a file is open, its message is shown and the drive stays.
- Folder sizes in the list. Calculate Folder Sizes (command palette and the more menu) fills the Size column for every folder in the pane, a few at a time in the background, and each size appears as soon as it is known. A folder still being measured shows "…". Sorting by size uses the sizes, and the sizes are remembered by path and modified time, so going back to a folder shows them at once and a changed folder is measured again. Leaving the folder stops the walk. Measuring does not follow links or cross into another drive. A new setting, Measure folder sizes, does it every time a folder opens. List view only for now.
- Shelf, a panel that collects files and folders from any place for one copy or move. Show it with the Shelf button in the toolbar, Ctrl+Shift+E (Cmd+Shift+E on macOS) or the command palette. Add items with Add to Shelf in the context menu or the palette, or by dragging them onto the panel from a pane or from another app. Duplicates are ignored and an item that left the disk is marked Missing. Copy Here and Move Here send everything to the active pane's folder with the normal Copy or Move dialog and job (missing items are skipped), and a finished move takes its items off the Shelf. Each row has Reveal and Remove, Clear empties the Shelf, and a row can be dragged into a pane or out to another app. The Shelf is saved in the data folder and is there after a restart.
- Jump to Folder (Ctrl+J, Cmd+J on macOS, or the command palette) learns which folders you open and how often and how recently. Type part of a folder name and the box lists the best matches, ranked by how many times and how lately you visited them and by how well the name matches. Enter goes there in the active pane, and Up and Down move the selection. Each row has a button that forgets that folder, and Clear Folder History in the command palette forgets all of them. The Go to Folder box (Ctrl+L) also suggests these folders as you type, and Down then Enter picks one. Folders that no longer exist are skipped, folders on servers and in archives are never recorded, and the history keeps at most 1000 folders in the data folder.
- Copies, moves and deletes now queue per destination drive. Starting a job while another one runs no longer refuses: a second job to the same drive waits for the first, and jobs to different drives run side by side. The job bar lists the waiting jobs with the file or count and the destination, and each waiting job has Up, Down and Cancel. Dragging files into a pane while a job runs queues the transfer too.
- Cloud placeholders. Files that OneDrive, iCloud Drive or Dropbox keep only in the cloud show a cloud badge in the list, grid and column views, and files kept on the disk show a check. Oryn reads only the file attributes (the Windows recall and offline bits, the macOS dataless flag), so listing never starts a download. Thumbnails, Quick View and Checksums skip a placeholder and say "Not downloaded", and copying or moving one, with F5, F6 or a drop, first asks "Download 1.20 GB from the cloud?" with the total size of the placeholders. Linux has no placeholders, so nothing changes there.
- Home view with your recent work in one page: the files you opened or changed through Oryn, the folders you visited, your favourites and your drives with free space. Open it from the new Home item at the top of the sidebar or from the command palette. Enter or a click opens a row, and Reveal (or Ctrl+Enter, Cmd+Enter on macOS) shows the item in its folder. Up and Down move the selection and Clear recent empties the two recent lists. The last 200 items are kept in the data folder, items that no longer exist are skipped, and files from servers and archives are never listed. A new setting, Start on Home, opens Home when Oryn starts.
- Sync Browsing (command palette and a toolbar toggle) links the two panes. Entering a subfolder, going up, going back or forward in one pane does the same in the other, using the path relative to the folders each pane had when sync was turned on. If the matching folder is missing, the other pane stays put and shows "No matching folder here". Both panes show a Synced badge, and sync turns itself off when a pane leaves its shared folder.
- Interface scale in Settings: 80%, 90%, 100%, 110%, 125% or 150%. It resizes text, rows, icons and spacing at once and is saved. In grid view, Ctrl+= and Ctrl+- (Cmd on macOS), or Ctrl+wheel (Cmd+wheel), change the icon size from 32 to 256 px, and each folder remembers its size with its view. Space now opens Quick View on the item under the cursor and Space again closes it. Marking moved to Insert and Shift+Space.
- Pause and Resume on a running copy or move. A paused job opens no new file between files, and a single large file stops mid-way and holds only that file. The job bar shows the current file, bytes done, speed and time left. Files that fail no longer stop the rest of a folder: they are listed when the job ends, with Retry (only those files, into the same place) and Skip. A new setting, Verify after copy, compares a SHA-256 checksum of each copied file with its source and reports any mismatch, and a move never deletes a source that failed the check. Verify covers local copies and moves only, not server transfers.
- Each folder remembers its view (list, grid or columns) and its sort column and direction. Changing the view or sort in a pane applies to that pane's folder, and opening the folder again, in either pane or after a restart, brings the choice back. Folders with no saved choice use the default view and Name ascending. Reset View for This Folder in the command palette forgets the choice. The 500 most recently used folders are kept.
- Instant search as you type: Ctrl+F (Cmd+F on macOS) still filters the folder, and now also lists matches from the whole folder tree in a dropdown under the search box, with the path relative to the folder. The names are indexed in the background and kept fresh by the file watcher, so typing never walks the disk. Results rank exact name, then prefix, then substring, and folders you open often rank higher. Up and Down move the highlight, Enter opens the item in its folder, and Esc closes the box. `ext:png`, `type:folder`, `type:file`, `size:>10MB` and `modified:7d` filters work, and a leading `'` means an exact name. Hidden and ignored folders (`.git`, `node_modules`) are skipped unless Show Hidden is on.
- The copy and move conflict dialog shows the existing and the incoming file side by side with size, modified date, a text or image preview, and marks on the newer and the larger one. It adds Replace if newer, which replaces only targets that are older (folders merge file by file, and the same rule works for server uploads), and Compare, which shows the diff of a single clash inside the dialog. For several clashes it lists them with sizes and dates, and your choice applies to all of them.
- Grid view draws image thumbnails from a small disk cache, decoded in the background at the size shown. Thumbnails appear as they are ready, a folder opened again shows them at once, and a changed image gets a fresh thumbnail. The cache holds up to 64 MB and drops the least recently used entries.
- Undo and redo for file operations. Ctrl+Z (Cmd+Z on macOS) undoes the last rename, move, copy, new folder or new file, or move to Trash, as one step, and Ctrl+Shift+Z (Cmd+Shift+Z) redoes it. Undo stops and says what is in the way when a file changed or a name is taken, and never overwrites. Undo of a move to Trash works on Windows and Linux. On macOS a move to Trash is not recorded, so it never blocks undo of older steps. If one step of an undo or redo fails, the steps already done are put back.
- An SFTP server can open in a normal pane: "Open in Pane" in the SFTP tool browses its folders, and F5 copies files and folders from it to the other pane. F5, F6 and Paste (Cmd+V) copy and move files and folders into a server folder, and F6 moves them out of it. Renaming, deleting or creating items in a server folder is refused for now.
- Bookmarks in the sidebar. Press Ctrl+Shift+B (Cmd+Shift+B on macOS), or choose Add Bookmark…, to save the folder and the file or folder under the cursor under a name. Click a bookmark to open it, and rename or remove it from its row.
- Custom tags: the Tags tool lets you add a tag with one of twelve colours, rename a tag, change its colour and delete it (after a confirm that says how many items lose it). Tags show in the sidebar in the order you set.
- The sidebar lists mounted drives and volumes with their free space, and each one opens its folder.
- Open With… in the context menu and command palette opens the selected file in another app, and remembers recent apps. Open in Editor (F4) opens it in the editor set under Settings, or in the system text editor when none is set.
- Search filters by size (for example `>10 MB`, `<500 kB` or `1 MB..5 MB`) and by modified date (for example `>2026-11-01`, `2026-11-01..2026-11-30` or `7d`). A size or date filter alone starts a search.
- Copy and move conflicts offer Keep both, which adds a number to the new name ("name (2).txt"), and Rename…, which lets you type a new name for a single clashing item. Replace and Keep existing work as before, and Enter still picks Replace.
- Quick View shows Markdown files either rendered or as source text. Use the Source tab or press R to switch.
- Quick View edits text, code and Markdown files. Press E or click Edit, then save with Ctrl+S (Cmd+S on macOS) or Save. Closing with unsaved changes asks before it discards them.
- Mark several items from the keyboard: Shift with Up, Down, Page Up, Page Down, Home or End marks a range, and Shift+Left or Shift+Right do the same in grid view.
- Shift+click marks a range and Cmd+click (Ctrl+click on Windows and Linux) adds or removes a single item, in list, grid and column view. A plain click clears the marks.
- System Stats panel (Ctrl+Shift+Y, or System Stats in the command palette) shows CPU with a bar per core, memory, swap, each volume and uptime, refreshed every second.
- File History shows the Git history, blame and diff against HEAD of one file. Open it from the context menu (Git History…) or with Ctrl+Shift+L (Cmd+Shift+L on macOS).

### Fixed
- Duplicates skips `.git` and other version control folders (`.hg`, `.svn`, `.bzr`, `.jj`, `_darcs`), so their object files no longer flood the results.
- Files and folders inside zip and tar archives show their modified date instead of "—".
- Copying a folder out of an archive (F5, or Cmd+C then Cmd+V) copies everything inside it. "Keep existing" keeps files that are already in the destination and copies the rest.
- Column view shows marked items, and Space, Cmd+A, invert, select by mask and select by extension work on the focused column, so copy, move, delete and drag act on everything marked there.

### Changed
- Opening a folder no longer freezes the window. The listing loads in the background and the old one stays on screen until the new one is ready; "Loading…" shows only when it takes longer than 150 ms. A folder that fails or takes longer than 20 s shows its error in the pane. Going to another folder while one loads drops the slower result.

## [0.0.13] - 2026-11-24

### Fixed
- Windows: the buttons in the top bar (Settings, tabs, new tab, dual pane, terminal, remote, update, sidebar, minimise, maximise and close) respond to clicks again. Windows treated the whole bar as the window's drag handle and swallowed the clicks.
- Settings fit smaller windows: the panel scrolls instead of running off the bottom of the screen, so Done and the lower switches stay reachable.
- Linux: the window can be moved by dragging the top bar, maximised by double-clicking it, and resized from its edges, and the minimise, maximise and close buttons work.
- Windows: Oryn opens in your user folder when started from the Start menu instead of the folder it was launched from.

## [0.0.12] - 2026-11-24

### Added
- Oryn updates itself. Click Update in the header and choose Update and restart: Oryn downloads the build for your system, checks it against the release's SHA-256 checksums, puts it in place and restarts. On macOS it replaces the whole Oryn.app after checking its code signature. The .deb and other package-manager installs open the release page instead.

## [0.0.11] - 2026-11-23

### Added
- Quick View plays audio (mp3, flac, wav, ogg, m4a) with play/pause, a seek bar, the elapsed time and length, and the title, artist and album. Enter plays or pauses, and Shift+Left or Shift+Right skips 5 seconds.
- Quick View shows video details (length, resolution, codecs) and a preview frame. Play or Enter opens the video in the default player.
- A Folders on top setting: Always, Except by date, or Never.

### Changed
- Updated dirs to 7, ureq to 3, zip to 9, base64 to 0.23, codecov-action to 7 and upload-artifact to 7.
- The Linux .deb now depends on libasound2 for audio.

### Security
- Fixed the open zip advisories: a header mismatch ("zip cloaking"), a symlink escape during extraction, denial of service from symlink targets and ZIP64 sizes, and an AES authentication bypass.

## [0.0.10] - 2026-11-23

### Fixed
- Oryn for macOS no longer quits at launch with "Library not loaded: libssl". OpenSSL is now built into the app.
- The macOS app and `.dmg` are signed with a Developer ID and notarized, so Gatekeeper opens them without a warning.

### Security
- Every GitHub Action in the workflows is pinned to a commit SHA.

## [0.0.9] - 2026-11-23

### Added
- Add any folder to Favourites with the + next to FAVORITES, the context menu, the More menu or Ctrl+D. Remove one with the × that appears on hover. Favourites are saved.
- Saved SFTP servers are listed in the sidebar and connect from there.
- Enter and double-click open files in their default app. A `.zip` or `.tar` archive opens like a folder; files inside can be previewed, opened and copied out.
- Git status letters and tag colours next to each file in the list.
- The More menu (…) in the toolbar: view, sort, hidden files, new file and folder, favourites, terminal, properties, disk space, duplicates, swap panes and go to folder.
- Properties (Alt+Enter or Ctrl+I) with location, kind, size, date and permissions. Folder sizes are counted in the background.
- Cut, Copy and Paste (Ctrl+X, Ctrl+C, Ctrl+V), Swap Panes (Ctrl+U), Open in Terminal, Show Hidden Files (Ctrl+H, Cmd+Shift+. on macOS) and Go to Folder (Ctrl+L, or the pencil in the path bar).
- Sidebar sections collapse when you click their titles, and stay that way.
- Oryn reopens the folders you had open last time.
- UI tests that click through favourites, opening files, archives, the toolbar, the sidebar and the new commands.

### Changed
- Names sort naturally, so file2 comes before file10.
- The search box shows a clear button instead of an unused filter icon.
- Clicking a sidebar tag tags the marked files, then lists everything with that tag.

### Fixed
- The + buttons, section arrows, More button and path pencil did nothing.
- A failed Git commit no longer clears the commit message.

## [0.0.8] - 2026-11-23

Oryn is now a native Rust app. The Tauri, TypeScript and Vite app is gone, and so is the WebView: the whole interface is drawn on the GPU with GPUI Kit, using the same layout, colours and icons as before.

### Added
- Dual panes with tabs, list, grid (with image thumbnails) and column views, a sidebar with favourites, drives, SFTP servers and colour tags, and a command palette that also jumps to typed paths.
- Copy, move, duplicate, rename, batch rename, new file and folder, Trash and permanent delete, drag and drop, and a conflict prompt before anything is overwritten. Long operations run in the background with progress and Cancel.
- Compress to ZIP and Extract Here for `.zip`, `.tar` and `.tar.gz` archives.
- Folders refresh on their own when files change on disk.
- Quick View for code (highlighted), Markdown, images, text, office documents, audio, video and PDF, plus a hex view.
- Power tools: search, find and replace, Git (stage, commit, diff, branches, pull, push), folder compare and sync, duplicates, checksums, disk space, tags and SFTP.
- A terminal drawer that follows the active pane.
- Settings for accent colour, view, hidden files, delete confirmation, Trash, dual pane, sidebar and update checks.
- An update check on start that shows an Update button in the header when a newer release is out.

### Changed
- Installers: a `.dmg` for Apple silicon Macs, an NSIS installer and a portable `.exe` for Windows, and a `.deb` and `.tar.gz` for Linux. Each platform's SHA-256 sums are attached to the release.
- Settings and tags are stored in the Oryn data folder. Settings from 0.0.7 and earlier are not carried over.
- Apps from 0.0.7 and earlier do not update themselves to this release. Install it from the release page.

### Removed
- The Tauri backend, the TypeScript and Vite frontend, Node.js tooling and the Playwright suite.

---

## [0.0.6] - 2026-09-24

### 🚀 Performance & Backend
- **APFS Clonefile Support:** Integrated instant hardware Copy-on-Write zero-byte file cloning on macOS APFS (`libc::clonefile`), speeding up transfers up to 6.1x.
- **Cross-Platform Buffered Fallback:** Extracted `copy_file_buffered` for Windows, Linux, and non-APFS partitions with full integrity checks and 256 KB streaming buffers.
- **IPC Event Throttling:** Throttled file transfer progress events to 60ms intervals (max ~16 events/sec), eliminating webview message queue saturation and UI freezes during large transfers.
- **Directory Sorting Optimization:** Replaced quadratic string comparisons in `fs_listing` with `sort_by_cached_key`, cutting ~120,000 heap allocations and improving 10k-file sort latency by 1.54x.
- **Miller Columns Batch DOM Rendering:** Replaced incremental `appendChild` DOM manipulation with atomic `container.replaceChildren(...builtNodes)` to eliminate layout thrashing.

### ✨ Features & Improvements
- **Grid View & Lazy Thumbnails:** Introduced `ThumbnailCache` with asynchronous lazy loading, in-memory LRU caching, and smooth fallback to SVG icons for media files in Grid and List modes.
- **SFTP / Remote Connections:** Enabled SFTP by default (`enableSftp: true`) with full UI integration in the sidebar, header toolbar, and polished modal styling for SSH/SFTP profile management.
- **Enhanced Terminal Drawer:** Added ANSI color parsing (`ansiToHtml`) for CLI tools, real-time working directory synchronization with the active file pane, and command history shortcuts.
- **Automated E2E Playwright Suite:** Built headless Chromium E2E test runner (`scripts/e2e_playwright_runner.py`) testing Dual Pane, Grid View, Miller Columns, SFTP Dialog, Terminal Drawer, and Preferences with verified screenshots.

### 🤖 CI / CD & DevOps
- **GitHub Actions Playwright CI:** Integrated automated Playwright Chromium E2E testing into `.github/workflows/ci.yml` on Ubuntu runners with screenshot artifact uploading.
- **Privacy & Hygiene:** Purged all local personal paths and internal state from repository test scripts and test fixtures.
