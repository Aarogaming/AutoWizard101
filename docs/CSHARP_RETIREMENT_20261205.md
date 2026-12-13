# C# cut-over, 2026-12-05

The owner directed an immediate cut-over from C# to Rust, accepting that Rust had not yet been
proven live and that the only fallback is restoring the old code from git. The last commit that
contains the C# application is `ad62e004`.

Removed (1175 files): the WinForms application and its tests, the installer, the tray and
bot-server utilities, the .NET developer tools and sample plugins, the C# navigation bridge, and
the PowerShell scripts that built or audited them, including the Python-bundling desktop packager.

Also removed afterwards: the Rust audit of the deleted packager (`--check-desktop-package`), three
PowerShell helpers that only drove the .NET tools, and the Python tools and tests that compared
against C# source.

The pack cards `w101.travel`, `w101.autopilot`, `w101.interact` and `w101.fishing` were defined
only in C#. `crates/xtask/pack_external_cards.txt` now lists them with no source: nothing
implements them.

This is a removal, not a completed port. Behaviour that existed only in C# is gone until it is
written in Rust. Nothing here was qualified live. Data files under `ProjectMaelstrom/` that Rust
reads remain in place. An already installed copy of the C# application is not changed by this.

To recover a file: `git show ad62e004:<path>`.
