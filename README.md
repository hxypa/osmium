<div align="center">

<img src="assets/icon.png" width="84" alt="Osmium">

# osmium

**One quiet Windows app for every download.**<br>
Files, file hosts, torrents and videos, each checked for malware when it lands.

by **[hxypa](https://github.com/hxypa)**

[**Download for Windows**](https://github.com/hxypa/osmium/releases/latest) · [Changelog](CHANGELOG.md) · [License](LICENSE)

<br>

<img src="assets/screenshot.png" width="860" alt="Osmium in dark mode">

</div>

<br>

## What it does

|  |  |
|---|---|
| **Fast downloads** | Up to 32 connections per file, with resume after pauses, crashes and reboots. |
| **File hosts** | MEGA, Google Drive, MediaFire, Gofile, Dropbox, OneDrive, pixeldrain, fuckingfast, buzzheavier, datanodes, KrakenFiles, 1fichier, SourceForge, itch.io and more. Folder links become one tidy package. |
| **Captchas** | Hosts that want a person open in a small solver window. Tick the box, press download, and the file comes back to Osmium. |
| **Torrents** | Magnets and .torrent files, with a file picker and a seeding limit. |
| **Videos and music** | YouTube and 1000+ sites, from 4K down to MP3. |
| **Safety check** | Every finished file gets a plain verdict: safe, looks ok, caution or danger. Add a free VirusTotal key for 70+ antivirus engines. |
| **Unpacking** | .zip, .rar and .7z downloads unpack themselves, then Osmium offers to delete the archives to free up space. |
| **Your look** | Dark or light, see-through glass, accent colours, your own base colours, font, text size, corners and text style. |

## Get started

1. Download **Osmium-windows-x64.zip** from [Releases](https://github.com/hxypa/osmium/releases/latest) and unzip it anywhere.
2. Run **Osmium.exe**.
3. Press **+ add links**, or just copy a link. Osmium notices.

Osmium updates itself. Press **check for updates now** in settings, or wait for the banner.

**Browser extension (optional).** Open `chrome://extensions` or `edge://extensions`, turn on Developer mode, press **Load unpacked** and pick the `browser-extension` folder. Browser downloads, video pages and file-host links then go straight to Osmium.

## Shortcuts

| Keys | Action |
|---|---|
| Ctrl+V | Paste links |
| Ctrl+N | Add links |
| Ctrl+F | Search |
| Ctrl+A, drag across rows | Select downloads |
| Delete | Remove the selected downloads |
| Ctrl+, | Settings |
| Ctrl+Shift+P / R | Pause all / resume all |
| F1 | Guide |

## Build it yourself

Install Rust from [rustup.rs](https://rustup.rs), then run `build-windows.bat`. Every push to this repository is also built on GitHub, and a new version number publishes a release.

<br>

<div align="center">

MIT License · © 2026 hxypa · Every copy keeps the "by hxypa" credit.<br>
Only download what you have the right to download.

</div>
