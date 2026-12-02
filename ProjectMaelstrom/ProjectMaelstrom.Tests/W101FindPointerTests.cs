using System.Drawing;
using System.Text.Json;
using System.Text.Json.Nodes;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Windows OCR")]
public sealed class W101FindPointerTests
{
    private readonly Xunit.Abstractions.ITestOutputHelper _output;

    public W101FindPointerTests(Xunit.Abstractions.ITestOutputHelper output) => _output = output;

    [Theory]
    [InlineData("Iron Butterflies")]
    [InlineData("Find the Iron Butterflies")]
    [InlineData("  FIND    IRON   BUTTERFLIES. ")]
    public void BundledTitleMatchesWithoutGuessingArea(string text)
    {
        var match = Assert.IsType<W101FindMatch>(W101FindPointer.Bundled().FromShownText([text]));
        Assert.Equal("Iron Butterflies", match.Quest.Title);
        Assert.Null(match.Area);
        Assert.Equal(5, match.Quest.Areas.Select(a => a.Zone).Distinct().Count());
        Assert.All(match.Quest.Areas, a => Assert.NotEmpty(a.MapLines));
    }

    [Fact]
    public void VisibleObjectiveResolvesExactZoneButMultipleAreasNeedSelection()
    {
        var catalog = W101FindPointer.Bundled();
        var match = catalog.FromShownText(["Quest Journal", "Find an unrelated item", "Find the Iron Butterfly in Sardonyx"]);
        Assert.Equal("Khrysalis/KR_Z09_MantisCity", match?.Area?.Zone);
        Assert.Null(catalog.FromShownText(["Find Iron Butterfly in another city"]));
        Assert.Null(catalog.FromShownText(["Find the Iron Butterflie"]));
        Assert.Null(catalog.FromShownText(["Iron Butterflies", "Find Iron Butterfly in Sardonyx",
            "Find Iron Butterfly in Kondha Desert"])?.Area);
    }

    [Fact]
    public void MatchingUsesCatalogDataForOtherFindQuests()
    {
        var bundled = W101FindPointer.Bundled();
        var first = bundled.Quests[0];
        var other = first with { Title = "Lost Tokens", Item = "Lost Token", Aliases = ["Find the Lost Tokens"] };
        var catalog = bundled with { Quests = [first, other] };
        Assert.Equal(other, catalog.FromShownText(["Find the Lost Token in Hive"])?.Quest);
        Assert.Null(catalog.FromShownText(["Iron Butterflies", "Find the Lost Tokens"]));
    }

    [Fact]
    public void ArchivePinIsRenderedOnlyWhenRevealed()
    {
        var area = W101FindPointer.Bundled().Quests[0].Areas[0];
        using var bitmap = new Bitmap(276, 154);
        using var graphics = Graphics.FromImage(bitmap);
        var bounds = new Rectangle(Point.Empty, bitmap.Size);
        W101FindPointerForm.PaintCue(graphics, bounds, area, false);
        var hidden = bitmap.GetPixel(138, 102);
        W101FindPointerForm.PaintCue(graphics, bounds, area, true);
        Assert.NotEqual(hidden, bitmap.GetPixel(138, 102));
    }

    [Fact]
    public async Task LocalOcrSelectsQuestFromRenderedTextWhenEnglishSupportIsPresent()
    {
        if (!Windows.Media.Ocr.OcrEngine.IsLanguageSupported(new Windows.Globalization.Language("en-US")))
        {
            _output.WriteLine("Windows English OCR unavailable on this machine.");
            return;
        }
        using var bitmap = new Bitmap(960, 180);
        using (var graphics = Graphics.FromImage(bitmap))
        using (var font = new Font("Segoe UI", 28, FontStyle.Regular))
        {
            graphics.Clear(Color.White);
            graphics.DrawString("Find the Iron Butterflies", font, Brushes.Black, 28, 44);
        }
        var lines = await W101FindPointerForm.ReadQuestLinesAsync(bitmap);
        Assert.Equal("Iron Butterflies", W101FindPointer.Bundled().FromShownText(lines)?.Quest.Title);
        _output.WriteLine("Windows OCR read and matched a synthetic Find objective.");
    }

    [Theory]
    [InlineData(1280, 720, .82, 12)]
    [InlineData(2560, 1440, .94, 15)]
    public async Task HudOcrFindsSmallYellowTextAtDifferingResolutions(int width, int height, double row, int fontPixels)
    {
        if (!Windows.Media.Ocr.OcrEngine.IsLanguageSupported(new Windows.Globalization.Language("en-US"))) return;
        using var bitmap = new Bitmap(width, height);
        using (var graphics = Graphics.FromImage(bitmap))
        using (var font = new Font("Segoe UI", fontPixels, FontStyle.Bold, GraphicsUnit.Pixel))
        using (var centered = new StringFormat { Alignment = StringAlignment.Center })
        {
            graphics.Clear(Color.FromArgb(76, 52, 41));
            graphics.DrawString("Find Iron Butterfly in Kondha Desert", font, Brushes.Yellow,
                new PointF(width / 2f, (float)(height * row)), centered);
        }
        var visible = await W101FindPointerForm.ReadQuestHudAsync(bitmap);
        Assert.True(W101FindPointer.Bundled().FromShownText(visible)?.Area?.Name == "Kondha Desert",
            string.Join(" / ", visible));
    }

    [Theory]
    [InlineData("Find Iron Butterfly in The Hive (0 of 1)", true)]
    [InlineData("Find the Iron Butterfly in The Hive (1 of 1).", true)]
    [InlineData("Find Iron Butterfly in The Hive (O of 1)", false)]
    [InlineData("Find Iron Butterfly in The Hive (2 of 1)", false)]
    [InlineData("Find Iron Butterfly in an unknown area (0 of 1)", false)]
    [InlineData("Goal Complete: Find Iron Butterfly in The Hive", false)]
    public void HudAdmissionUsesTheSameBoundedObjectiveAsTheTracker(string text, bool exact)
    {
        var catalog = W101FindPointer.Bundled();
        Assert.Equal(exact, catalog.HasSingleHudArea([text]));
        Assert.False(catalog.HasSingleHudArea([
            "Find Iron Butterfly in The Hive (0 of 1)", "Find Iron Butterfly in Sardonyx (0 of 1)"]));
    }

    [Fact]
    public async Task ACountedFirstPassDoesNotReadTheFallbackBands()
    {
        if (!Windows.Media.Ocr.OcrEngine.IsLanguageSupported(new Windows.Globalization.Language("en-US"))) return;
        using var bitmap = new Bitmap(1280, 720);
        using (var graphics = Graphics.FromImage(bitmap))
        using (var font = new Font("Segoe UI", 20, FontStyle.Bold, GraphicsUnit.Pixel))
        using (var centered = new StringFormat { Alignment = StringAlignment.Center })
        {
            graphics.Clear(Color.FromArgb(76, 52, 41));
            graphics.DrawString("Find Iron Butterfly in The Hive (1 of 2)", font, Brushes.Yellow, new PointF(640, 666), centered);
        }
        var catalog = W101FindPointer.Bundled();
        var first = await W101FindPointerForm.ReadQuestHudAsync(bitmap);
        Assert.True(catalog.HasSingleHudArea(first), string.Join(" / ", first));
        var objective = Assert.Single(catalog.ReadHudObjectives(first));
        Assert.Equal("The Hive", objective.Match.Area?.Name);
        Assert.Equal(new W101FindProgress(1, 2), objective.Progress);
        Assert.Equal(first, await W101FindPointerForm.ReadFindHudAsync(bitmap, catalog));
    }

    [Fact]
    public async Task SavedTinyHudWithLocationTagReplaysWhenFixtureRootIsSupplied()
    {
        var root = Environment.GetEnvironmentVariable("MAELSTROM_FIND_REPLAY_ROOT");
        if (string.IsNullOrEmpty(root)) return;
        var catalog = W101FindPointer.Bundled();
        var wizard = new WizardProfile(1, Guid.NewGuid().ToString("N"), "Luke Skywalker", "Death", 1);
        var reader = new PetDanceMenuOcr();
        foreach (string fixture in new[] { "journal-live-1f93505f", "journal-live-f9eecaae" })
        {
            var path = Assert.Single(Directory.GetFiles(Path.Combine(root, fixture), "preflight-hud.png", SearchOption.AllDirectories));
            using var bitmap = new Bitmap(path);
            var lines = await W101FindPointerForm.ReadFindHudAsync(bitmap, catalog);
            Assert.True(catalog.FromShownText(lines)?.Area?.Name == "Kondha Desert", $"{fixture}: {string.Join(" / ", lines)}");
            Assert.False(await W101CharacterSelectionVision.ReadFooterAsync(bitmap, CancellationToken.None));
            Assert.Contains(lines.Select(W101QuestIntent.Parse), intent => intent.Action == W101QuestIntentAction.Find &&
                intent.Area == "Kondha Desert" && intent.ExecutionKey is null);
            Assert.True(W101QuestJournalVisit.CanOpenFromWorld(catalog, lines,
                await W101FindPointerForm.ReadQuestLinesAsync(bitmap), await reader.ReadAsync(bitmap, CancellationToken.None), wizard));
            _output.WriteLine($"{fixture}: Kondha Desert matched");
        }
    }

    [Fact]
    public void PreviewCopiesRequireThePublishedTimestampAndExactObserver()
    {
        using var preview = new Bitmap(20, 20);
        preview.SetPixel(1, 1, Color.Gold);
        var originalObserver = new object();
        var reattachedObserver = new object();
        long received = DateTime.UtcNow.Ticks;

        using var copy = W101FindFrame.CopyPreview(preview, originalObserver, originalObserver, received,
            received - 1, received + TimeSpan.TicksPerSecond);
        Assert.NotNull(copy);
        Assert.Equal(received, copy.CapturedUtcTicks);
        Assert.Same(originalObserver, copy.Source);
        Assert.NotSame(preview, copy.Image);
        Assert.Equal(Color.Gold.ToArgb(), copy.Image.GetPixel(1, 1).ToArgb());

        // New time alone cannot lend freshness to the previously shown pixels.
        Assert.Null(W101FindFrame.CopyPreview(preview, originalObserver, originalObserver, received,
            received, received + TimeSpan.TicksPerSecond));
        Assert.Null(W101FindFrame.CopyPreview(preview, originalObserver, originalObserver, received,
            0, received + 4 * TimeSpan.TicksPerSecond));
        Assert.Null(W101FindFrame.CopyPreview(preview, originalObserver, reattachedObserver, received,
            0, received + TimeSpan.TicksPerSecond));
        Assert.Null(W101FindFrame.CopyPreview(preview, originalObserver, originalObserver, received,
            0, received - 1));
    }

    [Fact]
    public void ReattachedObserverStartsWithFreshFindEvidence()
    {
        const string hive = "Find Iron Butterfly in The Hive";
        var catalog = W101FindPointer.Bundled();
        var firstSource = new object();
        var secondSource = new object();
        var tracking = new W101FindTracking(firstSource);
        long now = DateTime.UtcNow.Ticks;
        W101FindTrackingState Sample(string row)
        {
            now += TimeSpan.TicksPerSecond;
            return tracking.Observe(catalog, [row], now, now);
        }

        Sample(hive);
        Assert.NotNull(Sample(hive).Target);
        Assert.Equal(1, Sample($"Goal Complete: {hive}").ConfirmedPickups);
        Assert.Same(tracking, tracking.ForCaptureSource(firstSource));
        tracking = tracking.ForCaptureSource(secondSource);
        Assert.Equal(new W101FindTrackingState(null, null, 0), tracking.Current(now));
        Assert.Null(Sample(hive).Target);
        Assert.Equal("The Hive", Sample(hive).Target?.Area?.Name);
        Assert.Equal(new W101FindTrackingState(null, null, 0), tracking.ForCaptureSource(null).Current(now));
    }

    [Fact]
    public void FreshCharacterSelectionClearsPickupAndPendingEvidenceWithinTheSameObserver()
    {
        const string hive = "Find Iron Butterfly in The Hive";
        const string sardonyx = "Find Iron Butterfly in Sardonyx";
        var catalog = W101FindPointer.Bundled();
        var source = new object();
        var tracking = new W101FindTracking(source);
        long now = DateTime.UtcNow.Ticks;
        W101FindTrackingState Sample(params string[] lines)
        {
            now += TimeSpan.TicksPerSecond;
            return tracking.Observe(catalog, lines, now, now);
        }

        Assert.Null(Sample(hive).Target);
        Assert.NotNull(Sample(hive).Target);
        Assert.Equal(1, Sample($"Goal Complete: {hive}", sardonyx).ConfirmedPickups);
        Assert.True(tracking.HasEvidence);
        Assert.Same(tracking, tracking.ObserveCharacterSelection(now, now));
        Assert.Same(tracking, tracking.ObserveCharacterSelection(now + 1, now));
        Assert.Same(tracking, tracking.ObserveCharacterSelection(now + 1, now + 4 * TimeSpan.TicksPerSecond));

        now += TimeSpan.TicksPerSecond;
        tracking = tracking.ObserveCharacterSelection(now, now);
        Assert.Same(tracking, tracking.ForCaptureSource(source));
        Assert.False(tracking.HasEvidence);
        Assert.Equal(new W101FindTrackingState(null, null, 0), tracking.Current(now));
        Assert.Null(tracking.Observe(catalog, [sardonyx], now, now).Target);
        Assert.Null(Sample(sardonyx).Target);
        Assert.Null(Sample(hive).Target);
        Assert.Equal("The Hive", Sample(hive).Target?.Area?.Name);
    }

    [Fact]
    public void TrackerFollowsConfirmedTargetsAndOnlyCreditsAnExplicitMatchingPickup()
    {
        const string hive = "Find Iron Butterfly in The Hive";
        const string next = "Find Iron Butterfly in Sardonyx";
        var tracker = new W101FindTracking();
        var catalog = W101FindPointer.Bundled();
        long now = DateTime.UtcNow.Ticks;
        int tick = 0;
        W101FindTrackingState Sample(params string[] lines)
        {
            long frame = now + (tick++ * TimeSpan.TicksPerSecond);
            return tracker.Observe(catalog, lines, frame, frame);
        }

        Assert.Null(Sample(hive).Target);
        Assert.Equal("The Hive", Sample(hive).Target?.Area?.Name);
        Assert.Equal("The Hive", Sample("Find Iron Butterfly in Crescent Beach").Target?.Area?.Name);
        Assert.Equal("The Hive", Sample("Find Iron Butterfly in Crescent Beach").Target?.Area?.Name);
        Assert.Equal(0, Sample($"Goal Complete: {next}", hive).ConfirmedPickups);
        var done = Sample($"Goal Complete: {hive}", next);
        Assert.Equal(1, done.ConfirmedPickups);
        Assert.Null(done.Target);
        Assert.Equal("Sardonyx", Sample(next).Target?.Area?.Name);
        Assert.Null(tracker.Current(now + (20 * TimeSpan.TicksPerSecond)).Target);
    }

    [Fact]
    public void CompletionCountRequiresTwoFreshMatchingReads()
    {
        const string hive = "Find Iron Butterfly in The Hive";
        var tracker = new W101FindTracking();
        var catalog = W101FindPointer.Bundled();
        long now = DateTime.UtcNow.Ticks;
        int tick = 0;
        W101FindTrackingState Sample(string suffix)
        {
            long frame = now + (tick++ * TimeSpan.TicksPerSecond);
            return tracker.Observe(catalog, [hive + suffix], frame, frame);
        }

        Sample(" (0 of 1)");
        Assert.Equal(new W101FindProgress(0, 1), Sample(" (0 of 1)").Progress);
        var lone = Sample(" (1 of 1)");
        Assert.Equal(0, lone.ConfirmedPickups);
        Assert.NotNull(lone.Target);
        Assert.Equal(1, Sample(" (1 of 1)").ConfirmedPickups);
    }

    [Fact]
    public void AlreadyCompleteCounterCannotBecomePickupEvidence()
    {
        const string hive = "Find Iron Butterfly in The Hive";
        const string sardonyx = "Find Iron Butterfly in Sardonyx";
        var tracker = new W101FindTracking();
        var catalog = W101FindPointer.Bundled();
        long now = DateTime.UtcNow.Ticks;
        int tick = 0;
        W101FindTrackingState Sample(params string[] lines)
        {
            long frame = now + (tick++ * TimeSpan.TicksPerSecond);
            return tracker.Observe(catalog, lines, frame, frame);
        }

        Sample($"{hive} (1 of 1)");
        var complete = Sample($"{hive} (1 of 1)");
        Assert.Equal(new W101FindProgress(1, 1), complete.Progress);
        Assert.Null(complete.Target);
        Assert.Equal(0, complete.ConfirmedPickups);
        Sample(sardonyx);
        Assert.Equal("Sardonyx", Sample(sardonyx).Target?.Area?.Name);
        Assert.Equal(1, Sample($"Goal Complete: {sardonyx}", $"Goal Complete: {sardonyx}").ConfirmedPickups);
    }

    [Fact]
    public void ExpiredTargetRequiresTwoNewReadsAndDoesNotLendItsOldCounter()
    {
        const string hive = "Find Iron Butterfly in The Hive";
        var tracker = new W101FindTracking();
        var catalog = W101FindPointer.Bundled();
        long start = DateTime.UtcNow.Ticks;
        W101FindTrackingState Sample(int second, string row)
        {
            long frame = start + (second * TimeSpan.TicksPerSecond);
            return tracker.Observe(catalog, [row], frame, frame);
        }

        Sample(0, $"{hive} (0 of 1)");
        Assert.Equal(new W101FindProgress(0, 1), Sample(1, $"{hive} (0 of 1)").Progress);
        Assert.Null(Sample(7, hive).Target);
        Assert.Null(Sample(8, hive).Progress);
        Assert.Equal(0, Sample(9, $"{hive} (1 of 1)").ConfirmedPickups);
        Assert.Equal(0, Sample(10, $"{hive} (1 of 1)").ConfirmedPickups);
    }

    [Theory]
    [InlineData("Find Iron Butterfly in The Hive")]
    [InlineData("Find Iron Butterfly in Crescent Beach")]
    public void ObjectiveTextCannotRefreshAnUnobservedCounter(string between)
    {
        const string hive = "Find Iron Butterfly in The Hive";
        var tracker = new W101FindTracking();
        var catalog = W101FindPointer.Bundled();
        long start = DateTime.UtcNow.Ticks;
        W101FindTrackingState Sample(int second, string row)
        {
            long frame = start + second * TimeSpan.TicksPerSecond;
            return tracker.Observe(catalog, [row], frame, frame);
        }

        Sample(0, $"{hive} (0 of 1)");
        Assert.Equal(new W101FindProgress(0, 1), Sample(1, $"{hive} (0 of 1)").Progress);
        for (int second = 2; second <= 6; second++)
            Assert.Equal("The Hive", Sample(second, between).Target?.Area?.Name);
        Assert.Null(tracker.Current(start + 6 * TimeSpan.TicksPerSecond).Progress);
        Sample(7, $"{hive} (1 of 1)");
        var completed = Sample(8, $"{hive} (1 of 1)");
        Assert.Null(completed.Target);
        Assert.Equal(new W101FindProgress(1, 1), completed.Progress);
        Assert.Equal(0, completed.ConfirmedPickups);
    }

    [Theory]
    [InlineData(false, false)]
    [InlineData(true, false)]
    [InlineData(false, true)]
    [InlineData(true, true)]
    public void ConflictingCountsInvalidateThePickupBaselineDespiteAdditionalRows(bool unnumbered, bool otherArea)
    {
        const string hive = "Find Iron Butterfly in The Hive";
        var tracker = new W101FindTracking();
        var catalog = W101FindPointer.Bundled();
        long start = DateTime.UtcNow.Ticks;
        W101FindTrackingState Sample(int second, params string[] rows)
        {
            long frame = start + second * TimeSpan.TicksPerSecond;
            return tracker.Observe(catalog, rows, frame, frame);
        }

        Sample(0, $"{hive} (0 of 1)");
        Assert.Equal(new W101FindProgress(0, 1), Sample(1, $"{hive} (0 of 1)").Progress);
        List<string> conflicting = [$"{hive} (0 of 1)", $"{hive} (1 of 1)"];
        if (unnumbered) conflicting.Insert(0, hive);
        if (otherArea) conflicting.Insert(0, "Find Iron Butterfly in Sardonyx (0 of 1)");
        var ambiguous = Sample(2, conflicting.ToArray());
        Assert.Equal("The Hive", ambiguous.Target?.Area?.Name);
        Assert.Null(ambiguous.Progress);

        Sample(3, $"{hive} (1 of 1)");
        var completed = Sample(4, $"{hive} (1 of 1)");
        Assert.Null(completed.Target);
        Assert.Equal(new W101FindProgress(1, 1), completed.Progress);
        Assert.Equal(0, completed.ConfirmedPickups);
    }

    [Fact]
    public void BearingFollowsMovementAndExpiresAcrossZoneFloorOrTargetChanges()
    {
        var area = W101FindPointer.Bundled().FromShownText(["Find Iron Butterfly in The Hive"])!.Area!;
        var owner = new GameWindow(17, 71, 56, "WizardGraphicalClient", "Wizard101");
        var now = DateTime.UtcNow.Ticks;
        var pose = new W101FindPose(1, 17, 71, 56, now, area.Zone, false,
            area.Position[0] - 100, area.Position[1], area.Position[2], 0);
        Assert.Equal(new W101FindBearing(100, 0), pose.BearingTo(owner, area, now));
        var south = pose with { X = area.Position[0], Y = area.Position[1] - 100 };
        Assert.Equal(new W101FindBearing(100, -Math.PI / 2), south.BearingTo(owner, area, now));
        Assert.Null((south with { Zone = "Kondha Desert" }).BearingTo(owner, area, now));
        Assert.Null((south with { Loading = true }).BearingTo(owner, area, now));
        Assert.Null((south with { Loading = null }).BearingTo(owner, area, now));
        Assert.Null((south with { Z = area.Position[2] + 90 }).BearingTo(owner, area, now));
        Assert.Null(south.BearingTo(owner with { StartedUtcTicks = 57 }, area, now));
        Assert.Null(south.BearingTo(owner, area, now + TimeSpan.TicksPerSecond));
    }

    [Theory]
    [InlineData("schemaVersion")]
    [InlineData("windowHandle")]
    [InlineData("processId")]
    [InlineData("processStartedUtcTicks")]
    [InlineData("observedUtcTicks")]
    [InlineData("zone")]
    [InlineData("loading")]
    [InlineData("x")]
    [InlineData("y")]
    [InlineData("z")]
    [InlineData("headingRadians")]
    public void PositionFileRequiresEveryFieldAndPreservesExplicitZeros(string omit)
    {
        var pose = new W101FindPose(1, 17, 71, 56, DateTime.UtcNow.Ticks, "zone", false, 0, 0, 0, 0);
        var json = Assert.IsType<JsonObject>(JsonSerializer.SerializeToNode(pose, new JsonSerializerOptions(JsonSerializerDefaults.Web)));
        var path = Path.GetTempFileName();
        try
        {
            File.WriteAllText(path, json.ToJsonString());
            Assert.Equal(pose, W101FindPose.Read(path));
            Assert.True(json.Remove(omit));
            File.WriteAllText(path, json.ToJsonString());
            Assert.Null(W101FindPose.Read(path));
        }
        finally { File.Delete(path); }
    }

    [Fact]
    public void JournalVisitRequiresExplicitMenuInputAndOneMatchingWizardProfile()
    {
        string[] args = ["--cli", "quest-journal", "--window", "17", "--process-id", "71",
            "--started-utc-ticks", "56", "--output", "quest-report.json", "--selection", "profiles",
            "--enable-client-observation"];
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(args, Path.GetTempPath()));
        var options = MaelstromCli.Parse([.. args, "--enable-module-actions"], Path.GetTempPath());
        Assert.True(options.ModuleActions);
        Assert.False(options.RecoverQuestRead);
        Assert.True(MaelstromCli.Parse([.. args, "--enable-module-actions", "--recover-quest-read"], Path.GetTempPath()).RecoverQuestRead);
        Assert.Null(options.Workspace);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args, "--enable-module-actions", "--enable-ui-tree"], Path.GetTempPath()));
        var wizard = new WizardProfile(1, Guid.NewGuid().ToString("N"), "Test Wizard", "Fire", 105);
        var other = wizard with { Id = Guid.NewGuid().ToString("N"), School = "Death" };
        var words = new PetDanceMenuText(new Size(800, 600), [new("Test Wizard Level 106 Pyromancer", new RectangleF(40, 30, 200, 15))]);
        Assert.Equal(wizard, W101QuestJournalVisit.Identify(words, [other, wizard]));
        Assert.Null(W101QuestJournalVisit.Identify(words, [wizard, wizard]));
        Assert.False(W101QuestJournalVisit.JournalHeading(["A different quest"]));
        Assert.True(W101QuestJournalVisit.JournalHeading(["Quests"]));
        var catalog = W101FindPointer.Bundled();
        const string misread = "Find Iron Butterfly in KondPxa Desert";
        Assert.True(W101QuestJournalVisit.FindHudVisible(catalog, [misread]));
        Assert.Null(catalog.FromShownText([misread]));
        Assert.False(W101QuestJournalVisit.FindHudVisible(catalog, ["Goal Complete: Find Iron Butterfly in The Hive"]));
    }

    [Theory]
    [InlineData("82fa6ab8f6d8402f86387d35aad21f77")]
    [InlineData("b472463c84a3494eb20f502ceb2d1f47")]
    public async Task SavedCharacterPanelsSupplyTheMissingSchoolLabel(string operation)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_JOURNAL_IDENTITY_REPLAY_ROOT");
        if (string.IsNullOrEmpty(folder)) return;
        using var bitmap = new Bitmap(Path.Combine(folder, operation, "loaded-character.png"));
        var reader = new PetDanceMenuOcr();
        var text = await reader.ReadAsync(bitmap, CancellationToken.None);
        var wizard = new WizardProfile(1, Guid.NewGuid().ToString("N"), "Luke Skywalker", "Death", 1);
        var other = wizard with { Id = Guid.NewGuid().ToString("N"), School = "Fire" };
        Assert.Null(W101QuestJournalVisit.Identify(text, [wizard, other]));
        Assert.False(W101QuestJournalVisit.CanOpenFromWorld(W101FindPointer.Bundled(),
            ["Find Iron Butterfly in The Hive"], await W101FindPointerForm.ReadQuestLinesAsync(bitmap), text, wizard));
        var improved = await W101QuestJournalVisit.ReadIdentityTextAsync(bitmap, text, reader, CancellationToken.None);
        Assert.True(W101QuestJournalVisit.Identify(improved, [wizard, other]) == wizard,
            string.Join(" | ", improved.Words.Skip(text.Words.Count).Select(word => $"{word.Text} {word.Bounds}")));
        Assert.Null(W101QuestJournalVisit.Identify(improved, [other]));
        Assert.Null(W101QuestJournalVisit.Identify(improved, [wizard, wizard with { Id = other.Id }]));
    }

    [Theory]
    [InlineData("Find Iron Butterfly in (0 of 1)", false)]
    [InlineData("Find Iron Butterfly in # (0 of 1)", false)]
    [InlineData("Find Iron Butterfly in The Hive or Crescent Beach", false)]
    [InlineData("Find Iron Butterfly in The Hive (2 of 1)", false)]
    [InlineData("Find another item in The Hive", false)]
    [InlineData("Find the Iron Butterflies in The Hive", true)]
    [InlineData("Find Iron Butterfly in KondPxa Desert. (0 of 1)", true)]
    public void JournalHudAdmitsOnlyRecognizedFindItemsWithReadableAreaText(string row, bool readable)
    {
        Assert.Equal(readable, W101QuestJournalVisit.FindHudVisible(W101FindPointer.Bundled(), [row]));
    }

    [Theory]
    [InlineData("Find Iron Butterfly in KondPxa Desert", "Level 106", false)]
    [InlineData("Find Iron Butterfly in KondPxa Desert", "Nearby location", true)]
    [InlineData("Find Iron Butterfly in KondPxa Desert", "Level 106 Level 106", false)]
    [InlineData("Unknown objective", "Nearby location", false)]
    public void JournalRequiresHudWithoutTheCharacterHeader(string hud, string label, bool expected)
    {
        var wizard = new WizardProfile(1, Guid.NewGuid().ToString("N"), "Test Wizard", "Fire", 105);
        var text = new PetDanceMenuText(new Size(800, 600),
            [new("Test Wizard " + label, new RectangleF(40, 30, 240, 15))]);
        Assert.Equal(expected, W101QuestJournalVisit.CanOpenFromWorld(W101FindPointer.Bundled(), [hud], [], text, wizard));
    }

    [Theory]
    [InlineData("Monstrology Tome")]
    [InlineData("Quest Journal")]
    [InlineData("Quests")]
    [InlineData("Crown Shop")]
    [InlineData("Zone Map")]
    [InlineData("World Map")]
    [InlineData("Map")]
    public void JournalWithholdsKeysWhenTheWorldHudIsVisibleUnderAPanel(string title)
    {
        const string hud = "Find Iron Butterfly in The Hive";
        var wizard = new WizardProfile(1, Guid.NewGuid().ToString("N"), "Test Wizard", "Fire", 105);
        var text = new PetDanceMenuText(new Size(800, 600), []);
        Assert.NotEqual(W101JournalRecoveryScene.World, W101QuestJournalVisit.RecoveryScene([title, hud], objectiveVisible: true));
        Assert.False(W101QuestJournalVisit.CanOpenFromWorld(W101FindPointer.Bundled(), [hud], [title, hud], text, wizard));
    }

    [Theory]
    [InlineData("Zone Map", true, "Map")]
    [InlineData("World Map", false, "Map")]
    [InlineData("Map", true, "Unknown")]
    [InlineData("Monstrology Tome|Zone Map", true, "Unknown")]
    [InlineData("Crown Shop", true, "Unknown")]
    [InlineData("Quest Journal", true, "Unknown")]
    [InlineData("You are Idle", false, "World")]
    [InlineData("unreadable", true, "World")]
    [InlineData("unreadable", false, "Unknown")]
    public void MapRecoverySeparatesAmbiguityFromVerifiedMapAndWorldCues(string labels, bool visibleObjective, string expected)
    {
        Assert.Equal(expected, W101QuestJournalVisit.RecoveryScene(labels.Split('|'), visibleObjective).ToString());
    }

    [Theory]
    [InlineData("Map,World,World,Map,Readable", "N,N,A,N,N", true)]
    [InlineData("Map,Readable", "N,N", true)]
    [InlineData("Map,World,Readable", "N,N,A", true)]
    [InlineData("Unknown", "N", false)]
    [InlineData("AmbiguousMap", "N", false)]
    [InlineData("Map,CoveredReadable", "N,N", false)]
    [InlineData("Map,Unknown", "N,N", false)]
    [InlineData("Map,World,World,Map,World", "N,N,A,N,N", false)]
    public async Task MapRecoveryIsBoundedAndRequiresCurrentScreenEvidence(string observations, string keys, bool succeeds)
    {
        var frames = new Queue<string>(observations.Split(','));
        var actual = new List<string>();
        var result = await W101QuestJournalVisit.RecoverReadAsync("World", frame => frame is "Readable" or "CoveredReadable",
            frame => frame is "World" or "Readable", frame => frame == "Map",
            (action, _) => { actual.Add(action.Key!); return Task.FromResult(true); },
            () => Task.FromResult(frames.Dequeue()));
        Assert.Equal(keys, string.Join(',', actual));
        Assert.Equal(succeeds, result is not null);
        Assert.Empty(frames);
    }
}
