using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101FullWizardProfileTests
{
    [Fact]
    public async Task ImportRejectsEvidenceForDifferentPagesBeforeWritingProfile()
    {
        var folder = Directory.CreateTempSubdirectory("wizard-profile-");
        try
        {
            var main = Path.Combine(folder.FullName, "main.png");
            var advanced = Path.Combine(folder.FullName, "advanced.png");
            var output = Path.Combine(folder.FullName, "profile.json");
            await File.WriteAllBytesAsync(main, [1, 2, 3]);
            await File.WriteAllBytesAsync(advanced, [4, 5, 6]);
            var target = new WizwalkerTarget(11, 22, 33, "WizardGraphicalClient", "game.exe", new string('a', 64));
            var receipt = new W101FullWizardProfile.Capture(new string('0', 64), new string('1', 64),
                target, 1, 2, null, null, null, null);
            await Assert.ThrowsAsync<InvalidDataException>(() => W101FullWizardProfile.FromFilesAsync(main, advanced,
                output, CancellationToken.None, capture: receipt));
            Assert.False(File.Exists(output));
        }
        finally { folder.Delete(true); }
    }

    [Fact]
    public void FullInspectionIsSelectableAndIdentityRemainsTheDefault()
    {
        var routine = W101InspectCurrentWizard.Card(() => null);
        var option = Assert.Single(routine.Info.Options, o => o.Name == "inspection");
        Assert.Equal("choice:identity,full", option.Kind);
        Assert.Equal("identity", option.Default);
        var card = JobDeckRoutines.NewCard(routine.Info);
        routine.Validate(card with { Settings = new() { ["inspection"] = "full" } });
        Assert.Throws<InvalidDataException>(() => routine.Validate(card with { Settings = new() { ["inspection"] = "unknown" } }));
    }
}
