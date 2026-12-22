@echo off
REM Builds Osmium.exe on Windows. Needs Rust from https://rustup.rs (choose the default options).
where cargo >nul 2>nul || (echo Rust isn't installed. Get it from https://rustup.rs and run this again. & pause & exit /b 1)
cargo build --release --bin Osmium || (pause & exit /b 1)
copy /Y target\release\Osmium.exe Osmium.exe >nul
echo.
echo Done: Osmium.exe is in this folder. yt-dlp installs itself the first time you download a video.
pause
