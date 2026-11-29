using ProjectMaelstrom.Utilities;
using System.Text.Json;

namespace ProjectMaelstrom.Tests;

public sealed class W101ConjurationMatchTests
{
    [Fact]
    public void ReplaysTheAmbiguousLevelTenEmptySlotAgainstTwoClearedPeers()
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_PEER_CLEAR_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        var library = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_MATCH_LIBRARY");
        var profile = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_MATCH_PROFILE");
        Assert.False(string.IsNullOrEmpty(library));
        Assert.False(string.IsNullOrEmpty(profile));
        using var matcher = W101ConjurationMatch.Load(library, profile);
        using var archived = new Bitmap(Path.Combine(folder, "after-conjuration.bmp"));
        using var boardImage = new Bitmap(archived, new Size(1280, 690));
        using var previewImage = new Bitmap(Path.Combine(folder, "conjuration-level-10-preview-09", "conjuration-board-45.png"));
        using var reducedPreview = new Bitmap(previewImage, new Size(1280, 690));
        var board = matcher.Inspect(boardImage, 100, fullGrid: true);
        var preview = matcher.Inspect(reducedPreview, 100, fullGrid: true);
        var labels = Enumerable.Repeat(1, 42).ToArray();
        labels[0] = labels[10] = 0;
        labels[24] = -1;
        // The retained receipt classified these slots the same way twice.
        // The bitmap supplies the artwork; these timestamps are synthetic.
        var prior = new W101ConjurationMatch.BoardFrame(board with { Slots = labels }, 20192, 10);
        var after = prior with { Board = prior.Board with { Stamp = 267 } };
        var group = new HashSet<int> { 0, 10, 24 };
        Assert.True(matcher.ConfirmsClearedByPeers(prior, after, group, 24));
        Assert.False(matcher.ConfirmsClearedByPeers(prior, prior, group, 24));
        Assert.False(matcher.ConfirmsClearedByPeers(prior with { Score = 20181 }, after, group, 24));
        Assert.False(matcher.ConfirmsClearedByPeers(prior, after, new HashSet<int> { 10, 24 }, 24));

        var competingPixels = board.Appearance!.ToArray();
        competingPixels[24] = preview.Appearance![24];
        var competing = prior with { Board = prior.Board with { Appearance = competingPixels } };
        Assert.False(matcher.ConfirmsClearedByPeers(competing, competing with { Board = competing.Board with { Stamp = 267 } }, group, 24));
    }

    [Theory]
    [InlineData("same-backs", 800, true)]
    [InlineData("shifted-slot", 800, false)]
    [InlineData("artwork-still-visible", 800, false)]
    [InlineData("same-backs", 1300, false)]
    [InlineData("same-backs", 0, false)]
    public void PlayableBacksCanStartAProbeWithoutAnArtworkPreview(string scenario, int gapMs, bool accepted)
    {
        var first = new W101ConjurationMatch.PreviewFrame(100, [0, 1, 1, 0, 1]);
        var second = new W101ConjurationMatch.PreviewFrame(100 + gapMs, scenario switch
        {
            "shifted-slot" => [0, 0, 1, 1, 1],
            "artwork-still-visible" => [0, 1, 1, 0, 2],
            _ => [0, 1, 1, 0, 1]
        });
        var plan = W101ConjurationMatch.BuildBacksOnlyPlan(first, second, 5);
        if (accepted)
        {
            Assert.NotNull(plan);
            Assert.Equal([1, 2, 4], plan.Active);
            Assert.Empty(plan.Groups);
            Assert.Equal(1, W101ConjurationMatch.SelectProbeSlot(plan, plan.Active, second.Slots, new HashSet<int>()));
        }
        else Assert.Null(plan);
    }

    [Fact]
    public async Task RecordedLevelOneRecoversFromEmptyPreviewInCaptureOrder()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_BACKS_REPLAY");
        if (string.IsNullOrEmpty(path)) return;
        using var report = JsonDocument.Parse(File.ReadAllBytes(path));
        var observations = report.RootElement.GetProperty("observed").EnumerateArray().Where(frame =>
            frame.GetProperty("Score").ValueKind == JsonValueKind.Number && frame.GetProperty("Score").GetInt32() == 0 &&
            frame.GetProperty("Level").ValueKind == JsonValueKind.Number && frame.GetProperty("Level").GetInt32() == 1)
            .Select(frame => frame.GetProperty("Board")).Select(board => new W101ConjurationMatch.BoardFrame(new(
                board.GetProperty("Stamp").GetDouble(), board.GetProperty("Slots").EnumerateArray().Select(slot => slot.GetInt32()).ToArray()), 0, 1)).ToArray();
        Assert.False(W101FairgroundsRuntime.ShouldRunConjurationMatcher(false, 0));
        Assert.True(W101FairgroundsRuntime.ShouldRunConjurationMatcher(true, 0));
        var consumed = 0;
        var afterPlay = observations[0].Stamp - 40;
        double expected = afterPlay;
        var outcome = await W101ConjurationMatch.RecoverStudyAsync(1, 42, afterPlay, stamp =>
        {
            Assert.Equal(expected, stamp);
            var next = observations[consumed++];
            expected = next.Stamp;
            return Task.FromResult<W101ConjurationMatch.BoardFrame?>(next);
        }, () => consumed < observations.Length, _ => true, _ => { });
        var plan = Assert.IsType<W101ConjurationMatch.StudyPlan>(outcome.Plan);
        Assert.Equal(9, plan.Active.Length);
        Assert.Equal(7, consumed);
        Assert.Same(observations[consumed - 1], outcome.ReadyBoard);
        Assert.NotNull(W101ConjurationMatch.SelectProbeSlot(plan, plan.Active, observations[consumed - 1].Slots, new HashSet<int>()));
    }

    [Fact]
    public async Task RecoveryRejectsPrePlayAndStaleBoardSamples()
    {
        W101ConjurationMatch.BoardFrame Frame(double stamp) => new(new(stamp, [1, 1]), 0, 1);
        var samples = new Queue<W101ConjurationMatch.BoardFrame>([Frame(850), Frame(950), Frame(1100), Frame(1200)]);
        var outcome = await W101ConjurationMatch.RecoverStudyAsync(1, 2, 1000,
            _ => Task.FromResult<W101ConjurationMatch.BoardFrame?>(samples.Dequeue()),
            () => samples.Count > 0, _ => false, _ => throw new InvalidOperationException("stale frame remembered"));
        Assert.Null(outcome.Plan);
        Assert.Null(outcome.Boundary);
    }

    [Fact]
    public async Task FastRepeatedBacksAccumulateAStableInterval()
    {
        var incoming = new Queue<double>([1017, 1034, 1051, 1068]);
        var outcome = await W101ConjurationMatch.RecoverStudyAsync(1, 2, 1000,
            _ => Task.FromResult<W101ConjurationMatch.BoardFrame?>(new(new(incoming.Dequeue(), [1, 1]), 0, 1)),
            () => incoming.Count > 0, _ => true, _ => { });
        Assert.NotNull(outcome.Plan);
        Assert.Empty(incoming);
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task PreviewFreeRecoveryNeedsTwoPlayableFramesAfterAPause(bool excludeResumeWait)
    {
        double wall = 1000;
        double wait = 0;
        int reads = 0;
        var result = await W101ConjurationMatch.RecoverStudyAsync(5, 4, wall, _ =>
        {
            if (++reads == 1)
            {
                wait += 60000;
                wall += 60000;
            }
            wall += 100;
            return Task.FromResult<W101ConjurationMatch.BoardFrame?>(new(new(wall, [0, 1, 0, 1]), 5624, 5));
        }, () => reads < 2, _ => true, _ => { }, activeClock: () => wall - (excludeResumeWait ? wait : 0));

        Assert.Equal(excludeResumeWait ? 2 : 1, reads);
        if (excludeResumeWait)
        {
            var plan = Assert.IsType<W101ConjurationMatch.StudyPlan>(result.Plan);
            Assert.Equal([1, 3], plan.Active);
            Assert.Empty(plan.Groups);
            Assert.Equal(1, W101ConjurationMatch.SelectProbeSlot(plan, plan.Active, result.ReadyBoard!.Slots, new HashSet<int>()));
        }
        else Assert.Null(result.ReadyBoard);
    }

    [Fact]
    public void AFailedGuessNeedsFreshBacksAndAnUnchangedScoreBeforeMoreProbes()
    {
        var active = new HashSet<int> { 0, 2, 3 };
        var first = new W101ConjurationMatch.BoardFrame(new(100, [1, 0, 1, 1]), 4919, 4);
        var second = first with { Board = first.Board with { Stamp = 190 } };
        Assert.True(W101ConjurationMatch.ConfirmsProbeReset(first, second, active, 4, 4919));
        Assert.False(W101ConjurationMatch.ConfirmsProbeReset(first, first, active, 4, 4919));
        Assert.False(W101ConjurationMatch.ConfirmsProbeReset(first, second with { Score = 4920 }, active, 4, 4919));
        Assert.False(W101ConjurationMatch.ConfirmsProbeReset(first, second with { Board = new(190, [1, 0, -1, 1]) }, active, 4, 4919));
        Assert.False(W101ConjurationMatch.ConfirmsProbeReset(first, second with { Level = 5 }, active, 4, 4919));
    }

    [Fact]
    public void SavedLateClearRequestsAnotherSampleBeforeAbandoningTheGroup()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_LATE_PEER_REPLAY");
        if (string.IsNullOrEmpty(path)) return;
        using var report = JsonDocument.Parse(File.ReadAllBytes(path));
        var root = report.RootElement;
        var finalFlip = root.GetProperty("flipTiming").EnumerateArray().Last(flip => flip.GetProperty("Level").GetInt32() == 4);
        var releasedAt = finalFlip.GetProperty("ReceiptMs").GetDouble();
        var group = new HashSet<int> { 24, 26, 33 };
        var frames = root.GetProperty("observed").EnumerateArray().Where(frame =>
            frame.GetProperty("Level").ValueKind == JsonValueKind.Number && frame.GetProperty("Level").GetInt32() == 4)
            .Select(frame => new W101ConjurationMatch.BoardFrame(new(frame.GetProperty("Board").GetProperty("Stamp").GetDouble(),
                frame.GetProperty("Board").GetProperty("Slots").EnumerateArray().Select(slot => slot.GetInt32()).ToArray()),
                frame.GetProperty("Score").GetInt32(), 4)).Where(frame => frame.Stamp > releasedAt).Take(5).ToArray();

        Assert.Equal(5, frames.Length);
        Assert.All(frames[..^1], frame => Assert.False(W101ConjurationMatch.NeedsPeerClearSample(frame, group, 4, 4704)));
        Assert.True(W101ConjurationMatch.NeedsPeerClearSample(frames[^1], group, 4, 4704));
        Assert.False(W101ConjurationMatch.NeedsPeerClearSample(frames[^1], group, 4, 4919));
    }

    [Fact]
    public void RetainedProbeRequiresTwoMatchingFramesWithOnlyTheOwnedFaceOpen()
    {
        var active = new HashSet<int>([0, 1, 2]);
        W101ConjurationMatch.BoardFrame Frame(double stamp, int a, int b, int c) =>
            new(new(stamp, [a, b, c], [[2], [3], [4]]), 160, 1);
        bool Same(byte[] left, byte[] right) => left.AsSpan().SequenceEqual(right);
        var first = Frame(30, 1, -1, 1);
        var second = Frame(110, 1, -1, 1);
        Assert.Equal(new byte[] { 3 }, W101ConjurationMatch.ConfirmLoneProbeFace(first, second, active, 1, 1, 160, Same));
        Assert.Null(W101ConjurationMatch.ConfirmLoneProbeFace(first, second, active, 0, 1, 160, Same));
        Assert.Null(W101ConjurationMatch.ConfirmLoneProbeFace(first, Frame(120, -1, -1, 1), active, 1, 1, 160, Same));
        Assert.Null(W101ConjurationMatch.ConfirmLoneProbeFace(first, second with { Score = 170 }, active, 1, 1, 160, Same));
        Assert.Null(W101ConjurationMatch.ConfirmLoneProbeFace(first, Frame(800, 1, -1, 1), active, 1, 1, 160, Same));
    }

    [Fact]
    public void SavedProbeStallLeavesAnOwnedFaceAndStillHasCardsToTry()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_LONE_REVEAL_REPLAY");
        if (string.IsNullOrWhiteSpace(path)) return;
        using var report = JsonDocument.Parse(File.ReadAllBytes(path));
        var root = report.RootElement;
        var probes = root.GetProperty("probes").EnumerateArray().ToArray();
        var clicked = probes[^1].GetProperty("slot").GetInt32();
        var released = root.GetProperty("flipTiming").EnumerateArray().Last().GetProperty("ReceiptMs").GetDouble();
        var active = new HashSet<int>([23, 25, 30, 31, 32]);
        var loaded = root.GetProperty("observed").EnumerateArray().Where(frame =>
            frame.GetProperty("Level").ValueKind == JsonValueKind.Number && frame.GetProperty("Level").GetInt32() == 1 &&
            frame.GetProperty("Score").ValueKind == JsonValueKind.Number && frame.GetProperty("Score").GetInt32() == 160)
            .Select(frame => frame.GetProperty("Board")).Select(board => new W101ConjurationMatch.BoardFrame(new(
                board.GetProperty("Stamp").GetDouble(), board.GetProperty("Slots").EnumerateArray().Select(slot => slot.GetInt32()).ToArray()), 160, 1))
            .Where(frame => frame.Stamp >= released).ToArray();
        var eligible = loaded.Where(frame => W101ConjurationMatch.IsLoneProbeFace(frame, active, clicked, 1, 160)).ToArray();
        Assert.True(eligible.Length >= 2);
        var used = probes.Select(probe => probe.GetProperty("slot").GetInt32()).ToHashSet();
        var plan = new W101ConjurationMatch.StudyPlan([.. active], [], active.ToDictionary(slot => slot,
            _ => Array.Empty<W101ConjurationMatch.FaceEvidence>()));
        Assert.Equal(25, W101ConjurationMatch.SelectProbeSlot(plan, active, eligible[0].Slots, used));
    }

    [Fact]
    public async Task SavedPreviewReadRetainsThePlayWindowBeforeTheNextFlash()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_PREVIEW_RACE_REPLAY");
        if (string.IsNullOrWhiteSpace(path)) return;
        using var report = JsonDocument.Parse(File.ReadAllBytes(path));
        var frames = report.RootElement.GetProperty("observed").EnumerateArray().Take(16).Select(frame =>
        {
            var board = frame.GetProperty("Board");
            return new W101ConjurationMatch.BoardFrame(new(board.GetProperty("Stamp").GetDouble(),
                board.GetProperty("Slots").EnumerateArray().Select(slot => slot.GetInt32()).ToArray()), 0, 1);
        }).ToArray();
        var consumed = 0;
        var result = await W101ConjurationMatch.RecoverStudyAsync(1, 42, frames[0].Stamp - 1,
            _ => Task.FromResult<W101ConjurationMatch.BoardFrame?>(frames[consumed++]),
            () => consumed < frames.Length, _ => true, _ => { });
        var plan = Assert.IsType<W101ConjurationMatch.StudyPlan>(result.Plan);
        Assert.Equal(9, plan.Active.Length);
        Assert.Same(frames[consumed - 1], result.ReadyBoard);
        Assert.All(plan.Active, slot => Assert.Equal(1, result.ReadyBoard!.Slots[slot]));
        Assert.Contains(plan.Active, slot => frames[consumed].Slots[slot] != 1);
    }

    [Fact]
    public void SavedFlashChangesOnlyTheSlotsWhoseArtworkMoved()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_PREVIEW_RACE_REPLAY");
        var library = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_MATCH_LIBRARY");
        var profile = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_MATCH_PROFILE");
        if (string.IsNullOrWhiteSpace(path) || string.IsNullOrWhiteSpace(library) || string.IsNullOrWhiteSpace(profile)) return;
        var directory = Path.GetDirectoryName(path)!;
        using var before = new Bitmap(Path.Combine(directory, "conjuration-match-13.png"));
        using var after = new Bitmap(Path.Combine(directory, "conjuration-match-14.png"));
        using var matcher = W101ConjurationMatch.Load(library, profile);
        matcher.Inspect(before, 50, fullGrid: true);
        matcher.Inspect(before, 100, fullGrid: true);
        var changed = matcher.Inspect(after, 150, fullGrid: true).ChangedSlots;
        Assert.NotNull(changed);
        Assert.Contains(30, changed);
        Assert.DoesNotContain(0, changed);
        Assert.Empty(matcher.Inspect(after, 200, fullGrid: true).ChangedSlots!);
    }

    [Fact]
    public async Task SavedLevelTwoWaitsThroughTheLongRowPreview()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_LEVEL_TWO_PREVIEW");
        if (string.IsNullOrWhiteSpace(path)) return;
        using var report = JsonDocument.Parse(File.ReadAllBytes(path));
        var frames = report.RootElement.GetProperty("observed").EnumerateArray().Where(frame =>
            frame.GetProperty("Level").ValueKind == JsonValueKind.Number && frame.GetProperty("Level").GetInt32() == 2)
            .Select(frame => frame.GetProperty("Board")).Select(board => new W101ConjurationMatch.BoardFrame(new(
                board.GetProperty("Stamp").GetDouble(), board.GetProperty("Slots").EnumerateArray().Select(slot => slot.GetInt32()).ToArray()), 81, 2)).ToArray();
        var consumed = 0;
        var after = frames[0].Stamp - 1;
        Task<(W101ConjurationMatch.StudyPlan? Plan, W101ConjurationMatch.BoardFrame? Boundary, W101ConjurationMatch.BoardFrame? ReadyBoard)> Replay(int samples) =>
            W101ConjurationMatch.RecoverStudyAsync(2, 42, after,
                _ => Task.FromResult<W101ConjurationMatch.BoardFrame?>(frames[consumed++]), () => consumed < frames.Length,
                _ => true, _ => { }, maximumSamples: samples);
        Assert.Null((await Replay(16)).ReadyBoard);
        consumed = 0;
        var recovered = await Replay(128);
        var plan = Assert.IsType<W101ConjurationMatch.StudyPlan>(recovered.Plan);
        Assert.Equal(12, plan.Active.Length);
        Assert.InRange(recovered.ReadyBoard!.Stamp - after, 20_000, 24_000);
    }

    [Theory]
    [InlineData(.4, .9, false)]
    [InlineData(.9, 1.0, true)]
    [InlineData(2.1, 2.99, false)]
    [InlineData(2.9, 3.0, true)]
    public void RefillRequiresAnotherUsableBottle(double before, double after, bool expected)
    {
        var baseline = new W101PotionSnapshot(W101QuestConversationTests.Target, 100, before, 4, VisitId: "visit");
        var result = baseline with { Charge = after, ObservedUtcTicks = 200 };
        Assert.Equal(expected, W101ConjurationRefill.HasNewUsablePotion(baseline, result));
        Assert.False(W101ConjurationRefill.HasNewUsablePotion(baseline, result with { ObservedUtcTicks = 100 }));
        Assert.False(W101ConjurationRefill.HasNewUsablePotion(baseline, result with { WizardId = "different" }));
        Assert.False(W101ConjurationRefill.HasNewUsablePotion(baseline, result with { Source = "other-reader" }));
    }

    [Fact]
    public void PartialBottleEvidenceOnlySuppliesAResultLowerBound()
    {
        var four = new W101PotionSnapshot(W101QuestConversationTests.Target, 300, 4, 4, VisitId: "same-visit");
        var partial = four with { ObservedUtcTicks = 200, Charge = 3, Capacity = null, Exact = false };
        var zero = four with { ObservedUtcTicks = 100, Charge = 0 };
        Assert.False(W101ConjurationRefill.HasNewUsablePotion(partial, four));
        Assert.True(W101ConjurationRefill.HasNewUsablePotion(zero, partial));
        Assert.False(W101ConjurationRefill.HasNewUsablePotion(zero, partial with { VisitId = "different-visit" }));
    }

    [Theory]
    [InlineData(2, 3, 927, false)]
    [InlineData(2, 3, 2027, true)]
    [InlineData(3, 4, 1600, true)]
    public void RefillClosingPolicyUsesKnownScoreOrTheBoundedNextLevel(int level, int observedLevel, int score, bool expected)
    {
        Assert.Equal(expected, W101ConjurationMatch.ShouldStopAtLevel(W101ConjurationRefill.StopLevel, level, 0,
            observedLevel, score, W101ConjurationRefill.LastVerifiedRefillScore, W101ConjurationRefill.MaximumCloseLevel));
    }

    [Fact]
    public void RetainedTiltedPurpleBottleIsExactZeroUsableWithVisibleCharge()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_PARTIAL_HUD");
        if (string.IsNullOrWhiteSpace(path)) return;
        using var image = new Bitmap(path);
        Assert.Equal(new W101ConjurationRefill.TinyHudEvidence(0, true, true), W101ConjurationRefill.ReadTinyHud(image));
        using (var graphics = Graphics.FromImage(image)) graphics.FillRectangle(Brushes.Black, 326, 1278, 45, 66);
        Assert.Equal(new W101ConjurationRefill.TinyHudEvidence(0, false, true), W101ConjurationRefill.ReadTinyHud(image));
    }

    [Theory]
    [InlineData(3, 2, 1826, "Score: 1827 Level: 3", true)]
    [InlineData(3, 2, 1826, "Score: 1826 Level: 2", false)]
    [InlineData(3, 2, 1826, "Score: 1 Level: 3", false)]
    [InlineData(3, 1, 531, "Score: 1827 Level: 3", false)]
    [InlineData(null, 2, 1826, "Score: 1827 Level: 3", false)]
    public void OnlyQuickRefillStopsAtTheObservedLevelThreeBoundary(int? stop, int level, int score, string footer,
        bool expected)
    {
        var observed = W101ConjurationMatch.ParseScore(footer);
        Assert.Equal(expected, W101ConjurationMatch.ShouldStopAtLevel(stop, level, score, observed.Level, observed.Score));
    }

    [Fact]
    public void ReplaysTheRecordedFullBottleBarWhenSupplied()
    {
        var path = Environment.GetEnvironmentVariable("MAELSTROM_QUICK_REFILL_HUD_FRAME");
        if (string.IsNullOrEmpty(path)) return;
        using var image = new Bitmap(path);
        Assert.Equal(4, W101ConjurationRefill.ReadUsableTinyHud(image));
        using var differentHud = new Bitmap(image.Width, image.Height);
        Assert.Null(W101ConjurationRefill.ReadUsableTinyHud(differentHud));
    }

    [Theory]
    [InlineData(0)]
    [InlineData(5)]
    [InlineData(10)]
    public void EmptyBottleBarNeedsAllFourVisibleTiltedBottles(int frame)
    {
        var folder = Environment.GetEnvironmentVariable("MAELSTROM_QUICK_REFILL_EMPTY_REPLAY");
        if (string.IsNullOrEmpty(folder)) return;
        using var image = new Bitmap(Path.Combine(folder, $"frame-{frame:D4}.png"));
        Assert.Equal(0, W101ConjurationRefill.ReadUsableTinyHud(image));
        using (var graphics = Graphics.FromImage(image)) graphics.FillRectangle(Brushes.Black, 326, 1278, 45, 66);
        Assert.Null(W101ConjurationRefill.ReadUsableTinyHud(image));
    }

    [Theory]
    [InlineData("conjuration-rust-20261120-204350", "be70147295414681a16b638906fa20df", 2, 3)]
    [InlineData("conjuration-rust-20261120-205210", "f71749982d7a4664ba55ec6a4b76ab02", 3, 4)]
    public void ReplaysBottleGainsFromTwoRecordedConjurationVisits(string visit, string operation, int before, int after)
    {
        var replayRoot = Environment.GetEnvironmentVariable("MAELSTROM_CONJURATION_REFILL_REPLAYS");
        if (string.IsNullOrEmpty(replayRoot)) return;
        var directory = Path.Combine(replayRoot, visit, "data", "operations", operation);
        using var atSigil = new Bitmap(Path.Combine(directory, "before-open.bmp"));
        using var afterIdle = new Bitmap(Path.Combine(directory, "after-idle.bmp"));
        Assert.Equal(new W101ConjurationRefill.TinyHudEvidence(before, true), W101ConjurationRefill.ReadTinyHud(atSigil));
        Assert.Equal(new W101ConjurationRefill.TinyHudEvidence(after, true), W101ConjurationRefill.ReadTinyHud(afterIdle));
        using (var graphics = Graphics.FromImage(atSigil)) graphics.FillRectangle(Brushes.Black, 326, 1278, 45, 66);
        Assert.Equal(new W101ConjurationRefill.TinyHudEvidence(before, false), W101ConjurationRefill.ReadTinyHud(atSigil));
    }

    [Theory]
    [InlineData("Score: O Level: 1", 0, 1)]
    [InlineData("Score: 250 Level: 1", 250, 1)]
    [InlineData("Score: 2O0 Level: 1", 200, 1)]
    [InlineData("Score: I 1,149 Level: 7", 11149, 7)]
    [InlineData("Score: 19575 Level: 1O", 19575, 10)]
    [InlineData("Level: 35", null, 35)]
    [InlineData("Score: 300 Level: 0", null, null)]
    [InlineData("High Score: 250 Level: 1", null, null)]
    public void InterpretsZeroOnlyInTheAnchoredBoardFooter(string footer, int? score, int? level)
    {
        Assert.Equal((score, level), W101ConjurationMatch.ParseScore(footer));
    }

    [Fact]
    public void LevelThirtyFiveContinuesFromTwoClearedBoardReadsWithoutInventingAScore()
    {
        var active = Enumerable.Range(0, 42).ToHashSet();
        HashSet<int> selected = [0, 23, 35];
        var slots = active.Select(slot => selected.Contains(slot) ? 0 : 1).ToArray();
        W101ConjurationMatch.BoardFrame before = new(new(505.5, slots), null, 35);
        W101ConjurationMatch.BoardFrame after = new(new(755.5, slots), null, 35);
        bool Confirm(W101ConjurationMatch.BoardFrame frame) =>
            W101ConjurationMatch.ConfirmsBoardClear(before, frame, selected, active, 35);

        Assert.True(Confirm(after));
        Assert.Null(after.Score);
        Assert.False(Confirm(before));
        Assert.False(Confirm(after with { Level = 36 }));
        Assert.True(Confirm(after with { Score = 111099 }));
        Assert.False(Confirm(after with { Result = true }));
        var stillRevealed = (int[])slots.Clone();
        stillRevealed[23] = -1;
        Assert.False(Confirm(after with { Board = new(755.5, stillRevealed) }));
    }

    [Fact]
    public void NextRoundCanBeVerifiedFromFreshBoardReadsWithoutScore()
    {
        W101ConjurationMatch.BoardFrame first = new(new(100, [1, -1, 1]), null, 36);
        W101ConjurationMatch.BoardFrame second = new(new(210, [1, 1, 1]), null, 36);
        Assert.True(W101ConjurationMatch.ConfirmsNextRound(35, first, second));
        Assert.False(W101ConjurationMatch.ConfirmsNextRound(35, first, first));
        Assert.False(W101ConjurationMatch.ConfirmsNextRound(35, first, second with { Level = 35 }));
        Assert.False(W101ConjurationMatch.ConfirmsNextRound(35, first, second with { Board = new(210, [0, 0, 0]) }));
    }

    [Fact]
    public void FindsOneRepeatedPairWhenAnotherIdentityOccursThreeTimes()
    {
        var preview = new[] { 2, 3, 3, 2, 1, 1, 1, 3, 1 };

        Assert.Equal((0, 3, 2), W101ConjurationMatch.SelectPair([new(10, preview), new(110, preview)]));
    }

    [Fact]
    public void AStableRevealCanSpanSeveralFastFramesWithoutBridgingAContradiction()
    {
        int[] steady = [2, 1, 1, 2, 1, 1, 1, 1, 1];
        int[] inconsistent = [3, 1, 1, 2, 1, 1, 1, 1, 1];
        Assert.Equal((0, 3, 2), W101ConjurationMatch.SelectPair(
            [new(10, steady), new(27, steady), new(44, steady), new(61, steady)]));
        Assert.Null(W101ConjurationMatch.SelectPair(
            [new(10, steady), new(27, inconsistent), new(44, steady), new(61, steady)]));
    }

    [Theory]
    [InlineData(40)]
    [InlineData(780)]
    [InlineData(0)]
    public void RejectsUnstableOrOutOfOrderPreview(double second)
    {
        var preview = new[] { 2, 1, 1, 2, 1, 1, 1, 1, 1 };

        Assert.Null(W101ConjurationMatch.SelectPair([new(10, preview), new(second, preview)]));
    }

    [Fact]
    public void RejectsMissingSlotsAndConflictingStableIdentities()
    {
        var first = new[] { 2, 1, 1, 2, 1, 1, 1, 1, 1 };
        var missing = new[] { 2, 1, 1, 2, 1, 1, 1, 1, -1 };
        var changed = new[] { 3, 1, 1, 2, 1, 1, 1, 1, 1 };

        Assert.Null(W101ConjurationMatch.SelectPair([new(10, missing), new(110, missing)]));
        Assert.Null(W101ConjurationMatch.SelectPair(
            [new(10, first), new(110, first), new(210, changed), new(310, changed)]));
    }

    [Fact]
    public void LearnsAnUnlabeledGroupFromSeparatelyRevealedRows()
    {
        var hidden = Enumerable.Repeat(1, 9).ToArray();
        byte[] art = [4, 5, 6, 5, 4, 6, 6, 5, 4];
        var preview = new List<W101ConjurationMatch.PreviewFrame>();
        for (int row = 0; row < 3; row++)
        {
            var labels = hidden.Select((label, slot) => slot / 3 == row ? -1 : label).ToArray();
            var pixels = art.Select((face, slot) => new byte[] { slot / 3 == row ? face : (byte)1 }).ToArray();
            preview.Add(new(100 + row * 200, labels, pixels));
            preview.Add(new(200 + row * 200, labels, pixels));
        }

        var group = W101ConjurationMatch.SelectAppearanceGroup(preview, (a, b) => a.SequenceEqual(b));

        Assert.NotNull(group);
        Assert.Equal([0, 4, 8], group.Slots);
        Assert.Null(W101ConjurationMatch.SelectAppearanceGroup(preview.Take(4).ToArray(), (a, b) => a.SequenceEqual(b)));
        var all = W101ConjurationMatch.SelectAppearanceGroups(preview, 9,
            (a, b) => a.SequenceEqual(b), (a, b) => a.SequenceEqual(b), requireAll: true);
        Assert.Equal(3, all.Count);
        Assert.Equal(9, all.SelectMany(match => match.Slots).Distinct().Count());
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void FastArtworkSamplesRequireContinuityThroughTheWholeReveal(bool interrupted)
    {
        int[] hidden = [1, 1, 1, 1, 1, 1, 1, 1, 1];
        int[] showing = [-1, -1, 1, 1, 1, 1, 1, 1, 1];
        byte[][] backs = hidden.Select(_ => new byte[] { 1 }).ToArray();
        byte[][] faces = [[7], [7], [1], [1], [1], [1], [1], [1], [1]];
        byte[][] alternate = [[6], [7], [1], [1], [1], [1], [1], [1], [1]];
        W101ConjurationMatch.PreviewFrame[] frames =
        [
            new(0, hidden, backs), new(51, hidden, backs),
            new(100, showing, faces), new(117, showing, interrupted ? alternate : faces),
            new(134, showing, faces), new(151, showing, faces)
        ];
        var plan = Assert.IsType<W101ConjurationMatch.StudyPlan>(W101ConjurationMatch.BuildStudyPlan(frames, 9,
            (a, b) => a.SequenceEqual(b), (a, b) => a.SequenceEqual(b), permitUnresolved: true));
        Assert.Equal(!interrupted, plan.Groups.Count == 1);
        Assert.Single(plan.Candidates[1]);
        Assert.Equal(1, plan.Candidates[1][0].Votes);
    }

    [Fact]
    public void LearnsTheLargerBoardAndKeepsEmptyTilesOutOfActions()
    {
        int[] active = [9, 10, 11, 16, 17, 18, 23, 24, 25, 30, 31, 32];
        byte[] art = [7, 8, 9, 10, 11, 10, 9, 7, 8, 7, 11, 8];
        var frames = new List<W101ConjurationMatch.PreviewFrame>();
        for (var row = 0; row < 4; row++)
        {
            var labels = new int[42];
            var pixels = Enumerable.Range(0, 42).Select(_ => new byte[] { 0 }).ToArray();
            for (var index = 0; index < active.Length; index++)
            {
                var showing = index / 3 == row;
                labels[active[index]] = showing ? -1 : 1;
                pixels[active[index]][0] = showing ? art[index] : (byte)1;
            }
            frames.Add(new(row * 200 + 10, labels, pixels));
            frames.Add(new(row * 200 + 110, labels, pixels));
        }

        var all = W101ConjurationMatch.SelectAppearanceGroups(frames, 42,
            (a, b) => a.SequenceEqual(b), (a, b) => a.SequenceEqual(b), requireAll: true);

        Assert.Equal(5, all.Count);
        Assert.Equal(active, all.SelectMany(group => group.Slots).Order().ToArray());
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void FullGridClassifiesEachUnorderedArtworkPairExactlyOnce(bool everyArtworkUnique)
    {
        const int slots = 42;
        var frames = new List<W101ConjurationMatch.PreviewFrame>();
        for (var row = 0; row < 6; row++)
        {
            var codes = new int[slots];
            var patches = new byte[slots][];
            for (var slot = 0; slot < slots; slot++)
            {
                var showing = slot / 7 == row;
                codes[slot] = showing ? -1 : 1;
                patches[slot] = [(byte)(showing ? (everyArtworkUnique ? slot : slot % 21) + 2 : 1)];
            }
            frames.Add(new(row * 200 + 10, codes, patches));
            frames.Add(new(row * 200 + 110, codes, patches));
        }
        var comparisons = 0;

        var groups = W101ConjurationMatch.SelectAppearanceGroups(frames, slots, (a, b) => a.SequenceEqual(b),
            (a, b) =>
            {
                comparisons++;
                return a.SequenceEqual(b);
            }, requireAll: true);

        Assert.Equal(slots * (slots - 1) / 2, comparisons);
        Assert.Equal(everyArtworkUnique ? 0 : 21, groups.Count);
        if (!everyArtworkUnique) Assert.Equal(slots, groups.SelectMany(group => group.Slots).Distinct().Count());
    }

    [Fact]
    public void DeducesOnlyTwoRemainingBacksAfterAVerifiedMatch()
    {
        int[] visible = [0, 1, 0, 1, 1];
        Assert.Null(W101ConjurationMatch.DeduceFinalPair([1, 3], visible, 0));
        Assert.Null(W101ConjurationMatch.DeduceFinalPair([1, 2], visible, 2));
        Assert.Null(W101ConjurationMatch.DeduceFinalPair([1, 3, 4], visible, 2));

        var inferred = W101ConjurationMatch.DeduceFinalPair([3, 1], visible, 2);
        Assert.NotNull(inferred);
        Assert.True(inferred.Deduced);
        Assert.Equal([1, 3], inferred.Slots);
    }

    [Fact]
    public void RanksRemainingPossibilitiesFromEvidenceAndWithholdsTies()
    {
        var candidates = new Dictionary<int, W101ConjurationMatch.FaceEvidence[]>
        {
            [0] = [new([4], 3), new([5], 3)],
            [1] = [new([4], 3)],
            [2] = [new([5], 3)]
        };
        var plan = new W101ConjurationMatch.StudyPlan([0, 1, 2], [], candidates);
        int[] visible = [1, 1, 1];
        Assert.Null(W101ConjurationMatch.RankRemainingGroup(plan, [0, 1, 2], visible, (a, b) => a.SequenceEqual(b)));
        candidates[2] = [new([5], 1)];

        var likely = W101ConjurationMatch.RankRemainingGroup(plan, [0, 1, 2], visible, (a, b) => a.SequenceEqual(b));
        Assert.NotNull(likely);
        Assert.True(likely.Hypothesis);
        Assert.Equal([0, 1], likely.Slots);
        var alternative = Assert.IsType<W101ConjurationMatch.MatchGroup>(
            W101ConjurationMatch.RankRemainingGroup(plan, [0, 1, 2], visible, (a, b) => a.SequenceEqual(b), [[1, 0]]));
        Assert.Equal([0, 2], alternative.Slots);
    }

    [Fact]
    public void ScoreIncreaseAloneDoesNotCreditADelayedBonusAsAMatch()
    {
        Assert.False(W101ConjurationMatch.VerifiedMatchScore(1, 90, 1, 115, 2, 7, cleared: false));
        Assert.True(W101ConjurationMatch.VerifiedMatchScore(1, 115, 1, 235, 2, 7, cleared: true));
        Assert.False(W101ConjurationMatch.VerifiedMatchScore(1, 115, 2, 235, 2, 7, cleared: true));
        Assert.True(W101ConjurationMatch.VerifiedMatchScore(1, 115, 2, 235, 2, 2, cleared: false));
    }

    [Fact]
    public void RecognizesTheNextLevelEvenWhileRecoveringAnUnresolvedBoard()
    {
        Assert.True(W101ConjurationMatch.IsNextLevel(9, 18833, 10, 19575));
        Assert.False(W101ConjurationMatch.IsNextLevel(9, 18833, 9, 19573));
        Assert.False(W101ConjurationMatch.IsNextLevel(9, 18833, 10, 600));
        Assert.False(W101ConjurationMatch.IsNextLevel(9, 18833, 11, 19575));
    }

    [Fact]
    public void ContinuesAnIncompleteGroupOnlyWithASingleRemainderOrWinningEvidence()
    {
        var candidates = new Dictionary<int, W101ConjurationMatch.FaceEvidence[]>
        {
            [2] = [new([8], 5)],
            [3] = [new([8], 2)],
            [4] = []
        };
        var plan = new W101ConjurationMatch.StudyPlan([2, 3, 4], [], candidates);
        bool Similar(byte[] first, byte[] second) => first.SequenceEqual(second);

        Assert.Equal(2, W101ConjurationMatch.FindMatchContinuation(plan, [2, 3, 4], [8], Similar, false));
        Assert.Equal(4, W101ConjurationMatch.FindMatchContinuation(plan, [4], [8], Similar, true));
        Assert.Null(W101ConjurationMatch.FindMatchContinuation(plan, [4], [8], Similar, false));
        candidates[3] = [new([8], 5)];
        Assert.Equal(2, W101ConjurationMatch.FindMatchContinuation(plan, [2, 3, 4], [8], Similar, false));
        candidates[3] = [new([9], 5)];
        Assert.Null(W101ConjurationMatch.FindMatchContinuation(plan, [2, 3, 4], [8, 9],
            (a, b) => a.Intersect(b).Any(), false));
    }

    [Fact]
    public void ARecoveryProbePrefersAnUnseenBackAndNeverRepeatsABlindChoice()
    {
        var candidates = new Dictionary<int, W101ConjurationMatch.FaceEvidence[]>
        {
            [0] = [],
            [1] = [new([5], 4)],
            [2] = [],
            [3] = []
        };
        var plan = new W101ConjurationMatch.StudyPlan([0, 1, 2, 3], [], candidates);
        int[] slots = [0, 1, 1, -1];
        HashSet<int> probed = [];

        Assert.Equal(2, W101ConjurationMatch.SelectProbeSlot(plan, [0, 1, 2, 3], slots, probed));
        probed.Add(2);
        Assert.Equal(1, W101ConjurationMatch.SelectProbeSlot(plan, [0, 1, 2, 3], slots, probed));
        probed.Add(1);
        Assert.Null(W101ConjurationMatch.SelectProbeSlot(plan, [0, 1, 2, 3], slots, probed));
    }
}
