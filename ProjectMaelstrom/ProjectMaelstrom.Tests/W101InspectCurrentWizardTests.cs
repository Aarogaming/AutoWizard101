using System.Drawing;
using System.Text.Json;
using System.Windows.Forms;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Windows OCR")]
public sealed class W101InspectCurrentWizardTests
{
    [Fact]
    public void CatalogExposesAnEditableCardThatRequiresAConnectedWindow()
    {
        var routines = JobDeckRoutines.Create(inspectCurrentWizard: () => null);
        var routine = Assert.Single(routines, entry => entry.Info.Id == W101InspectCurrentWizard.Id);
        var card = Assert.Single(JobDeckRoutines.Initial(routines).Cards, entry => entry.RoutineId == routine.Info.Id);

        Assert.True(routine.Info.Available);
        Assert.True(routine.Info.WritesGame);
        Assert.False(card.InDeck);
        Assert.Contains(new JobOption("expectedWizard", "Expected wizard (optional)", "text"), routine.Info.Options);
        Assert.Contains(routine.Info.Options, o => o.Name == "inspection" && o.Kind == "choice:identity,full");
        Assert.Equal("Connect the current Wizard101 window first.", routine.Eligibility!(card, null));
        routine.Validate(card with { Settings = new() { ["expectedWizard"] = "Luke SkyWalker" } });
        Assert.Throws<InvalidDataException>(() => routine.Validate(card with { Settings = new() { ["expectedWizard"] = "Luke 107" } }));
        Assert.False(W101InspectCurrentWizard.Card(null).Info.Available);
    }

    [Fact]
    public void ShortcutAndCardPrepareTheSameBoundOperation()
    {
        var target = new WizwalkerTarget(11, 22, 33, "WizardGraphicalClient", @"C:\Game\WizardGraphicalClient.exe", new string('a', 64));
        var card = new JobCardSpec("inspect", W101InspectCurrentWizard.Id, "Inspect Current Wizard",
            Settings: new() { ["expectedWizard"] = "Luke SkyWalker" });
        var direct = W101InspectCurrentWizard.Prepare(target, "Luke SkyWalker").Request;
        var deck = W101InspectCurrentWizard.Card(() => target).Prepare(card, null).Request;

        Assert.Equal(W101InspectCurrentWizard.Id, deck.Operation);
        Assert.Equal(direct.Target, deck.Target);
        Assert.Equal("pid-22-start-33", deck.Target);
        Assert.Equal(direct.WritesGame, deck.WritesGame);
    }

    [Fact]
    public async Task WindowEvidenceEnablesInspectionButCannotSupplySchoolOrResourceFacts()
    {
        var root = Path.Combine(Path.GetTempPath(), "inspect-wizard-" + Guid.NewGuid().ToString("N"));
        try
        {
            await using var scheduler = new OperationScheduler(root, Path.Combine(root, "locks"));
            var now = DateTime.UtcNow;
            var routine = W101InspectCurrentWizard.Card(() => null) with
            {
                Eligibility = null,
                WindowEvidence = () => new("wizard101", "current-window", now, [], "test-window")
            };
            var inspect = JobDeckRoutines.NewCard(routine.Info) with { InDeck = true, Priority = 1 };
            var withCondition = JobDeckRoutines.NewCard(routine.Info) with
            {
                InDeck = true,
                Priority = 2,
                Conditions = [new("nativeIdle", "eq", JsonSerializer.SerializeToElement(true))]
            };
            var otherTarget = new JobFacts("wizard101", "different-window", now,
                new() { ["nativeIdle"] = JsonSerializer.SerializeToElement(true) }, "test-observer");
            await using var deck = new JobDeckService(root, scheduler, [routine],
                new("Test", "wizard101", [inspect, withCondition]), () => otherTarget, () => now);
            var readiness = deck.Preview();
            Assert.True(readiness[0].Ready);
            Assert.False(readiness[1].Ready);
        }
        finally { Directory.Delete(root, true); }
    }

    [Fact]
    public void NativeCardFlipsToItsEditableWizardField()
    {
        Exception? failure = null;
        var thread = new Thread(() =>
        {
            try
            {
                var routine = W101InspectCurrentWizard.Card(() => null);
                using var card = new JobCardView(JobDeckRoutines.NewCard(routine.Info), routine.Info, _ => { }, () => { });
                _ = card.Handle;
                card.PreviewFlip();
                var deadline = DateTime.UtcNow.AddSeconds(3);
                while (!card.ShowingBack && DateTime.UtcNow < deadline)
                {
                    Application.DoEvents();
                    Thread.Sleep(10);
                }
                Assert.True(card.ShowingBack);
                static IEnumerable<Control> Controls(Control parent) => parent.Controls.Cast<Control>()
                    .SelectMany(child => new[] { child }.Concat(Controls(child)));
                Assert.Contains(Controls(card), control => control is Label { Text: "Expected wizard (optional)" });
            }
            catch (Exception error) { failure = error; }
        })
        { IsBackground = true };
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        Assert.True(thread.Join(TimeSpan.FromSeconds(10)));
        Assert.Null(failure);
    }

    [Fact]
    public async Task RefusesUncalibratedCaptureWithoutReadingText()
    {
        using var image = new Bitmap(640, 480);
        Assert.Null(await W101InspectCurrentWizard.ReadSheetAsync(image, new(), CancellationToken.None));
    }

    [Fact]
    public async Task ReadsRecordedCharacterSheetAndRejectsIdleHudWhenCapturesAreSupplied()
    {
        var sheetPath = Environment.GetEnvironmentVariable("MAELSTROM_INSPECT_WIZARD_POSITIVE");
        var idlePath = Environment.GetEnvironmentVariable("MAELSTROM_INSPECT_WIZARD_NEGATIVE");
        if (sheetPath is null && idlePath is null) return;
        Assert.NotNull(sheetPath);
        Assert.NotNull(idlePath);
        using var sheet = new Bitmap(sheetPath);
        using var idle = new Bitmap(idlePath);
        var ocr = new PetDanceMenuOcr();
        await ocr.PrepareAsync(CancellationToken.None);
        var reading = await W101InspectCurrentWizard.ReadSheetAsync(sheet, ocr, CancellationToken.None);
        Assert.Equal(107, reading?.Level);
        Assert.Equal("Luke SkyWalker", reading?.Name, ignoreCase: true);
        using var reduced = new Bitmap(sheet, new Size(1908, 1029));
        var resized = await W101InspectCurrentWizard.ReadSheetAsync(reduced, ocr, CancellationToken.None);
        Assert.Equal(107, resized?.Level);
        Assert.Equal("Luke SkyWalker", resized?.Name, ignoreCase: true);
        Assert.Null(await W101InspectCurrentWizard.ReadSheetAsync(idle, ocr, CancellationToken.None));
        var frame = new ModuleVisualFrame(new string('a', 64), 1000, idle.Size,
            new("test-target", "test-geometry", "test-inspection"), "saved-ocr");
        Assert.NotNull(await W101MenuRecognition.ReadFairgroundsIdleAsync(idle, frame, CancellationToken.None));
    }

    [Fact]
    public async Task FindsIdleOnRecordedBorderedOptionsMenuWhenCaptureIsSupplied()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_INSPECT_WIZARD_OPTIONS");
        if (path is null) return;
        using var options = new Bitmap(path);
        var frame = new ModuleVisualFrame(new string('b', 64), 2000, options.Size,
            new("test-target", "test-geometry", "test-options"), "saved-ocr");
        var reading = await W101MenuRecognition.ReadOptionsIdleAsync(options, frame, CancellationToken.None);
        Assert.Equal("MenuObserved", reading.Scene);
        var button = Assert.Single(reading.Controls);
        Assert.Equal("game-menu.idle", button.ControlId);
        Assert.InRange(button.Bounds.Left, 1130, 1200);
        Assert.InRange(button.Bounds.Top, 980, 1014);

        // Model a changed UI placement at 75% capture size. The narrow slots no
        // longer line up, so recognition must use the resized search area.
        using var shifted = new Bitmap(1908, 1029);
        using (var paint = Graphics.FromImage(shifted))
            paint.DrawImage(options, new Rectangle(-18, 19, shifted.Width, shifted.Height));
        var resized = await W101MenuRecognition.ReadOptionsIdleAsync(shifted, frame with { Geometry = shifted.Size }, CancellationToken.None);
        Assert.Equal("MenuObserved", resized.Scene);
        var moved = Assert.Single(resized.Controls);
        Assert.Equal("game-menu.idle", moved.ControlId);
        Assert.InRange(moved.Bounds.Left, 830, 880);
        Assert.InRange(moved.Bounds.Top, 750, 781);
    }
}
