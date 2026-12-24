<div align="center">

<img src="assets/icon.png" width="84" alt="Osmium">

# Osmium

**One quiet app for every download.** Windows and Linux.<br>
Files, file hosts, torrents and videos, each checked for malware when it lands.

by **[hxypa](https://github.com/hxypa)**

[**Windows installer**](https://github.com/hxypa/osmium/releases/latest/download/Osmium-Setup-x64.exe) · [**Linux AppImage**](https://github.com/hxypa/osmium/releases/latest/download/Osmium-linux-x86_64.AppImage) · [Website](https://hxypa.github.io/osmium/) · [Changelog](CHANGELOG.md)

<br>

<img src="assets/screenshot.png" width="860" alt="Osmium in dark mode">

</div>

<br>

## What it does

|  |  |
|---|---|
| **Fast downloads** | Up to 32 connections per file, with resume after pauses, crashes and reboots. |
| **File hosts** | MEGA, Google Drive, MediaFire, Gofile, Dropbox, OneDrive, pixeldrain, buzzheavier, datanodes, KrakenFiles, 1fichier, SourceForge, itch.io and more. Folder links become one tidy package. |
| **Mirrors** | Paste the same file from several hosts. If one fails, Osmium switches to the next by itself. |
| **Captchas** | Hosts that want a person open in a small solver window. Tick the box, press download, and the file comes back to Osmium. |
| **Torrents** | Magnets and .torrent files, with a file picker and a seeding limit. |
| **Videos and music** | YouTube and 1000+ sites, from 4K down to MP3. |
| **Safety check** | Every finished file gets a plain verdict: safe, looks ok, caution or danger. Add a free VirusTotal key for 70+ antivirus engines. |
| **Unpacking** | .zip, .rar and .7z downloads unpack themselves, then Osmium offers to delete the archives to free up space. |
| **History and stats** | Everything you've downloaded, daily totals, your fastest sites, and a warning before you download something twice. |
| **Your look** | Seven ready-made looks, your own colours, font, text size, corners and text style. |
| **Updates itself** | New versions install by themselves when nothing is downloading. |

## Get started

**Windows:** download [Osmium-Setup-x64.exe](https://github.com/hxypa/osmium/releases/latest/download/Osmium-Setup-x64.exe) and run it. It installs for your user only (no admin prompt), adds a Start menu entry, and comes with an uninstaller. Prefer no installer? Use the portable zip from [Releases](https://github.com/hxypa/osmium/releases/latest).

**Linux:** download [Osmium-linux-x86_64.AppImage](https://github.com/hxypa/osmium/releases/latest/download/Osmium-linux-x86_64.AppImage), make it executable (`chmod +x`), and open it.

A short welcome lets you pick a look and a download folder. Then press **+ add links**, or just copy a link: Osmium notices. Updates install themselves after that.

## Shortcuts

| Keys | Action |
|---|---|
| Ctrl+V | Paste links |
| Ctrl+N | Add links |
| Ctrl+F | Search |
| Ctrl+A, drag across rows | Select downloads |
| Ctrl+H | History and stats |
| Delete | Remove the selected downloads |
| Ctrl+, | Settings |
| Ctrl+Shift+P / R | Pause all / resume all |
| F1 | Guide |

## Build it yourself

Install Rust from [rustup.rs](https://rustup.rs), then run `cargo build --release` (on Windows, `build-windows.bat`). Every push to this repository is also built on GitHub, and a new version number publishes a release with the Windows installer and the Linux AppImage.

<br>

<div align="center">

MIT License · © 2026 hxypa · Every copy keeps the "by hxypa" credit.<br>
Only download what you have the right to download.

</div>
