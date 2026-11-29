# RETIRED: Legacy destructive installer script.
# Do NOT use this script (it previously ran unconditional Remove-Item -Recurse -Force on user paths).
# Follow PACKAGING.md: build with scripts/build_desktop.ps1 and install via MaelstromSetup.exe.
Write-Error "install_maelstrom.ps1 is retired. Follow PACKAGING.md (scripts/build_desktop.ps1 + MaelstromSetup.exe)."
exit 1
