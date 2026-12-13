# RETIRED: Legacy destructive installer script.
# Do NOT use this script (it previously ran unconditional Remove-Item -Recurse -Force on user paths).
# Follow PACKAGING.md: build and stage the pure-Rust desktop bundle with ./scripts/build_desktop_rust.ps1.
Write-Error "install_maelstrom.ps1 is retired. Follow PACKAGING.md (./scripts/build_desktop_rust.ps1)."
exit 1
