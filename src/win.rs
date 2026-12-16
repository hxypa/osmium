//! Windows shell integration (per-user, no admin needed):
//! "Scan with Osmium" in Explorer's right-click menu, and opening magnet links / .torrent files with Osmium.

#[cfg(windows)]
fn reg(args: &[&str]) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("reg").args(args).creation_flags(0x0800_0000).status();
}

#[cfg(windows)]
fn exe() -> String {
    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()
}

pub fn set_explorer_scan(on: bool) {
    #[cfg(windows)]
    {
        let e = exe();
        for base in [r"HKCU\Software\Classes\*\shell\OsmiumScan", r"HKCU\Software\Classes\Directory\shell\OsmiumScan"] {
            if on {
                reg(&["add", base, "/ve", "/d", "Scan with Osmium", "/f"]);
                reg(&["add", base, "/v", "Icon", "/d", &e, "/f"]);
                reg(&["add", &format!(r"{base}\command"), "/ve", "/d", &format!("\"{e}\" --scan-gui \"%1\""), "/f"]);
            } else {
                reg(&["delete", base, "/f"]);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = on;
}

pub fn set_default_handler(on: bool) {
    #[cfg(windows)]
    {
        let e = exe();
        let cmd = format!("\"{e}\" \"%1\"");
        if on {
            reg(&["add", r"HKCU\Software\Classes\magnet", "/ve", "/d", "URL:Magnet Link", "/f"]);
            reg(&["add", r"HKCU\Software\Classes\magnet", "/v", "URL Protocol", "/d", "", "/f"]);
            reg(&["add", r"HKCU\Software\Classes\magnet\DefaultIcon", "/ve", "/d", &e, "/f"]);
            reg(&["add", r"HKCU\Software\Classes\magnet\shell\open\command", "/ve", "/d", &cmd, "/f"]);
            reg(&["add", r"HKCU\Software\Classes\Osmium.Torrent", "/ve", "/d", "Torrent file", "/f"]);
            reg(&["add", r"HKCU\Software\Classes\Osmium.Torrent\DefaultIcon", "/ve", "/d", &e, "/f"]);
            reg(&["add", r"HKCU\Software\Classes\Osmium.Torrent\shell\open\command", "/ve", "/d", &cmd, "/f"]);
            reg(&["add", r"HKCU\Software\Classes\.torrent", "/ve", "/d", "Osmium.Torrent", "/f"]);
        } else {
            reg(&["delete", r"HKCU\Software\Classes\magnet", "/f"]);
            reg(&["delete", r"HKCU\Software\Classes\Osmium.Torrent", "/f"]);
        }
    }
    #[cfg(not(windows))]
    let _ = on;
}
