using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public class W101VerifySettingsCommandTests
{
    [Fact]
    public void ANonexistentWindowIsRejectedBeforeAnyRead()
    {
        // No real window has this handle/process/start-time combination; IsCurrent must
        // say so before ClientSize or GetDpiForWindow are ever called. This is the one
        // path testable without an actually-running Wizard101 -- the happy path (a real
        // window's real size and DPI feeding the internal check) needs a live client,
        // same as every other outbound command in this file.
        var phantom = new GameWindow(unchecked((nint)0x7FFFFFFFL), int.MaxValue - 1, 1,
            "WizardGraphicalClient", "Wizard101");
        var error = Assert.Throws<InvalidOperationException>(
            () => W101VerifySettingsCommand.RunOutbound(phantom));
        Assert.Contains("no longer available", error.Message);
    }
}
