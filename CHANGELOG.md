# Changelog

## 0.7.0: safer downloads

**Fixed**
- **A download could finish with blank gaps in it.** It happened when one that had started with several connections went on with a single one, for example after switching to a mirror that allows only one. Osmium now fills in what is missing.
- **Power cuts and crashes** no longer leave damaged files. Resuming only counts what is really on the disk. Settings and the download list keep a good copy, so a cut can't reset them.
- **"When done" waits for the work to be done.** Pausing by hand no longer shuts the PC down, and downloads that are about to try again count as unfinished.
- Pausing a download that is waiting to try again now really pauses it.
- FTP downloads that drop halfway go on instead of counting as finished.
- Unpacking never writes into a folder that already has files in it. It makes "name (2)" instead.
- Updates are checked against GitHub's fingerprint before they install, and wait for downloads that started in the meantime.

**Tidier**
- Finished downloads take one line.
- The bar at the bottom shows only what is going on, and each status appears once.

## 0.6.3

- Fixed: Osmium could freeze when adding links with “skip links downloaded before” ticked.
- Fixed: the package name no longer appears for the same file from two sites (that's a mirror, not a package).
- Paste in the add window only adds links that aren't there yet, and tells you when the clipboard has none.
- The download button stays visible (greyed out) when there are no links.
- Neutral example links in the add box.

## 0.6.2

- **Updates:** "check for updates now" now installs the new version by itself too (when nothing is downloading), as the banner says. Before, it only showed the banner.

## 0.6.1

- **Wording:** the background glow setting describes your own accent colours, not just gold and blue.
- **Tidy-up:** small internal clean-ups. This is also the first release delivered through automatic updates.

## 0.6.0: installers, Linux, history

**Install and update**
- **Windows installer:** Osmium-Setup-x64.exe installs for your user (no admin prompt), with a Start menu entry, an optional desktop shortcut, an option to start with Windows, and a proper uninstaller. The uninstaller removes Osmium's Explorer menu and link handlers, and asks before deleting your settings.
- **Linux:** a new AppImage build, with yt-dlp, ffmpeg and 7-Zip included.
- **Automatic updates:** Osmium checks every few hours and installs new versions by itself when nothing is downloading, then restarts. Turn it off in settings → auto-update.

**New**
- **Welcome setup:** three quick screens on first start for look, download folder and a few choices.
- **History and stats** (toolbar → history, or Ctrl+H): totals for today, the week and all time, a 14-day chart, your fastest sites, and a searchable list with "show" and "download again".
- **Downloaded before?** The add window warns about links you've already downloaded, and skips them unless you say otherwise.
- **Mirrors:** paste the same file from several hosts and Osmium keeps one download per file. If a host fails, it switches to the next.
- **Slow mode by weekday:** pick which days the schedule applies.
- **Export and import settings** from the settings window. Your VirusTotal key is left out of exports.
- **Seven looks:** osmium, midnight, terminal, ember, mono, paper and sepia.
- **Sponsor card** in the sidebar, filled from ads/ads.json in this repository, so it can change without an update. With nothing in it, the card asks people to star the project.
- **Website** with download buttons: hxypa.github.io/osmium.

**Changed**
- **The browser extension is gone.** Hosts that need a person use the built-in solver window instead.
- **Neutral wording:** no more text aimed at game repacks. Multi-part downloads, checksum lists and unpacking work as before, for any download.
- **Alignment:** sidebar boxes share the same margins and never clip their titles. Row columns line up. The toolbar keeps search and "when done" on the right, with shorter labels and icon buttons for pause all and resume all. History columns line up too.
- **Osmium** is capitalised properly in Title Case and Sentence case.

## 0.5.1

- **File associations:** turning off "open links" no longer leaves .torrent files pointing at a missing handler, and never removes a magnet handler that belongs to another app.

## 0.5.0: polish

**Look**
- **Your own black and white:** pick the background and text colours for dark and light mode. Every other shade is worked out from those two.
- **Accents:** a little stronger, still quiet.
- **Light mode:** text no longer fades into the background, and slider tracks and checkboxes are visible.
- **Corners:** the setting now changes every button, box, card, window and the app's own window corners, from square to very round.
- **Title Case** is the default text style. Names keep their own spelling (API, VirusTotal, YouTube, yt-dlp, HTTP), and download names are never changed.
- **Sentence case** only capitalises after a full stop.
- **Section titles** in settings sit in proper tabs with room around the words.
- **Buttons and text boxes** have more padding, and every settings box uses the same label column, so everything lines up.
- **Pointing hand** over every window's × button.
- **Sidebar:** the "osmium by hxypa" block is gone. The credit lives in the title bar and status bar.

**Settings**
- **Save prompt:** closing with unsaved changes asks: save, discard or keep editing. A gold "● unsaved changes" note shows while you edit.
- **Tooltips:** point at any setting's name for a plain-English explanation.

**Downloads**
- **Folders remembered:** "add links" starts in the folder you used last, and **recent ▾** lists your last six.

## 0.4.1

- **Text style:** settings → look → text style switches Osmium's own words between lowercase (the default), Title Case and Sentence case. Download names, file names, links and site names are never changed.

## 0.4.0: osmium by hxypa

**Captchas, the easy way.** Hosts that want a person (datanodes, Gofile, captcha pages) no longer just fail:
- **solve it here** opens the page in a small Osmium window. Tick the box, press the site's download button, and the download carries on in the same row, with the cookies and browser identity the host accepted.
- **solve N waiting** in the toolbar walks you through every waiting link in one window, moving to the next by itself.
- Ad pop-ups and new tabs are blocked; the host's own next page is still followed.
- Your "you're human" passes are remembered between files, so hosts ask less often.

**Removing downloads.**
- Drag across rows to select a batch, or use Ctrl/Shift-click and Ctrl+A. A bar appears with remove, resume, pause and clear.
- Press Delete to remove the selection. The remove box now has two buttons: **remove from list** (Enter) or **delete files too**.
- Deleted files go to the **Recycle Bin**, so a wrong click can be undone.
- **clear ▾** removes all finished or all failed downloads.

**Unpacking.**
- Single .zip/.rar/.7z downloads are unpacked too, into a folder named after them.
- After a good unpack, Osmium asks whether to delete the archive files and shows how much space that frees. Choose "always do this" or set it in settings.

**Look.**
- Faint dull-gold and dusty-blue accents: a background glow, progress bars, the speed graph, selections and a few buttons on hover.
- Light mode is see-through now; dark mode is slightly more so.
- Every control reacts on hover, including window close buttons.
- A full **look** section in settings: accent strength and colours, background glow, hover accents, font (or any font file), text size and corner roundness. Changes preview live, and cancel undoes them.

**Plain words.**
- The status bar says what things are: "extension: ready", "videos: ready", "virustotal: off", "speed: no limit".
- Tooltips on every toolbar button, list, status item and setting.
- The question-mark icon is centred, and the search box is aligned.

**Osmium by hxypa.** The name is in the logo, title bar, sidebar, status bar, tray, settings, solver window, browser extension and the .exe's details. The MIT license now asks every copy to keep the credit.

## 0.3.2

- **Updates for older installs:** settings saved by earlier versions left the update source blank, so those copies never updated. A blank source now means the official one.
- **filekeeper.net:** supported, using the same "free download" steps as send.cm and similar hosts.

## 0.3.1: tested on a real PC

Fixes from testing every feature live on Windows.

- **SourceForge:** downloads work again. SourceForge turns away apps that pretend to be a browser, so Osmium now uses its own name by default and switches to a browser's name only for sites that ask for one. This also fixes buzzheavier.
- **Extension downloads:** files sent from the browser now carry the browser's own name along with its cookies, so sites that checked your browser accept them.
- **Google Drive folders:** Google Docs, Sheets, Slides and Drawings inside a folder are now exported as .docx, .xlsx, .pptx and .png instead of failing. Single Docs, Sheets and Slides links work too.
- **Server not answering:** the row now says "reconnecting…" while Osmium retries, and the final error explains that the server may be down or blocked on your network, instead of showing raw network text.

## 0.3.0: hosts, everywhere

**File hosts.** Built-in resolvers for:
- **MEGA:** files and folders, decrypted as they download.
- **Gofile:** files and folders, including sub-folders. Gofile now blocks download apps, so these open in your browser and the extension brings the file back.
- **Mediafire:** files and folders.
- **Google Drive:** files, the big-file "can't scan for viruses" step, and folders.
- **pixeldrain:** files and lists.
- **Single-file hosts:** Dropbox, OneDrive and SharePoint, KrakenFiles, 1fichier, datanodes, WeTransfer, SourceForge, fuckingfast, buzzheavier.
- **"Free download" hosts:** send.cm, uploadrar, usersdrive, hexload and others that use the same page style. Countdowns are waited out, and captchas are explained.
- **itch.io:** free and pay-what-you-want games. The file for your OS is picked automatically. Paid games get a clear "buy it first" message.

**Handling.**
- **Unknown sites:** Osmium tries the page's redirect, its free-download form, or the one download link it can find.
- **Folder links:** every file becomes its own download, grouped in one package named after the folder.
- **Updatable host rules:** `hosts.json` holds small recipes that fix or add a site without a new build. They can also update themselves from a URL.
- **Per-site connection limits:** free hosts aren't overloaded.
- **Plain-English errors:** paid, password-protected, captcha, quota and removed files are explained, and these aren't pointlessly retried.

**Torrents.**
- Choose files before downloading, with all, none and skip-optional buttons. Padding files are hidden.
- Seeding stops at a ratio you choose.
- Magnet metadata is saved, so restarts don't wait for peers again.

**Windows.**
- "Scan with Osmium" in Explorer's right-click menu.
- Magnet links and .torrent files open in Osmium.
- Download progress shows in the taskbar title.
- Command-line output works in a terminal.

**Updates and portability.**
- One-click self-update from GitHub releases: the app downloads the new version, swaps itself and restarts.
- yt-dlp updates itself weekly.
- Portable mode: put an empty `portable.txt` next to the exe.

**Repacks.** Several separate archives in one package are each extracted to their own folder.

**Browser extension.**
- Recognizes all the new hosts on a page.
- Warns on copycat FitGirl and DODI sites.
- New monochrome look.

**Look and feel.**
- Smooth rounded window corners on Windows 11 (clipped to a rounded shape on Windows 10), with no square blur showing behind them.
- The maximize button turns into a restore icon when the window is maximized.
- Every clickable thing has a hover state: cards light up, and text buttons underline and show a hand cursor.

**VirusTotal without a key.** Every file in a safety report has a "check on virustotal ↗" link. The Guide also has a step-by-step VirusTotal tab.

**Fixes.**
- itch.io: the file request now matches the live site exactly (pay-what-you-want games failed with "invalid key").
- Gofile now blocks download apps with an obfuscated token; Osmium says so plainly and offers "open in browser".
- Downloads that need a human (captcha, app blocking) get an "open in browser ↗" button; the extension brings the file back.
- fuckingfast changed its download button; Osmium now uses the new method, keeping the old one as a fallback.
- Unrelated links pasted together were being grouped into one folder.
- The restart after an update quit straight away.
- Paid itch.io games were being retried.

## 0.2.0: Osmium
The app was renamed from Flux to Osmium and redesigned.

**Look**
- Monochrome theme with red for errors and green for success.
- Frameless, translucent window, with frosted glass on Windows 10/11 and an opacity slider.
- Consolas everywhere.
- Painted sun/moon toggle for light and dark mode.
- Logo family: an element-76 tile in the title bar, a small tile with spaced letters on the empty screen, a `[os]` prompt in the guide, ruled caps in settings, `//` window titles, and a blinking cursor while scanning.
- Visualizers: a throughput spectrum in the title bar, a per-download speed sparkline, a live connection map, and a scanning animation.
- Painted icons throughout, and a matching app and extension icon.

**Safety scanner (new)**
- Local inspection: file type, disguised programs, installer type, digital signature, packers, red-flag strings and ZIP contents.
- Repack integrity: every file is checked against the repacker's MD5 list.
- VirusTotal: optional hash lookup, plus optional upload of unknown files. Crack and hacktool labels are told apart from real malware labels.
- Plain-English verdicts and reports. Scans run automatically after downloads, and you can scan any file or folder yourself.
- "Run setup.exe" is blocked when a package fails the check.

**Repacks**
- Batches sent from the browser extension get an automatic package name.
- Auto-extract with 7-Zip after a package finishes. Deleting the archive parts afterwards is optional.
- A "next steps" card appears when a package is complete.
- A torrent with the same name as a package can no longer end up in the package's folder.

**Control**
- Per-download speed limit (right-click a download).
- Turtle mode: a second, slower limit with a daily schedule.
- Queue order: move a download to the top or bottom.
- When done: open folder, hide to tray, quit, sleep or shut down.
- Auto-retry with growing delays.
- Disk-space check before each download.

**System**
- Tray icon with a quick menu and live speed tooltip.
- Close or minimize to tray.
- Start with Windows.
- Desktop notifications.
- The window remembers its size.
- `--minimized`, `--scan` and `--scan-gui` command-line options.

**Ease of use**
- Built-in guide (start, repacks, torrents, videos, safety, help).
- Error messages are now plain English.
- Keyboard shortcuts.
- Double-click a finished file to open it.

**Fixes**
- The row right-click area was swallowing clicks on the row's buttons.
- Opening a manual scan report froze the app.
- Multi-file torrents now get their own folder.
- Setup files inside an extracted sub-folder are now detected.

## 0.1.0: Flux
- Multi-connection HTTP with resume, FTP, torrents and magnets, yt-dlp media, packages, browser extension, clipboard watching, and a GitHub Windows build.
