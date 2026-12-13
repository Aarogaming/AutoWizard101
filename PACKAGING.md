# Maelstrom Windows distribution

The .NET desktop build, `MaelstromSetup.exe` and their scripts were removed in the
[C# cut-over](docs/CSHARP_RETIREMENT_20261205.md). The last instructions for them are
`git show ad62e004:PACKAGING.md`. Already installed copies are not changed.

## Rust staging build

```powershell
./scripts/build_desktop_rust.ps1
```

It builds `maelstrom-runner` and `maelstrom-rust-preview` in Release mode, stages them
with `maelstrom-runner --install-user` into `dist/maelstrom-rust`, compiles the knowledge
database and verifies the staged files. Pass `-SkipBuild` to stage existing binaries.

This is not yet a replacement for the removed installer: it creates no Windows
shortcuts or uninstall registration, and no release signing or clean-machine
qualification has been done.
