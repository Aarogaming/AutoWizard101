using System.Drawing;
using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

[Collection("Dodge input")]
public sealed class W101DuelingDiegoPlayTests
{
    [Fact]
    public void ConfirmsNearBarrelBeforeJumpAndDoesNotDoubleJump()
    {
        var near = new W101DuelingDiegoSprites.Detection("Barrel", new Rectangle(181, 174, 37, 47));
        var far = near with { Bounds = new Rectangle(268, 174, 37, 47) };
        Assert.True(W101DuelingDiegoPlay.WithinLead(near, null, 0));
        Assert.False(W101DuelingDiegoPlay.WithinLead(far, near, 40));
        Assert.Null(W101DuelingDiegoPlay.Choose(near, false, true, false, 0));
        Assert.Null(W101DuelingDiegoPlay.Choose(near, true, false, false, 0));
        Assert.Equal(new W101DuelingDiegoPlay.Move("SPACE", 135, true), W101DuelingDiegoPlay.Choose(near, true, true, false, 0));
        Assert.Equal("RIGHT", W101DuelingDiegoPlay.Choose(near, true, false, true, 0)?.Key);
    }

    [Fact]
    public void DeckArrowRequiresFreshClosingMotionBeforeAJump()
    {
        var arrow = new W101DuelingDiegoSprites.Detection("Arrow", new Rectangle(278, 193, 22, 12));
        W101DuelingDiegoSprites.Detection At(int x, int y = 193) => arrow with { Bounds = new(x, y, 22, 12) };
        var track = new W101DuelingDiegoPlay.DeckArrowApproach();
        Assert.False(track.Observe(arrow, 10));
        Assert.False(track.Observe(At(258), 70));
        Assert.False(track.Observe(At(270), 125));
        Assert.False(track.Observe(At(230, 199), 185));
        Assert.False(track.Observe(At(215), 370));
        var imminent = At(193);
        Assert.True(track.Observe(imminent, 425));
        Assert.Equal(new W101DuelingDiegoPlay.Move("SPACE", 135, true), W101DuelingDiegoPlay.Choose(imminent, true, true, false, 0));
        Assert.Null(W101DuelingDiegoPlay.Choose(imminent, true, false, false, 0));
        Assert.Equal("RIGHT", W101DuelingDiegoPlay.Choose(imminent, true, true, true, 0)?.Key);
    }

    [Fact]
    public void DeckArrowOpensJumpFromTrackedDeckFramesBeforeTheDropout()
    {
        var track = new W101DuelingDiegoPlay.DeckArrowApproach();
        var sample = new W101DuelingDiegoSprites.Detection("Arrow", new(278, 193, 22, 12));
        Assert.False(track.Observe(sample, 0));
        Assert.True(track.Observe(sample with { Bounds = new(237, 193, 22, 12) }, 134));
        Assert.False(track.Observe(sample with { Bounds = new(172, 193, 22, 12) }, 339));
    }

    [Fact]
    public void CloseShotRequiresTheFirstFullArrowOutlineAndAnArcherBehindIt()
    {
        var arrow = new W101DuelingDiegoSprites.Detection("Arrow", new(158, 193, 22, 12), FromArrowOutline: true);
        var archer = new W101DuelingDiegoSprites.Detection("DeckArcher", new(185, 180, 33, 38));
        var track = new W101DuelingDiegoPlay.DeckArrowApproach();
        Assert.True(track.Observe(arrow, 0, archer));
        Assert.True(track.CloseShot);
        Assert.False(track.Observe(arrow, 66, archer));
        Assert.False(track.CloseShot);
        Assert.False(track.Observe(arrow with { FromArrowOutline = false }, 250, archer));
        Assert.False(track.Observe(arrow, 450));
        Assert.False(track.Observe(arrow with { Bounds = new(139, 193, 22, 12) }, 650, archer));
        Assert.False(track.Observe(arrow, 850, archer with { Bounds = new(290, 180, 33, 38) }));
    }

    [Fact]
    public void ReadsTheCloseArcherInASavedFiringPoseWithoutAMatchingTemplate()
    {
        var root = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_NATIVE_FIXTURES");
        if (string.IsNullOrWhiteSpace(root)) return;
        var run = Path.Combine(root, "run-080706", "data", "operations", "e851df259b094de983ffd2c288434d30");
        using var sprites = new W101DuelingDiegoSprites(Path.Combine(root, "shield-pack", "diego.json"));
        using var firing = new Bitmap(Path.Combine(run, "diego-swing-034.jpg"));
        var subjects = sprites.Read(firing, right: 345);
        var arrow = Assert.Single(subjects, seen => seen.FromArrowOutline);
        Assert.Contains(subjects, seen => seen.Label == "DeckArcher");
        var archer = Assert.IsType<W101DuelingDiegoSprites.Detection>(sprites.ReadArcherBehind(arrow));
        Assert.InRange(archer.Bounds.Left, 182, 201);
        var track = new W101DuelingDiegoPlay.DeckArrowApproach();
        Assert.True(track.Observe(arrow, 0, archer));
        Assert.True(track.CloseShot);

        using var missing = new Bitmap(firing);
        using (var graphics = Graphics.FromImage(missing))
            graphics.FillRectangle(Brushes.Black, 193, 184, 22, 7);
        sprites.Read(missing, right: 345);
        Assert.Null(sprites.ReadArcherBehind(arrow));
    }

    [Fact]
    public void BowPoseCanBeTrackedBeforeAnArrowAndKeepsTheShieldDistinct()
    {
        var root = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_NATIVE_FIXTURES");
        if (string.IsNullOrWhiteSpace(root)) return;
        using var sprites = new W101DuelingDiegoSprites(Path.Combine(root, "shield-pack", "diego.json"));
        var close = Path.Combine(root, "run-081714", "data", "operations", "134162ae324f4ae6b669b49bf9f8e962");
        using var beforeShot = new Bitmap(Path.Combine(close, "diego-swing-035.jpg"));
        var bowman = Assert.Single(sprites.Read(beforeShot, right: 345), seen => seen.Label == "DeckArcher");
        Assert.InRange(bowman.Bounds.Left, 158, 180);
        Assert.True(W101DuelingDiegoPlay.WithinLead(bowman, null, 0));

        var shields = Path.Combine(root, "run-070445", "data", "operations", "fc2b285ced5b44a2be8c79b6c07191dc");
        using var guard = new Bitmap(Path.Combine(shields, "diego-arena-065.png"));
        var subjects = sprites.Read(guard, right: 345);
        Assert.Contains(subjects, seen => seen.Label == "ShieldHigh");
        Assert.DoesNotContain(subjects, seen => seen.Label == "DeckArcher");
    }

    [Fact]
    public void ArcherRangeHoldSurvivesOneMissButReleasesOnStaleOrChangedEvidence()
    {
        var archer = new W101DuelingDiegoSprites.Detection("DeckArcher", new(180, 181, 30, 39));
        var range = new W101DuelingDiegoPlay.DeckArcherRange();
        Assert.False(range.Observe(archer, false, 0));
        Assert.True(range.Observe(archer, true, 66));
        Assert.True(range.Observe(null, false, 133));
        Assert.True(range.Observe(archer with { Bounds = new(188, 181, 30, 39) }, false, 200));
        Assert.False(range.Observe(null, false, 227));

        Assert.True(range.Observe(archer, true, 300));
        Assert.False(range.Observe(archer with { Label = "ShieldLow" }, true, 366));
        Assert.False(range.Observe(null, false, 367));
        Assert.True(range.Observe(archer, true, 400));
        range.Clear();
        Assert.False(range.Observe(null, false, 466));
    }

    [Fact]
    public void ShieldCounterWaitsForReachAndRefreshesAfterTheGuardMoves()
    {
        var contact = new W101DuelingDiegoPlay.ShieldContact();
        var high = new W101DuelingDiegoSprites.Detection("ShieldHigh", new(189, 143, 45, 78));
        var near = high with { Bounds = new(168, 143, 45, 78) };
        var low = near with { Label = "ShieldLow" };

        Assert.False(contact.Observe(high, 0));
        Assert.False(contact.Observe(high, 60));
        Assert.False(contact.Observe(high, 120));
        Assert.True(contact.Observe(near, 180));
        Assert.False(contact.Observe(low, 235));
        Assert.False(contact.Observe(low, 291));
        Assert.True(contact.Observe(low, 348));
        Assert.False(contact.Observe(low with { Bounds = new(160, 143, 45, 78) }, 550));
        Assert.False(contact.Observe(low, 605));
        Assert.True(contact.Observe(low, 660));
        Assert.False(contact.Observe(null, 715));
        Assert.False(contact.Observe(low, 770));
    }

    [Theory]
    [InlineData("Captain", 1, "S")]
    [InlineData("ShieldHigh", 0, "D")]
    [InlineData("ShieldLow", 0, "A")]
    [InlineData("Enemy", 0, "S")]
    [InlineData("Enemy", 1, "S")]
    [InlineData("Enemy", 2, "A")]
    [InlineData("Enemy", 3, "D")]
    public void UsesObservedEnemyStance(string label, int attempts, string key)
    {
        var threat = new W101DuelingDiegoSprites.Detection(label, new Rectangle(157, 141, 43, 70));
        Assert.Equal(key, W101DuelingDiegoPlay.Choose(threat, true, true, false, attempts)?.Key);
        Assert.Null(W101DuelingDiegoPlay.Choose(threat, true, false, false, attempts));
    }

    [Fact]
    public void LeadsAnApproachingEnemyWithoutExtrapolatingAcrossStaleFrames()
    {
        var enemy = new W101DuelingDiegoSprites.Detection("Enemy", new Rectangle(202, 141, 43, 70));
        var prior = enemy with { Bounds = new Rectangle(218, 141, 43, 70) };
        Assert.False(W101DuelingDiegoPlay.WithinLead(enemy, null, 0));
        Assert.False(W101DuelingDiegoPlay.WithinLead(prior, enemy, 65));
        Assert.True(W101DuelingDiegoPlay.WithinLead(enemy, prior, 65));
        Assert.False(W101DuelingDiegoPlay.WithinLead(enemy, prior, 300));
    }

    [Fact]
    public void HoldsForwardAcrossRepeatedReadingsAndReleasesWhenTheyExpire()
    {
        var target = new GameWindow((nint)123, 1, 2, "test", "test");
        var sink = new ForwardSink();
        var receipts = new List<(double DownMs, double UpMs)>();
        var hold = new DodgeForwardHold(sink, () => true, target, new(480, 720),
            _ => Assert.Fail("The fake never fails release."), (down, up) => receipts.Add((down, up)));
        hold.Apply(true, 150, 100);
        hold.Apply(true, 200, 148);
        hold.Tick(199);
        Assert.True(hold.IsHeld);
        hold.Tick(201);
        Assert.False(hold.IsHeld);
        Assert.Equal(["down:RIGHT", "up:RIGHT"], sink.Keys);
        Assert.Equal((100d, 201d), Assert.Single(receipts));
    }

    [Fact]
    public void ReleasesBetweenBarrelsOnlyAfterClearingTheFirstAndBeforeLanding()
    {
        Assert.False(W101DuelingDiegoPlay.PauseBetweenBarrels(true, false, 205));
        Assert.False(W101DuelingDiegoPlay.PauseBetweenBarrels(true, true, 237));
        Assert.True(W101DuelingDiegoPlay.PauseBetweenBarrels(true, true, 205));
        Assert.False(W101DuelingDiegoPlay.PauseBetweenBarrels(false, true, 180));
        Assert.False(W101DuelingDiegoPlay.PauseBetweenBarrels(true, true, null));
    }

    private sealed class ForwardSink : IDodgeKeySink
    {
        internal List<string> Keys { get; } = [];
        public bool Ready(GameWindow target, Size expectedClientSize) => true;
        public bool StopRequested() => false;
        public bool MovementKeyHeld() => false;
        public void KeyDown(string key) => Keys.Add("down:" + key);
        public void KeyUp(string key) => Keys.Add("up:" + key);
    }

    [Theory]
    [InlineData(137, 36, "A")]
    [InlineData(175, 26, "S")]
    [InlineData(194, 26, "D")]
    public void MatchesBatHeight(int top, int height, string key)
    {
        var bat = new W101DuelingDiegoSprites.Detection("Bat", new Rectangle(149, top, 36, height));
        Assert.Equal(key, W101DuelingDiegoPlay.Choose(bat, true, true, false, 0)?.Key);
    }

    [Fact]
    public void GivesAnApproachingBatMoreLeadThanAStationaryOne()
    {
        var bat = new W101DuelingDiegoSprites.Detection("Bat", new Rectangle(234, 141, 33, 30));
        var prior = bat with { Bounds = new Rectangle(251, 141, 33, 30) };
        Assert.True(W101DuelingDiegoPlay.WithinLead(bat, prior, 70));
        Assert.False(W101DuelingDiegoPlay.WithinLead(bat, bat, 70));
        Assert.False(W101DuelingDiegoPlay.WithinLead(bat, prior, 320));
    }

    [Fact]
    public void GobblerCountsOnlyOneSparkPerDispatchedSwing()
    {
        var gobbler = new W101DuelingDiegoPlay.GobblerHits();
        var body = new Rectangle(170, 141, 48, 77);
        gobbler.MarkSwing(100);
        Assert.False(gobbler.Observe(body, 160, spark: true));
        Assert.False(gobbler.Observe(body, 180, spark: true));
        gobbler.MarkSwing(300);
        Assert.False(gobbler.Observe(body, 350, spark: false));
        Assert.False(gobbler.Observe(body, 365, spark: true));
        gobbler.MarkSwing(550);
        Assert.True(gobbler.Observe(body, 610, spark: true));
        Assert.False(gobbler.Observe(body with { X = 240 }, 660, spark: true));
    }

    [Fact]
    public void CaptainStabRequiresFreshContactThenRearmsAfterASeparation()
    {
        var captain = new W101DuelingDiegoSprites.Detection("Captain", new Rectangle(170, 138, 58, 81));
        var lifting = captain with { LiftingSword = true };
        var contact = new W101DuelingDiegoPlay.CaptainContact();
        Assert.False(contact.Observe(captain, 100));
        Assert.False(contact.Observe(captain, 125));
        Assert.True(contact.Observe(captain, 150));
        contact.MarkSent(150);
        Assert.False(contact.Observe(captain, 200));
        Assert.False(contact.Observe(lifting, 220));
        Assert.False(contact.Observe(captain, 270));
        Assert.False(contact.Observe(captain, 310));
        Assert.False(contact.Observe(captain with { Bounds = new(220, 138, 58, 81) }, 355));
        Assert.False(contact.Observe(captain, 395));
        Assert.False(contact.Observe(captain, 600));
        Assert.False(contact.Observe(captain, 1100));
        Assert.True(contact.Observe(captain, 1145));
        Assert.Equal(new W101DuelingDiegoPlay.Move("S", 129), W101DuelingDiegoPlay.Choose(captain, true, true, false, 4));
    }

    [Fact]
    public void CaptainCanStabDuringNextSwordCycleWithoutMovingOutOfContact()
    {
        var guard = new W101DuelingDiegoSprites.Detection("Captain", new Rectangle(170, 138, 58, 81));
        var lift = guard with { LiftingSword = true };
        var contact = new W101DuelingDiegoPlay.CaptainContact();
        Assert.False(contact.Observe(guard, 100));
        Assert.True(contact.Observe(guard, 150));
        // The lift may become visible before the key-up receipt is ready.
        Assert.False(contact.Observe(lift, 235));
        contact.MarkSent(165);
        for (var stamp = 300; stamp <= 1100; stamp += 100)
            Assert.False(contact.Observe(guard, stamp));
        Assert.False(contact.Observe(guard, 1200));
        Assert.True(contact.Observe(guard, 1255));
        contact.MarkSent(1295);
        Assert.False(contact.Observe(guard, 1350));
    }

    [Fact]
    public void CaptainConfirmedRecoilKeepsTheCadenceWhenTheLiftIsMissing()
    {
        var guard = new W101DuelingDiegoSprites.Detection("Captain", new Rectangle(170, 138, 58, 81));
        var contact = new W101DuelingDiegoPlay.CaptainContact();
        Assert.False(contact.Observe(guard, 100));
        Assert.True(contact.Observe(guard, 150));
        contact.MarkSent(200);
        Assert.False(contact.Observe(guard, 320, hitSpark: true));
        ObserveCaptainRecoil(contact, guard, 200);
        for (var stamp = 780; stamp <= 1180; stamp += 100)
            Assert.False(contact.Observe(guard, stamp));
        Assert.Equal(1, contact.FlashSignals);
        Assert.Equal(1, contact.HitSignals);
        Assert.False(contact.Observe(guard, 1220));
        Assert.False(contact.Observe(guard, 1320));
        Assert.True(contact.Observe(guard, 1350));
        contact.MarkSent(1395);
        Assert.False(contact.Observe(guard, 1450));
    }

    [Fact]
    public void CaptainFlashWithoutRecoilAllowsABoundedResetInsteadOfAnotherStab()
    {
        var guard = new W101DuelingDiegoSprites.Detection("Captain", new Rectangle(165, 138, 58, 81));
        var contact = new W101DuelingDiegoPlay.CaptainContact();
        Assert.False(contact.Observe(guard, 100));
        Assert.True(contact.Observe(guard, 150));
        contact.MarkSent(200);
        Assert.False(contact.Observe(guard, 450));
        Assert.False(contact.Observe(guard, 595, hitSpark: true));
        Assert.False(contact.Observe(guard with { Bounds = new(170, 138, 58, 81) }, 665, hitSpark: true));
        Assert.False(contact.Observe(guard, 735));
        Assert.Equal(1, contact.FlashSignals);
        Assert.Equal(0, contact.HitSignals);
        Assert.False(contact.NeedsBackstep(guard, 860));
        Assert.False(contact.NeedsBackstep(guard with { Bounds = new(149, 151, 67, 69) }, 880));
        Assert.True(contact.NeedsBackstep(guard, 880));
        contact.MarkBackstep(900);
        Assert.False(contact.NeedsBackstep(guard, 1080));
        Assert.True(contact.NeedsBackstep(guard, 1140));
        contact.MarkBackstep(1150);
        Assert.False(contact.NeedsBackstep(guard, 1380));
        Assert.False(contact.Observe(guard with { Bounds = new(186, 138, 58, 81) }, 1390));
        Assert.False(contact.Observe(guard, 1430));
        Assert.True(contact.Observe(guard, 1490));
    }

    private static void ObserveCaptainRecoil(W101DuelingDiegoPlay.CaptainContact contact,
        W101DuelingDiegoSprites.Detection guard, double down)
    {
        var recoiling = guard with
        {
            Bounds = new(guard.Bounds.Left + 13, guard.Bounds.Y, guard.Bounds.Width, guard.Bounds.Height)
        };
        Assert.False(contact.Observe(guard, down + 250));
        Assert.False(contact.Observe(guard, down + 395, hitSpark: true));
        Assert.False(contact.Observe(recoiling, down + 455));
        Assert.False(contact.Observe(recoiling, down + 510));
    }

    [Theory]
    [InlineData("run-060052", 5, 4)]
    [InlineData("run-062449", 6, 3)]
    [InlineData("run-062652", 7, 4)]
    public void SeparatesRecordedContactFlashesFromSustainedCaptainRecoil(string run, int flashes, int recoils)
    {
        var root = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_NATIVE_FIXTURES");
        if (string.IsNullOrWhiteSpace(root)) return;
        var path = Directory.EnumerateFiles(Path.Combine(root, run), "diego-native-game.json",
            SearchOption.AllDirectories).Single();
        using var trace = JsonDocument.Parse(File.ReadAllBytes(path));
        var reads = trace.RootElement.GetProperty("captainReads");
        int observedFlashes = 0, observedRecoils = 0;
        foreach (var action in trace.RootElement.GetProperty("actions").EnumerateArray())
        {
            if (action.GetProperty("Threat").GetProperty("Label").GetString() != "Captain") continue;
            var contact = new W101DuelingDiegoPlay.CaptainContact();
            var down = action.GetProperty("Input").GetProperty("DownMs").GetDouble();
            contact.MarkSent(down);
            foreach (var read in reads.EnumerateArray())
            {
                var stamp = read.GetProperty("CaptureMs").GetDouble();
                if (stamp - down is < 0 or > 850) continue;
                var observed = new W101DuelingDiegoSprites.Detection("Captain",
                    new(read.GetProperty("X").GetInt32(), 138, 58, 81), read.GetProperty("Lift").GetBoolean());
                contact.Observe(observed, stamp, read.GetProperty("Spark").GetBoolean());
            }
            observedFlashes += contact.FlashSignals;
            observedRecoils += contact.HitSignals;
        }
        Assert.Equal(flashes, observedFlashes);
        Assert.Equal(recoils, observedRecoils);
    }

    [Fact]
    public void CaptainUsesFreshLiftAfterAHitWindowWasMissed()
    {
        var guard = new W101DuelingDiegoSprites.Detection("Captain", new Rectangle(170, 138, 58, 81));
        var lift = guard with { LiftingSword = true };
        var contact = new W101DuelingDiegoPlay.CaptainContact();
        Assert.False(contact.Observe(guard, 100));
        Assert.True(contact.Observe(guard, 150));
        contact.MarkSent(200);
        ObserveCaptainRecoil(contact, guard, 200);
        Assert.False(contact.Observe(lift, 1500));
        Assert.False(contact.Observe(guard, 2400));
        Assert.False(contact.Observe(guard, 2460));
        Assert.True(contact.Observe(guard, 2520));
    }

    [Fact]
    public void CaptainAllowsFreshContactAfterAHitWindowExpiredOutOfReach()
    {
        var near = new W101DuelingDiegoSprites.Detection("Captain", new Rectangle(170, 138, 58, 81));
        var far = near with { Bounds = new(210, 138, 58, 81) };
        var contact = new W101DuelingDiegoPlay.CaptainContact();
        Assert.False(contact.Observe(near, 100));
        Assert.True(contact.Observe(near, 150));
        contact.MarkSent(200);
        ObserveCaptainRecoil(contact, near, 200);
        Assert.False(contact.Observe(far, 1380));
        Assert.False(contact.Observe(near, 1510));
        Assert.True(contact.Observe(near, 1560));
    }

    [Fact]
    public void CaptainWithholdsFollowUpAtTheRecedingEdgeOfReach()
    {
        var guard = new W101DuelingDiegoSprites.Detection("Captain", new Rectangle(170, 138, 58, 81));
        W101DuelingDiegoSprites.Detection At(int x) => guard with { Bounds = new(x, 138, 58, 81) };
        var contact = new W101DuelingDiegoPlay.CaptainContact();
        Assert.False(contact.Observe(guard, 100));
        Assert.True(contact.Observe(guard, 150));
        contact.MarkSent(200);
        ObserveCaptainRecoil(contact, guard, 200);
        Assert.False(contact.Observe(guard, 1170));
        Assert.False(contact.Observe(At(179), 1299));
        Assert.False(contact.Observe(At(180), 1355));
        Assert.True(contact.Observe(At(177), 1405));
    }

    [Fact]
    public void BatDispatchesOncePerConfirmedApproach()
    {
        var bat = new W101DuelingDiegoSprites.Detection("Bat", new Rectangle(246, 141, 33, 30));
        var farther = bat with { Bounds = new(276, 141, 33, 30) };
        var approach = new W101DuelingDiegoPlay.BatApproach();
        Assert.Null(approach.Observe(farther, 100));
        Assert.Equal(bat, approach.Observe(bat, 166));
        approach.MarkSent(bat.Bounds.Left);
        Assert.Null(approach.Observe(bat with { Bounds = new(210, 141, 33, 30) }, 232));
        Assert.Null(approach.Observe(bat with { Bounds = new(184, 141, 33, 30) }, 500));
        Assert.Null(approach.Observe(bat with { Bounds = new(166, 141, 33, 30) }, 566));
        var nextBat = bat with { Bounds = new(303, 141, 33, 30) };
        Assert.Null(approach.Observe(nextBat, 900));
        Assert.Equal(bat, approach.Observe(bat, 1000));
    }

    [Fact]
    public void ChecksRecordedExamplesWhenAvailable()
    {
        var root = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_NATIVE_FIXTURES");
        if (string.IsNullOrWhiteSpace(root)) return;
        using var sprites = new W101DuelingDiegoSprites(Path.Combine(root, "contact-pack", "diego.json"));
        using var opening = new Bitmap(Path.Combine(root, "scene-00.png"));
        using var enemy = new Bitmap(Path.Combine(root, "scene-04.png"));
        using var captain = new Bitmap(Path.Combine(root, "scene-56.png"));
        using var barrels = new Bitmap(Path.Combine(root, "scene-62.png"));
        using var laterArena = new Bitmap(Path.Combine(root, "later-02.png"));
        Assert.True(W101DuelingDiegoSprites.IsArena(opening));
        Assert.True(W101DuelingDiegoSprites.IsArena(laterArena));
        Assert.Empty(sprites.Read(opening));
        Assert.Contains(sprites.Read(enemy), seen => seen.Label == "Enemy" && seen.Bounds.IntersectsWith(new(174, 145, 43, 66)));
        using var windup = new Bitmap(Path.Combine(root, "scene-10.png"));
        Assert.True(W101DuelingDiegoSprites.HasHitSpark(enemy, new(173, 140, 48, 79)));
        Assert.False(W101DuelingDiegoSprites.HasHitSpark(windup, new(190, 140, 48, 79)));
        Assert.Contains(sprites.Read(captain), seen => seen.Label == "Captain" && seen.Bounds.IntersectsWith(new(166, 145, 43, 66)));
        var obstacles = sprites.Read(barrels).Where(seen => seen.Label == "Barrel").ToArray();
        Assert.Contains(obstacles, seen => Math.Abs(seen.Bounds.Left - 249) <= 8);
        Assert.Contains(obstacles, seen => Math.Abs(seen.Bounds.Left - 294) <= 8);
        var holdout = Path.Combine(root, "run-042034", "data", "operations", "2d6992b3ac254a85aecae6c4149048b5");
        using var firstMiss = new Bitmap(Path.Combine(holdout, "diego-arena-008.png"));
        using var secondMiss = new Bitmap(Path.Combine(holdout, "diego-arena-009.png"));
        Assert.Contains(sprites.Read(firstMiss), seen => seen.Label == "Enemy" && seen.Bounds.Contains(194, 170));
        Assert.Contains(sprites.Read(secondMiss), seen => seen.Label == "Enemy" && seen.Bounds.Contains(210, 170));
        var secondRun = Path.Combine(root, "run-042430", "data", "operations", "38112c354ad94663a3ebcceb88090ea4");
        using var stillPlaying = new Bitmap(Path.Combine(secondRun, "diego-arena-039.png"));
        using var result = new Bitmap(Path.Combine(secondRun, "diego-arena-042.png"));
        Assert.True(W101DuelingDiegoSprites.IsArena(stillPlaying));
        Assert.False(W101DuelingDiegoSprites.IsArena(result));
        Assert.Contains(sprites.Read(stillPlaying), seen => seen.Label == "Bat" &&
            seen.Bounds.Contains(273, 155) && W101DuelingDiegoPlay.BatStab(seen.Bounds) == "A");
        using var secondBat = new Bitmap(Path.Combine(root, "scene-24.png"));
        Assert.Contains(sprites.Read(secondBat), seen => seen.Label == "Bat" &&
            seen.Bounds.Contains(199, 188) && W101DuelingDiegoPlay.BatStab(seen.Bounds) == "S");
        Assert.Contains(sprites.Read(laterArena), seen => seen.Label == "ShieldHigh");
        using var lowShield = new Bitmap(Path.Combine(root, "later-04.png"));
        Assert.Contains(sprites.Read(lowShield), seen => seen.Label == "ShieldLow");
        var native = Path.Combine(root, "run-043343", "data", "operations", "33ff0487562c44ea80b84b22e9b55d14");
        using var nativeBoard = new Bitmap(Path.Combine(native, "dueling-diego-before-recording.bmp"));
        using var crop = nativeBoard.Clone(W101DuelingDiegoSprites.NativeViewport, System.Drawing.Imaging.PixelFormat.Format32bppArgb);
        using var reduced = W101DuelingDiegoSprites.ReduceArena(crop);
        Assert.Equal(W101DuelingDiegoSprites.Viewport.Size, reduced.Size);
        Assert.True(W101DuelingDiegoSprites.IsArena(reduced));
        using var captainGuard = new Bitmap(Path.Combine(root, "guard-029.jpg"));
        using var captainLift = new Bitmap(Path.Combine(root, "guard-030.jpg"));
        Assert.DoesNotContain(sprites.Read(captainGuard), seen => seen.LiftingSword);
        Assert.Contains(sprites.Read(captainLift), seen => seen is { Label: "Captain", LiftingSword: true });
        var swingRun = Path.Combine(root, "run-051402", "data", "operations", "4162705b584b475ebcccfb1250aeb462");
        using var mid = new Bitmap(Path.Combine(swingRun, "diego-swing-000.jpg"));
        using var low = new Bitmap(Path.Combine(swingRun, "diego-swing-009.jpg"));
        using var floatingHeart = new Bitmap(Path.Combine(swingRun, "diego-swing-007.jpg"));
        Assert.Contains(sprites.Read(mid), seen => seen.Label == "Bat" && seen.Bounds.Contains(160, 199) &&
            W101DuelingDiegoPlay.BatStab(seen.Bounds) == "S");
        Assert.Contains(sprites.Read(low), seen => seen.Label == "Bat" && seen.Bounds.Contains(212, 213) &&
            W101DuelingDiegoPlay.BatStab(seen.Bounds) == "D");
        Assert.DoesNotContain(sprites.Read(floatingHeart), seen => seen.Label == "Bat" && seen.Bounds.Contains(170, 148));
        var captainRun = Path.Combine(root, "run-052052", "data", "operations", "5e3dcae2750b47388a54c90e720bc5f3");
        using var beforeStrike = new Bitmap(Path.Combine(captainRun, "diego-swing-015.jpg"));
        using var afterStrike = new Bitmap(Path.Combine(captainRun, "diego-swing-019.jpg"));
        Assert.False(W101DuelingDiegoSprites.HasHitSpark(beforeStrike, new(166, 158, 42, 62)));
        Assert.True(W101DuelingDiegoSprites.HasHitSpark(afterStrike, new(166, 158, 42, 62)));

        using var shields = new W101DuelingDiegoSprites(Path.Combine(root, "shield-pack", "diego.json"));
        var deck = Path.Combine(root, "run-052557", "data", "operations", "ca803a2b717d4e2d83e18b140e260049");
        using var deckShieldFar = new Bitmap(Path.Combine(deck, "diego-arena-048.png"));
        using var deckShieldLow = new Bitmap(Path.Combine(deck, "diego-arena-050.png"));
        using var deckShieldHigh = new Bitmap(Path.Combine(deck, "diego-arena-051.png"));
        Assert.Contains(shields.Read(deckShieldFar), seen => seen.Label == "ShieldLow" && seen.Bounds.Contains(278, 188));
        Assert.Contains(shields.Read(deckShieldLow), seen => seen.Label == "ShieldLow" && seen.Bounds.Contains(216, 188));
        Assert.Contains(shields.Read(deckShieldHigh), seen => seen.Label == "ShieldHigh" && seen.Bounds.Contains(178, 155));
        Assert.DoesNotContain(shields.Read(captain), seen => seen.Label is "ShieldHigh" or "ShieldLow");

        using var deckThreats = new W101DuelingDiegoSprites(Path.Combine(root, "deck-pack", "diego.json"));
        var rangedDeck = Path.Combine(root, "run-060052", "data", "operations", "c60f29f52f304e08bba1be5c666f0b14");
        using var archer = new Bitmap(Path.Combine(rangedDeck, "diego-arena-053.png"));
        using var projectile = new Bitmap(Path.Combine(rangedDeck, "diego-arena-054.png"));
        Assert.True(W101DuelingDiegoSprites.IsShipDeck(archer));
        Assert.False(W101DuelingDiegoSprites.IsShipDeck(captain));
        Assert.Contains(deckThreats.Read(archer), seen => seen.Label == "DeckArcher" && seen.Bounds.Contains(362, 200));
        Assert.DoesNotContain(deckThreats.Read(archer), seen => seen.Label == "Arrow");
        Assert.Contains(deckThreats.Read(projectile), seen => seen.Label == "Arrow" && seen.Bounds.Contains(140, 198));
        using var shifted = new Bitmap(Path.Combine(root, "deck-arrow-shifted.png"));
        Assert.Contains(deckThreats.Read(shifted), seen => seen.Label == "Arrow" && seen.Bounds.Contains(217, 198));
    }

    [Fact]
    public void ReplaysTheShipGuardThatMovedIntoThePreviousStab()
    {
        var root = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_NATIVE_FIXTURES");
        if (string.IsNullOrWhiteSpace(root)) return;
        var run = Path.Combine(root, "run-064627", "data", "operations", "2ea58c90b00c40dcbbc5c0673891dafd");
        using var sprites = new W101DuelingDiegoSprites(Path.Combine(root, "deck-pack", "diego.json"));
        var contact = new W101DuelingDiegoPlay.ShieldContact();
        var readings = new[]
        {
            (44, 0, "ShieldHigh", false),
            (45, 139, "ShieldLow", false),
            (46, 211, "ShieldLow", false),
            (47, 344, "ShieldLow", true)
        };

        foreach (var (number, stamp, pose, ready) in readings)
        {
            using var image = new Bitmap(Path.Combine(run, $"diego-swing-{number:000}.jpg"));
            var guard = Assert.Single(sprites.Read(image, right: 345), seen => seen.Label is "ShieldHigh" or "ShieldLow");
            Assert.Equal(pose, guard.Label);
            Assert.Equal(ready, contact.Observe(guard, stamp));
            if (ready) Assert.Equal("A", W101DuelingDiegoPlay.Choose(guard, true, true, false, 0)?.Key);
        }
    }

    [Fact]
    public void RejectsTheFirstGuardDropoutAndTwoFallenGuardsFromThe197PointRun()
    {
        var root = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_NATIVE_FIXTURES");
        if (string.IsNullOrWhiteSpace(root)) return;
        var run = Path.Combine(root, "run-070445", "data", "operations", "fc2b285ced5b44a2be8c79b6c07191dc");
        using var trace = JsonDocument.Parse(File.ReadAllBytes(Path.Combine(run, "diego-native-game.json")));
        var reads = trace.RootElement.GetProperty("shieldReads").EnumerateArray().ToArray();
        var firstGuard = reads[0].GetProperty("CaptureMs").GetDouble();
        var genericStabs = trace.RootElement.GetProperty("actions").EnumerateArray().Where(action =>
            action.GetProperty("CaptureMs").GetDouble() >= firstGuard &&
            action.GetProperty("Threat").GetProperty("Label").GetString() == "Enemy").ToArray();
        Assert.Equal(3, genericStabs.Length);
        for (var index = 0; index < genericStabs.Length; index++)
        {
            var action = genericStabs[index];
            var stamp = action.GetProperty("CaptureMs").GetDouble();
            var bounds = action.GetProperty("Threat").GetProperty("Bounds");
            var body = new Rectangle(bounds.GetProperty("X").GetInt32(), bounds.GetProperty("Y").GetInt32(),
                bounds.GetProperty("Width").GetInt32(), bounds.GetProperty("Height").GetInt32());
            var lastGuard = reads.Last(read => read.GetProperty("CaptureMs").GetDouble() < stamp);
            var age = stamp - lastGuard.GetProperty("CaptureMs").GetDouble();
            var obscured = W101DuelingDiegoPlay.ShieldContact.BelongsToRecentGuard(new("Enemy", body),
                age, lastGuard.GetProperty("X").GetInt32());
            Assert.Equal(index == 0, obscured);
            Assert.Equal(index != 0, W101DuelingDiegoSprites.IsFallenOpponent(body, shipDeck: true));
        }

        using var sprites = new W101DuelingDiegoSprites(Path.Combine(root, "deck-pack", "diego.json"));
        using var secondGuardFallen = new Bitmap(Path.Combine(run, "diego-arena-062.png"));
        using var thirdGuardStanding = new Bitmap(Path.Combine(run, "diego-arena-065.png"));
        Assert.DoesNotContain(sprites.Read(secondGuardFallen), seen => seen.Label == "Enemy" && seen.Bounds.Left <= 121);
        Assert.Contains(sprites.Read(thirdGuardStanding), seen => seen.Label == "ShieldHigh");
    }

    [Fact]
    public void FallenDeckGuardCanBeNarrowWhenDiegoOccludesTheBody()
    {
        var occludedFall = new Rectangle(115, 167, 39, 53);
        Assert.True(W101DuelingDiegoSprites.IsFallenOpponent(occludedFall, shipDeck: true));
        Assert.False(W101DuelingDiegoSprites.IsFallenOpponent(occludedFall, shipDeck: false));
        Assert.False(W101DuelingDiegoSprites.IsFallenOpponent(new(115, 142, 39, 78), shipDeck: true));
        Assert.False(W101DuelingDiegoSprites.IsFallenOpponent(new(165, 167, 39, 53), shipDeck: true));
    }

    [Fact]
    public void ReadsDeckHeartsFromTheSavedHudAndWithholdsAnObscuredFooter()
    {
        var root = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_NATIVE_FIXTURES");
        if (string.IsNullOrWhiteSpace(root)) return;
        var run = Path.Combine(root, "run-070445", "data", "operations", "fc2b285ced5b44a2be8c79b6c07191dc");
        foreach (var (frame, expected) in new[] { (50, 3), (54, 2), (65, 1) })
        {
            using var arena = new Bitmap(Path.Combine(run, $"diego-arena-{frame:000}.png"));
            Assert.Equal(expected, W101DuelingDiegoSprites.ReadArenaHearts(arena));
            arena.SetPixel(101, 326, Color.Black);
            Assert.Null(W101DuelingDiegoSprites.ReadArenaHearts(arena));
        }
    }

    [Fact]
    public void AllowsTheRecordedOppositeGuardBeforeTheGeneralAttackDelay()
    {
        var root = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_NATIVE_FIXTURES");
        if (string.IsNullOrWhiteSpace(root)) return;
        var run = Path.Combine(root, "run-072342", "data", "operations", "77a220121a3b4041b4ba5dcfb4669a63");
        using var trace = JsonDocument.Parse(File.ReadAllBytes(Path.Combine(run, "diego-native-game.json")));
        var attack = trace.RootElement.GetProperty("actions").EnumerateArray().First(action =>
            action.GetProperty("Threat").GetProperty("Label").GetString() == "ShieldLow");
        var down = attack.GetProperty("Input").GetProperty("DownMs").GetDouble();
        var opening = trace.RootElement.GetProperty("shieldReads").EnumerateArray().First(read =>
            read.GetProperty("Pose").GetString() == "ShieldHigh" && read.GetProperty("AllowStrike").GetBoolean());
        var elapsed = opening.GetProperty("CaptureMs").GetDouble() - down;
        Assert.InRange(elapsed, 600, 949);
        Assert.True(W101DuelingDiegoPlay.ShieldContact.OffersEarlyCounter("ShieldLow", "ShieldHigh", elapsed));
        Assert.False(W101DuelingDiegoPlay.ShieldContact.OffersEarlyCounter("ShieldLow", "ShieldLow", elapsed));
        Assert.False(W101DuelingDiegoPlay.ShieldContact.OffersEarlyCounter("ShieldLow", "ShieldHigh", 599));
    }

    [Fact]
    public void ReadsMovingArrowOutlinesAgainstChangingRailingWithoutAnArrowTemplate()
    {
        var root = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_NATIVE_FIXTURES");
        if (string.IsNullOrWhiteSpace(root)) return;
        using var sprites = new W101DuelingDiegoSprites(Path.Combine(root, "shield-pack", "diego.json"));
        var dodge = Path.Combine(root, "run-072650", "data", "operations", "55a7a73e28ac4cdf9d04104a6f4db625");
        using var first = new Bitmap(Path.Combine(dodge, "diego-swing-024.jpg"));
        using var second = new Bitmap(Path.Combine(dodge, "diego-swing-025.jpg"));
        var ahead = Assert.Single(sprites.Read(first, right: 345), seen => seen.Label == "Arrow");
        var closer = Assert.Single(sprites.Read(second, right: 345), seen => seen.Label == "Arrow");
        Assert.True(ahead.FromArrowOutline);
        Assert.True(closer.FromArrowOutline);
        Assert.InRange(ahead.Bounds.Left, 206, 213);
        Assert.InRange(closer.Bounds.Left, 167, 173);
        var track = new W101DuelingDiegoPlay.DeckArrowApproach();
        Assert.False(track.Observe(ahead, 0));
        Assert.True(track.Observe(closer, 133));

        var missed = Path.Combine(root, "run-072953", "data", "operations", "ea46ebacac854aec89a6a86745e2d7ef");
        using var railing = new Bitmap(Path.Combine(missed, "diego-arena-046.png"));
        using var arrowByRail = new Bitmap(Path.Combine(missed, "diego-arena-048.png"));
        Assert.DoesNotContain(sprites.Read(railing, right: 345), seen => seen.Label == "Arrow");
        var missedArrow = Assert.Single(sprites.Read(arrowByRail, right: 345), seen => seen.Label == "Arrow");
        Assert.True(missedArrow.FromArrowOutline);
        Assert.InRange(missedArrow.Bounds.Left, 178, 185);
    }

    [Fact]
    public void IgnoresFramesBorrowedBeforeTheJumpKeyWasSentWhenVerifyingLanding()
    {
        ModuleVisualFrame Frame(double time, char digest, string visit = "diego") =>
            new(new(digest, 64), time, new(408, 344), new("target", "arena", visit), "manual-annotation");
        var cue = Frame(100, 'a');
        DiegoPoseRead[] samples =
        [
            new(Frame(116, 'b'), 135),
            new(Frame(132, 'c'), 135),
            new(Frame(148, 'd'), 120),
            new(Frame(164, 'e'), 119),
            new(Frame(180, 'f'), 132),
            new(Frame(196, '0'), 135),
            new(Frame(212, '1'), 136)
        ];

        var landing = Assert.IsType<DiegoLandingEvidence>(W101DuelingDiegoPlay.VerifyLandingAfterDispatch(
            cue, 138, samples, 216));
        Assert.Equal(212, landing.ConfirmedGroundFrame.CapturedMs);
        samples[^1] = new(Frame(212, '1', "changed"), 136);
        Assert.Null(W101DuelingDiegoPlay.VerifyLandingAfterDispatch(cue, 138, samples, 216));
    }

    [Fact]
    public void HoldsAfterTheLeadBarrelPassesFarEnoughInASpacedGroup()
    {
        var root = Environment.GetEnvironmentVariable("MAELSTROM_DIEGO_NATIVE_FIXTURES");
        if (string.IsNullOrWhiteSpace(root)) return;
        using var sprites = new W101DuelingDiegoSprites(Path.Combine(root, "deck-pack", "diego.json"));
        var spaced = Path.Combine(root, "run-075154", "data", "operations", "3afa1ac302404ea9a243214e00a0c66f");
        using var overFirst = new Bitmap(Path.Combine(spaced, "diego-arena-015.png"));
        var pair = sprites.Read(overFirst, right: 345).Where(seen => seen.Label == "Barrel").ToArray();
        Assert.True(pair.Length >= 2);
        Assert.False(W101DuelingDiegoPlay.ShouldHoldForSpacedBarrel(pair[0].Bounds, pair[1].Bounds));
        Assert.True(W101DuelingDiegoPlay.ShouldHoldForSpacedBarrel(new(94, 188, 40, 38), new(220, 188, 40, 38)));

        var compact = Path.Combine(root, "run-074218", "data", "operations", "9e71e02ae8d64b3e96d790936b9ba43f");
        using var aboveTightPair = new Bitmap(Path.Combine(compact, "diego-arena-024.png"));
        var tight = sprites.Read(aboveTightPair, right: 345).Where(seen => seen.Label == "Barrel").ToArray();
        Assert.True(tight.Length >= 2);
        Assert.False(W101DuelingDiegoPlay.ShouldHoldForSpacedBarrel(tight[0].Bounds, tight[1].Bounds));
        Assert.False(W101DuelingDiegoPlay.ShouldHoldForSpacedBarrel(new(109, 189, 37, 39), new(279, 189, 37, 39)));
    }
}
