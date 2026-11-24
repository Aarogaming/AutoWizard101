using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class HotShotsReplayTests
{
    [Fact]
    public void ChoosesAnObservedDefensiveOpportunityBeforeScoreTargets()
    {
        var gem = Target("gem", HotShotsTargetKind.Gem, 242);
        var tooLate = Target("late", HotShotsTargetKind.Incoming, 160);
        var incoming = Target("unblocked", HotShotsTargetKind.Incoming, 245);
        var cue = Cue(gem, tooLate, incoming);
        var defense = Assert.IsType<HotShotsShotProposal>(HotShotsReplay.Propose(cue, [Timing()], 16, 110));
        Assert.Equal(incoming, defense.Target);
        Assert.Equal(new PointF(310, 207), defense.Cursor);
        Assert.Null(HotShotsReplay.Propose(cue with { Targets = [tooLate, gem] }, [Timing()], 16, 110));

        var collection = Assert.IsType<HotShotsShotProposal>(
            HotShotsReplay.Propose(cue with { Targets = [gem] }, [Timing()], 16, 110));
        Assert.Equal(gem, collection.Target);
    }

    [Fact]
    public void UsesTheLowestQualifiedTimeBudgetOnlyForTheMatchingLayoutAndTimingClass()
    {
        var cue = Cue(Target("gem", HotShotsTargetKind.Gem));
        HotShotsChargeSample[] profiles =
        [
            Timing(25) with { GeometryId = "different-layout" },
            Timing(25) with { FrameSize = new(2560, 1440) },
            Timing(25) with { TimingClass = "different-cue" },
            Timing(70), Timing(45)
        ];
        var proposal = Assert.IsType<HotShotsShotProposal>(HotShotsReplay.Propose(cue, profiles, 16, 110));
        Assert.Equal(45, proposal.Timing.HoldMs);
        Assert.Null(HotShotsReplay.Propose(cue, profiles[..^2], 16, 110));
    }

    [Fact]
    public void ReservesTimeForTheUpperEndOfTheQualifiedHold()
    {
        var cue = Cue(Target("gem", HotShotsTargetKind.Gem, 242));
        Assert.NotNull(HotShotsReplay.Propose(cue, [Timing()], 16, 110));
        Assert.Null(HotShotsReplay.Propose(cue, [Timing() with { HoldToleranceMs = 2 }], 16, 110));
        Assert.Null(HotShotsReplay.Propose(cue, [Timing() with { HoldToleranceMs = -1 }], 16, 110));
    }

    [Theory]
    [InlineData("not-ready")]
    [InlineData("stale-frame")]
    [InlineData("unknown-deadline")]
    [InlineData("no-baseline-score")]
    [InlineData("unbounded-transport")]
    [InlineData("out-of-frame")]
    [InlineData("ambiguous-identity")]
    public void WithholdsWhenAnActionCannotFitTheObservedCue(string scenario)
    {
        var target = Target("gem", HotShotsTargetKind.Gem);
        var cue = Cue(target);
        double now = 110, dispatch = 16;
        switch (scenario)
        {
            case "not-ready": cue = cue with { ChargeReady = false }; break;
            case "stale-frame": now = 401; break;
            case "unknown-deadline": cue = cue with { Targets = [target with { ExpiresMs = null }] }; break;
            case "no-baseline-score": cue = cue with { Score = null }; break;
            case "unbounded-transport": dispatch = double.PositiveInfinity; break;
            case "out-of-frame": cue = cue with { Targets = [target with { Sprite = new(1200, 200, 15, 20) }] }; break;
            case "ambiguous-identity": cue = cue with { Targets = [target, target] }; break;
        }
        Assert.Null(HotShotsReplay.Propose(cue, [Timing()], dispatch, now));
    }

    [Theory]
    [InlineData("score-hit")]
    [InlineData("score-alone")]
    [InlineData("no-score-delta")]
    [InlineData("gain-completed-before-release")]
    [InlineData("separate-gain-after-release")]
    [InlineData("pre-release-score-unknown")]
    [InlineData("pre-release-score-invalid")]
    [InlineData("wrong-target")]
    [InlineData("wrong-resolution")]
    [InlineData("ambiguous-resolution")]
    [InlineData("changed-proposal-target")]
    [InlineData("changed-timing-layout")]
    [InlineData("unrecorded-hold-timing")]
    [InlineData("nonselected-hold-timing")]
    [InlineData("different-round")]
    [InlineData("wrong-proposal")]
    [InlineData("not-released")]
    [InlineData("rejected")]
    [InlineData("early-release")]
    [InlineData("before-release")]
    [InlineData("late-outcome")]
    [InlineData("expired-target")]
    [InlineData("stale-outcome")]
    [InlineData("same-image")]
    public void ResultNeedsTheExactReceiptedActionAndAnIndependentVisualOutcome(string scenario)
    {
        var cue = Cue(Target("enemy", HotShotsTargetKind.Opponent));
        HotShotsChargeSample[] timings = [Timing(), Timing(71)];
        var proposal = Assert.IsType<HotShotsShotProposal>(HotShotsReplay.Propose(cue, timings, 16, 110));
        var receipt = new RoutineReceipt("charge-1", HotShotsReplay.ChargeReleaseActionId, 186, true, true);
        var input = Input(proposal);
        var aim = input.AimBeforeRelease!;
        var hit = new HotShotsTargetResolution("enemy", HotShotsResolution.HitSeen);
        var after = new HotShotsResultFrame(cue.Frame with { ImageSha256 = new('b', 64), CapturedMs = 218 }, 29, [hit]);
        double now = 240;
        switch (scenario)
        {
            case "score-alone": after = after with { Observed = [] }; break;
            case "no-score-delta": after = after with { Score = cue.Score }; break;
            case "gain-completed-before-release": input = input with { AimBeforeRelease = aim with { Score = after.Score } }; break;
            case "separate-gain-after-release": input = input with { AimBeforeRelease = aim with { Score = 25 } }; break;
            case "pre-release-score-unknown": input = input with { AimBeforeRelease = aim with { Score = null } }; break;
            case "pre-release-score-invalid": input = input with { AimBeforeRelease = aim with { Score = -1 } }; break;
            case "wrong-target": after = after with { Observed = [hit with { TargetId = "other" }] }; break;
            case "wrong-resolution": after = after with { Observed = [hit with { Kind = HotShotsResolution.Unknown }] }; break;
            case "ambiguous-resolution": after = after with { Observed = [hit, hit] }; break;
            case "changed-proposal-target": proposal = proposal with { Target = proposal.Target with { Sprite = new(301, 200, 25, 14) } }; break;
            case "changed-timing-layout": proposal = proposal with { Timing = proposal.Timing with { GeometryId = "different-layout" } }; break;
            case "unrecorded-hold-timing": proposal = proposal with { Timing = Timing(69) }; break;
            case "nonselected-hold-timing": proposal = proposal with { Timing = timings[1] }; break;
            case "different-round":
                after = after with { Frame = after.Frame with { Binding = after.Frame.Binding with { ContextId = "another-round" } } };
                break;
            case "wrong-proposal": receipt = receipt with { ProposalId = "other-charge" }; break;
            case "not-released": receipt = receipt with { InputReleased = false }; break;
            case "rejected": receipt = receipt with { Accepted = false }; break;
            case "early-release": receipt = receipt with { TimeMs = 179 }; break;
            case "before-release": receipt = receipt with { TimeMs = 219 }; break;
            case "late-outcome": after = after with { Frame = after.Frame with { CapturedMs = 233 } }; break;
            case "expired-target":
                receipt = receipt with { TimeMs = 220 };
                after = after with { Frame = after.Frame with { CapturedMs = 251 } };
                now = 252;
                break;
            case "stale-outcome": now = 519; break;
            case "same-image": after = after with { Frame = after.Frame with { ImageSha256 = cue.Frame.ImageSha256 } }; break;
        }
        var result = HotShotsReplay.Verify(proposal, timings, "charge-1", receipt, input, after, now);
        if (scenario is "score-hit" or "separate-gain-after-release")
        {
            var verified = Assert.IsType<HotShotsShotOutcome>(result);
            Assert.Equal((hit.TargetId, hit.Kind, 118d, 32d, 70d),
                (verified.TargetId, verified.Resolution, verified.CueToObservationMs, verified.ReleaseToObservationMs, verified.ObservedHoldMs));
            Assert.Equal((input.AimBeforeRelease?.Score, after.Score), (verified.ScoreBeforeRelease, verified.ScoreAfterRelease));
        }
        else Assert.Null(result);
    }

    [Theory]
    [InlineData("receipt-lag")]
    [InlineData("target-moves")]
    [InlineData("remaining-window-exact")]
    [InlineData("remaining-window-too-short")]
    [InlineData("outcome-after-updated-expiry")]
    [InlineData("another-scoring-target")]
    [InlineData("incoming-during-hold")]
    [InlineData("aim-target-coverage-unknown")]
    [InlineData("aim-duplicate-target")]
    [InlineData("aim-overlapping-target")]
    [InlineData("aim-invalid-target")]
    [InlineData("aim-missing")]
    [InlineData("aim-stale")]
    [InlineData("aim-after-release")]
    [InlineData("aim-other-round")]
    [InlineData("aim-other-target")]
    [InlineData("aim-reuses-cue")]
    [InlineData("outcome-reuses-aim")]
    [InlineData("wrong-proposal")]
    [InlineData("wrong-cue")]
    [InlineData("missing-press")]
    [InlineData("wrong-button")]
    [InlineData("focus-loss")]
    [InlineData("extra-click")]
    [InlineData("late-press")]
    [InlineData("long-hold")]
    [InlineData("release-off-target")]
    [InlineData("non-finite-clock")]
    public void TimingAndAimComeFromTheRecordedChargeEdges(string scenario)
    {
        var cue = Cue(Target("gem", HotShotsTargetKind.Gem));
        var proposal = Assert.IsType<HotShotsShotProposal>(HotShotsReplay.Propose(cue, [Timing()], 16, 110));
        var receipt = new RoutineReceipt("charge-1", HotShotsReplay.ChargeReleaseActionId, 186, true, true);
        var input = Input(proposal);
        var aim = input.AimBeforeRelease!;
        var press = input.Events[0];
        var release = input.Events[^1];
        var after = new HotShotsResultFrame(cue.Frame with { ImageSha256 = new('b', 64), CapturedMs = 218 },
            29, [new("gem", HotShotsResolution.GemCollected)]);
        switch (scenario)
        {
            case "receipt-lag":
                receipt = receipt with { TimeMs = 190 };
                input = input with { Events = [press, new(145, "mouse_move", X: 306, Y: 205), release] };
                break;
            case "target-moves":
                input = input with
                {
                    AimBeforeRelease = aim with { Targets = [proposal.Target with { Sprite = new(330, 200, 20, 14) }] },
                    Events = [press, release with { X = 335 }]
                };
                break;
            case "remaining-window-exact":
            case "remaining-window-too-short":
            case "outcome-after-updated-expiry":
                var expires = scenario == "remaining-window-exact" ? 231 : scenario == "remaining-window-too-short" ? 230.99 : 217;
                input = input with { AimBeforeRelease = aim with { Targets = [proposal.Target with { ExpiresMs = expires }] } };
                break;
            case "another-scoring-target":
                input = input with { AimBeforeRelease = aim with { Targets = [proposal.Target, Target("enemy", HotShotsTargetKind.Opponent) with { Sprite = new(360, 220, 20, 14) }] } };
                break;
            case "incoming-during-hold":
                input = input with { AimBeforeRelease = aim with { Targets = [proposal.Target, Target("incoming", HotShotsTargetKind.Incoming)] } };
                break;
            case "aim-target-coverage-unknown": input = input with { AimBeforeRelease = aim with { Targets = null } }; break;
            case "aim-duplicate-target":
                input = input with { AimBeforeRelease = aim with { Targets = [proposal.Target, proposal.Target with { Sprite = new(330, 200, 20, 14) }] } };
                break;
            case "aim-overlapping-target":
                input = input with { AimBeforeRelease = aim with { Targets = [proposal.Target, Target("enemy", HotShotsTargetKind.Opponent)] } };
                break;
            case "aim-invalid-target": input = input with { AimBeforeRelease = aim with { Targets = [proposal.Target, null!] } }; break;
            case "aim-missing": input = input with { AimBeforeRelease = null }; break;
            case "aim-stale": input = input with { AimBeforeRelease = aim with { Frame = aim.Frame with { CapturedMs = 165 } } }; break;
            case "aim-after-release": input = input with { AimBeforeRelease = aim with { Frame = aim.Frame with { CapturedMs = 187 } } }; break;
            case "aim-other-round":
                input = input with { AimBeforeRelease = aim with { Frame = aim.Frame with { Binding = new("target", "tiny-layout", "other") } } };
                break;
            case "aim-other-target": input = input with { AimBeforeRelease = aim with { Targets = [proposal.Target with { Id = "other" }] } }; break;
            case "aim-reuses-cue":
                input = input with { AimBeforeRelease = aim with { Frame = aim.Frame with { ImageSha256 = cue.Frame.ImageSha256 } } };
                break;
            case "outcome-reuses-aim": after = after with { Frame = after.Frame with { ImageSha256 = aim.Frame.ImageSha256 } }; break;
            case "wrong-proposal": input = input with { ProposalId = "another-charge" }; break;
            case "wrong-cue": input = input with { Cue = input.Cue with { ImageSha256 = new('c', 64) } }; break;
            case "missing-press": input = input with { Events = [release] }; break;
            case "wrong-button": input = input with { Events = [press with { Control = "Right" }, release] }; break;
            case "focus-loss": input = input with { Events = [press, new(145, "focus_lost"), release] }; break;
            case "extra-click": input = input with { Events = [press, press with { TimeMs = 145 }, release] }; break;
            case "late-press":
                receipt = receipt with { TimeMs = 198 };
                input = input with { Events = [press with { TimeMs = 128 }, release with { TimeMs = 198 }] };
                break;
            case "long-hold": input = input with { Events = [press with { TimeMs = 113 }, release] }; break;
            case "release-off-target": input = input with { Events = [press, release with { X = 335 }] }; break;
            case "non-finite-clock": input = input with { Events = [press, release with { TimeMs = double.NaN }] }; break;
        }

        var result = HotShotsReplay.Verify(proposal, [Timing()], "charge-1", receipt, input, after, 240);
        if (scenario is "receipt-lag" or "target-moves" or "another-scoring-target" or "remaining-window-exact")
        {
            var verified = Assert.IsType<HotShotsShotOutcome>(result);
            Assert.Equal((70d, 32d), (verified.ObservedHoldMs, verified.ReleaseToObservationMs));
        }
        else Assert.Null(result);
    }

    [Fact]
    public void AnObservedDefenseCanVerifyWithoutAScoreChange()
    {
        var cue = Cue(Target("incoming", HotShotsTargetKind.Incoming)) with { Score = null };
        var shot = Assert.IsType<HotShotsShotProposal>(HotShotsReplay.Propose(cue, [Timing()], 16, 110));
        var receipt = new RoutineReceipt("charge-1", HotShotsReplay.ChargeReleaseActionId, 186, true, true);
        var after = new HotShotsResultFrame(cue.Frame with { ImageSha256 = new('b', 64), CapturedMs = 218 },
            null, [new("incoming", HotShotsResolution.InterceptSeen)]);
        var input = Input(shot);
        var aim = input.AimBeforeRelease! with { Targets = [shot.Target, Target("gem", HotShotsTargetKind.Gem) with { Sprite = new(360, 220, 20, 14) }] };
        Assert.NotNull(HotShotsReplay.Verify(shot, [Timing()], "charge-1", receipt, input with { AimBeforeRelease = aim }, after, 240));
    }

    private static HotShotsChargeTrace Input(HotShotsShotProposal shot) =>
        new("charge-1", shot.Cue.Frame, [new(116, "mouse_down", "Left", 310, 207), new(186, "mouse_up", "Left", 310, 207)],
            new(shot.Cue.Frame with { ImageSha256 = new('c', 64), CapturedMs = 178 }, [shot.Target], shot.Cue.Score));

    private static HotShotsCue Cue(params HotShotsTarget[] targets) =>
        new(new(new('a', 64), 100, new(1280, 720), new("target", "tiny-layout", "hot-shots-round"), "manual-annotation"),
            new(100, 100, 700, 400), true, 20, targets);

    private static HotShotsTarget Target(string id, HotShotsTargetKind kind, double expiresMs = 250) =>
        new(id, kind, new(300, 200, 20, 14), "replay-cue", expiresMs);

    private static HotShotsChargeSample Timing(int holdMs = 70) =>
        new("tiny-layout", new(1280, 720), "replay-cue", holdMs, 1, 45, 20);
}
