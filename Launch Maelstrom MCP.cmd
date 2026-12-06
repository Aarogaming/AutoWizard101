@echo off
setlocal
cd /d "%~dp0"
set "RUNNER="
for %%P in (
    "%~dp0dist\maelstrom-rust\bin\maelstrom-runner.exe"
    "%~dp0target\release\maelstrom-runner.exe"
    "%~dp0target\debug\maelstrom-runner.exe"
) do (
    if not defined RUNNER if exist %%P (
        %%P --help 2>nul | findstr /c:"--serve-mcp" >nul
        if not errorlevel 1 set "RUNNER=%%~P"
    )
)
if defined RUNNER (
    "%RUNNER%" --serve-mcp --games-dir "%~dp0games" %*
    exit /b %ERRORLEVEL%
)
cargo run --quiet --offline -p maelstrom-platform --bin maelstrom-runner -- --serve-mcp --games-dir "%~dp0games" %*
exit /b %ERRORLEVEL%
