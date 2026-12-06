@echo off
setlocal
cd /d "%~dp0"
set "STUDIO="
for %%P in (
    "%~dp0dist\maelstrom-rust\bin\maelstrom-rust-preview.exe"
    "%~dp0target\release\maelstrom-rust-preview.exe"
    "%~dp0target\debug\maelstrom-rust-preview.exe"
) do (
    if not defined STUDIO if exist %%P set "STUDIO=%%~P"
)
if defined STUDIO (
    start "" "%STUDIO%" %*
    exit /b 0
)
cargo run --quiet --offline -p maelstrom-ide --bin maelstrom-rust-preview -- %*
exit /b %ERRORLEVEL%
