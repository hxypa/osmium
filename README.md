# osmium

```
┌──────┐
│76    │   osmium
│  Os  │   download · torrent · media · scan
│190.23│   by hxypa
└──────┘
```

**Osmium is made by [hxypa](https://github.com/hxypa).**

One minimal, monochrome Windows app that replaces IDM, JDownloader 2 and qBittorrent, and checks every file it downloads for malware. It's written in Rust, starts instantly and uses very little memory.

## What it does

| | |
|---|---|
| **Fast downloads** | Up to 32 connections per file. When a connection finishes early it takes over half of the slowest remaining part. A live map shows each connection. Downloads resume after a pause, a crash or a reboot, and retry by themselves when a connection drops. |
| **File hosts** | Built in: MEGA (files and folders, decrypted), Mediafire, Google Drive, Dropbox, OneDrive, pixeldrain, fuckingfast, datanodes, buzzheavier, KrakenFiles, 1fichier, WeTransfer, SourceForge, send.cm-style "free download" hosts, and **itch.io** free and pay-what-you-want games. Gofile and captcha hosts open in a small solver window: tick the box, press download, and the file comes back to Osmium. Folder links become one package. Unknown sites are handled generically, and `hosts.json` rules fix or add sites without a new build. |
| **Repacks, end to end** | Download the parts, auto-extract them with 7-Zip, check them against the repacker's MD5 list, then a **run setup.exe** button appears (blocked if the safety check fails). |
| **Torrents** | `.torrent` files, URLs and magnet links, with DHT, uTP, trackers and UPnP. Choose files before downloading, and seeding stops at a ratio you set. |
| **Video and music** | YouTube and 1000+ sites through yt-dlp. Choose 4K/1080p/720p/480p, MP3 or original audio. Playlists work. |
| **Safety scanner** | Every finished download gets a plain-English verdict: safe, looks ok, caution or danger. See [How the scanner works](#how-the-scanner-works). |
| **Control** | Global speed limit, turtle mode (a second, slower limit you can schedule), per-download limits, queue order, and how many downloads run at once. |
| **When done** | Do nothing, open the folder, hide to tray, quit, sleep, or shut down (60 s grace period; `shutdown /a` cancels). |
| **Updates** | One-click self-update from your GitHub releases, yt-dlp updated weekly, and portable mode (`portable.txt`). |
| **System** | Tray icon (close/minimize to tray, live speed tooltip, quick menu), start with Windows (quietly in the tray), desktop notifications, single instance, and the window remembers its size. |
| **Link grabber** | Copy links anywhere and Osmium offers them. Ctrl+V into the window works too. Drop a `.torrent`, a `.txt` of links, or any file to scan it. |
| **Browser extension** | Takes over browser downloads (passing cookies and the referrer), adds right-click menus, "download this page's video", and grabs every host link on a page in one click. |
| **Look** | Monochrome, frameless, translucent frosted glass, Consolas everywhere, and a sun/moon toggle for light and dark. Visualizers: a throughput spectrum in the title bar, a per-download sparkline, and a connection map. |

## How the scanner works

Osmium checks each finished file in several ways and sums the results up as one verdict:

- **File type:** what the file really is, based on its contents rather than its name.
- **Disguised programs:** catches tricks like `movie.mp4.exe`, or a "video" that is really a program.
- **Installer type:** recognizes Inno Setup (the format FitGirl and DODI use), NSIS and others.
- **Digital signature:** notes whether a program is signed.
- **Packers:** spots UPX and code that looks encrypted.
- **Red flags:** looks for ransomware, miner, stealer, Defender-tampering and hidden PowerShell patterns.
- **Archive contents:** looks inside ZIP files.
- **Repack integrity:** checks every file against the repacker's MD5 list.
- **VirusTotal (optional):** with a free key, programs are looked up across 70+ antivirus engines. Crack and hacktool labels (normal for repacks) are told apart from real malware labels.

## Get Osmium.exe

A ready-made Windows build (Osmium.exe with yt-dlp, ffmpeg, 7-Zip and the extension) comes in `Osmium-windows-x64.zip`. Read `START HERE.txt`. To build it yourself:

**GitHub builds it for you:** upload this folder to a GitHub repo, open **Actions**, wait about 10 minutes, then download **Osmium-windows-x64**. It contains `Osmium.exe`, yt-dlp, ffmpeg, 7-Zip and the browser extension. Push a tag such as `v0.2.0` to publish a release.

**Or build it on your PC:** install Rust from https://rustup.rs, then double-click `build-windows.bat`.

## Browser extension
1. Open `chrome://extensions` (or `edge://extensions`) and turn on Developer mode.
2. Click **Load unpacked** and pick `browser-extension`.

## Shortcuts
| Keys | Action |
|---|---|
| Ctrl+V | Paste links |
| Ctrl+N | Add links |
| Ctrl+F | Filter |
| Ctrl+, | Settings |
| Ctrl+Shift+P | Pause all |
| Ctrl+Shift+R | Resume all |
| F1 | Guide |
| Esc | Close the open window |
| Double-click | Open a finished file |
| Right-click | Speed limit, queue order, copy link |

## Command line
| Command | What it does |
|---|---|
| `Osmium.exe <links…>` | Adds the links to the running app |
| `Osmium.exe --minimized` | Starts in the tray |
| `Osmium.exe --scan <path>` | Prints a JSON safety report |
| `Osmium.exe --scan-gui <path>` | Opens the safety report in the app |
| `Osmium.exe --headless <links…>` | Downloads without a window |

Settings and state are stored in `%APPDATA%\Osmium`.

Only download content you have the right to download.

## License

MIT, copyright (c) 2026 hxypa. You can use, change and share Osmium, but every copy and every modified version must keep the copyright notice and the "by hxypa" credit. See [LICENSE](LICENSE).
