using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class SkullRidersFlightTests
{
    private static readonly RectangleF Body = new(226, 160, 20, 16);

    [Theory]
    [InlineData(220, 120, true)]
    [InlineData(120, 131, false)]
    public void AChangedThreatCanReverseTheDirectionAtTheSameCueTime(float x, float width, bool leftIsClear)
    {
        var advice = Assert.IsType<SkullRidersFlightAdvice>(
            SkullRidersFlight.Choose(Seen(), Windows(new RectangleF(x, 150, width, 36)), Options(), 4, 110));
        Assert.Equal(leftIsClear ? SkullRidersMove.Left : SkullRidersMove.Right, advice.Move);
        Assert.True(advice.ClearancePx > 4);
    }

    [Fact]
    public void KeepsHoldOnEquallyClearPaths()
    {
        var advice = Assert.IsType<SkullRidersFlightAdvice>(SkullRidersFlight.Choose(Seen(), Windows(), Options(), 4, 110));
        Assert.Equal(SkullRidersMove.Hold, advice.Move);
        Assert.Null(advice.ActionId);
    }

    [Fact]
    public void WithholdsALiftWhenACurrentHazardCouldEnterItsSweep()
    {
        var frame = Seen();
        var bounds = new RectangleF(252, 105, 14, 14);
        var read = new SkullRidersHazardRead(frame.Frame, [bounds]);
        var limits = new SkullRidersHazardMotionLimits(.10, 0, 0, 175);
        SkullRidersFlightOption[] lift = [Options()[^1]];
        var stationary = Assert.IsType<SkullRidersHazardWindow[]>(
            SkullRidersFlight.BoundHazards(frame, read, [25, 75], limits with { HorizontalPxPerMs = 0 }));
        Assert.NotNull(SkullRidersFlight.Choose(frame, stationary, lift, 4, 110));

        var bounded = Assert.IsType<SkullRidersHazardWindow[]>(SkullRidersFlight.BoundHazards(frame, read, [25, 75], limits));
        Assert.Equal(249.5f, Assert.Single(bounded[0].Blocked!).Left);
        Assert.Equal(244.5f, Assert.Single(bounded[1].Blocked!).Left);
        Assert.Null(SkullRidersFlight.Choose(frame, bounded, lift, 4, 110));
    }

    [Fact]
    public void KeepsExpiredHazardsUnknownAndRejectsAReadFromAnotherImage()
    {
        var frame = Seen();
        var read = new SkullRidersHazardRead(frame.Frame, [new(21, 30, 14, 14)]);
        var limits = new SkullRidersHazardMotionLimits(.1, .15, 3, 140);
        var windows = Assert.IsType<SkullRidersHazardWindow[]>(SkullRidersFlight.BoundHazards(frame, read, [25, 75], limits));
        Assert.Equal(frame.Arena.Left, Assert.Single(windows[0].Blocked!).Left);
        Assert.Null(windows[1].Blocked);
        Assert.Null(SkullRidersFlight.Choose(frame, windows, Options(), 4, 110));
        Assert.Null(SkullRidersFlight.BoundHazards(frame, read with { Bounds = null }, [25], limits));
        Assert.Null(SkullRidersFlight.BoundHazards(frame, read with { Frame = frame.Frame with { ImageSha256 = new('b', 64) } }, [25], limits));
    }

    [Fact]
    public void SelectsLiftOnlyWhenReadyAndClearOfTheSuppliedPitEnvelope()
    {
        var frame = Seen();
        var windows = Windows(new RectangleF(150, 148, 170, 42));
        var advice = Assert.IsType<SkullRidersFlightAdvice>(SkullRidersFlight.Choose(frame, windows, Options(), 2, 110));
        Assert.Equal(SkullRidersMove.Lift, advice.Move);
        Assert.Equal(3f, advice.ClearancePx);
        Assert.Null(SkullRidersFlight.Choose(frame with { LiftReady = false }, windows, Options(), 2, 110));
        Assert.Null(SkullRidersFlight.Choose(frame, windows, Options(), 3, 110));
    }

    [Theory]
    [InlineData("incomplete-hazards")]
    [InlineData("invalid-window")]
    [InlineData("unobserved-rider")]
    [InlineData("stale-cue")]
    [InlineData("expired-horizon")]
    [InlineData("outside-arena")]
    [InlineData("teleport")]
    [InlineData("unsafe-intermediate")]
    [InlineData("wrong-start")]
    [InlineData("wrong-end")]
    [InlineData("opposite-end")]
    [InlineData("hold-changes-position")]
    [InlineData("duplicate-action")]
    [InlineData("missing-timing")]
    [InlineData("nonfinite-timing")]
    [InlineData("zero-release-budget")]
    [InlineData("zero-observation-budget")]
    [InlineData("still-fresh-but-too-late")]
    public void WithholdsWhenTheEntireMovementCannotBeEvaluated(string scenario)
    {
        var frame = Seen();
        var windows = Windows();
        var lift = Options()[^1];
        SkullRidersFlightOption[] options = [lift];
        double now = 110;
        switch (scenario)
        {
            case "incomplete-hazards": windows[0] = windows[0] with { Blocked = null }; break;
            case "invalid-window": windows[1] = windows[1] with { EndMs = 25 }; break;
            case "unobserved-rider": frame = frame with { Rider = RectangleF.Empty }; break;
            case "stale-cue": now = 401; break;
            case "expired-horizon": now = 175; break;
            case "outside-arena": options = [lift with { Sweeps = [lift.Sweeps[0], new(226, 1, 20, 140)] }]; break;
            case "teleport":
                options = [lift with { Sweeps = [lift.Sweeps[0], new(226, 60, 20, 20)], EndRegion = new(226, 61, 20, 17) }];
                break;
            case "unsafe-intermediate": windows[0] = windows[0] with { Blocked = [new(226, 136, 20, 12)] }; break;
            case "wrong-start": options = [lift with { Sweeps = [new(100, 100, 20, 20), lift.Sweeps[1]] }]; break;
            case "wrong-end": options = [lift with { EndRegion = new(260, 110, 20, 16) }]; break;
            case "opposite-end":
                options = [lift with { Sweeps = [lift.Sweeps[0], new(226, 100, 20, 90)], EndRegion = new(226, 172, 20, 16) }];
                break;
            case "hold-changes-position": options = [lift with { Move = SkullRidersMove.Hold }]; break;
            case "duplicate-action": options = [lift, lift]; break;
            case "missing-timing": options = [lift with { Timing = null }]; break;
            case "nonfinite-timing": options = [lift with { Timing = new(double.PositiveInfinity, 54) }]; break;
            case "zero-release-budget": options = [lift with { Timing = new(0, 54) }]; break;
            case "zero-observation-budget": options = [lift with { Timing = new(10, 0) }]; break;
            case "still-fresh-but-too-late": now = 112; break;
        }
        Assert.Null(SkullRidersFlight.Choose(frame, windows, options, 4, now));
    }

    [Theory]
    [InlineData(111, true)]
    [InlineData(111.01, false)]
    public void MovementBudgetMustFitInTheRemainingHorizon(double proposedMs, bool shouldFit)
    {
        var advice = SkullRidersFlight.Choose(Seen(), Windows(), [Options()[^1]], 4, proposedMs);
        Assert.Equal(shouldFit, advice is not null);
    }

    [Theory]
    [InlineData("lift-observed")]
    [InlineData("below-motion-threshold")]
    [InlineData("outside-final-sweep")]
    [InlineData("in-sweep-outside-end-region")]
    [InlineData("wrong-context")]
    [InlineData("wrong-receipt")]
    [InlineData("unreleased")]
    [InlineData("unaccepted")]
    [InlineData("release-before-proposal")]
    [InlineData("release-after-budget")]
    [InlineData("early-window")]
    [InlineData("late-window")]
    [InlineData("late-receipt-budget")]
    [InlineData("same-image")]
    [InlineData("rewritten-end-region")]
    [InlineData("rewritten-timing")]
    [InlineData("rewritten-horizon")]
    [InlineData("changed-hazard")]
    [InlineData("changed-cue")]
    [InlineData("changed-lift-readiness")]
    [InlineData("new-contact")]
    [InlineData("new-nearby-hazard")]
    [InlineData("unknown-outcome-coverage")]
    [InlineData("old-outcome-hazards")]
    [InlineData("out-of-bounds-hazard")]
    public void MovementVerificationUsesFreshGeometryAndALinkedReceipt(string scenario)
    {
        var frame = Seen();
        var groundHazard = new RectangleF(150, 148, 170, 42);
        var windows = Windows(groundHazard);
        var options = Options();
        var advice = Assert.IsType<SkullRidersFlightAdvice>(SkullRidersFlight.Choose(frame, windows, options, 2, 110));
        var receipt = new RoutineReceipt("lift-1", "fairgrounds.skull-riders.lift", 120, true, true);
        var after = frame with
        {
            Frame = frame.Frame with { ImageSha256 = new('b', 64), CapturedMs = 174 },
            Rider = new(226, 110, 20, 16)
        };
        float movement = 4;
        switch (scenario)
        {
            case "below-motion-threshold": movement = 51; break;
            case "outside-final-sweep": after = after with { Rider = new(280, 110, 20, 16) }; break;
            case "in-sweep-outside-end-region": after = after with { Rider = new(226, 129, 20, 16) }; break;
            case "wrong-context":
                after = after with { Frame = after.Frame with { Binding = after.Frame.Binding with { ContextId = "other-round" } } };
                break;
            case "wrong-receipt": receipt = receipt with { ProposalId = "other-lift" }; break;
            case "unreleased": receipt = receipt with { InputReleased = false }; break;
            case "unaccepted": receipt = receipt with { Accepted = false }; break;
            case "release-before-proposal": receipt = receipt with { TimeMs = 109 }; break;
            case "release-after-budget": receipt = receipt with { TimeMs = 121 }; break;
            case "early-window": after = after with { Frame = after.Frame with { CapturedMs = 124 } }; break;
            case "late-window": after = after with { Frame = after.Frame with { CapturedMs = 176 } }; break;
            case "late-receipt-budget": receipt = receipt with { TimeMs = 119 }; break;
            case "same-image": after = after with { Frame = after.Frame with { ImageSha256 = frame.Frame.ImageSha256 } }; break;
            case "rewritten-end-region": advice = advice with { EndRegion = new(222, 103, 32, 32) }; break;
            case "rewritten-timing": advice = advice with { Timing = new(11, 54) }; break;
            case "rewritten-horizon": advice = advice with { HorizonMs = 86 }; break;
            case "changed-hazard": windows = Windows(groundHazard, new(220, 99, 32, 35)); break;
            case "changed-cue": frame = frame with { Frame = frame.Frame with { ImageSha256 = new('c', 64) } }; break;
            case "changed-lift-readiness": frame = frame with { LiftReady = false }; break;
        }
        IReadOnlyList<RectangleF>? afterBounds = scenario switch
        {
            "new-contact" => [new(224, 112, 24, 14)],
            "new-nearby-hazard" => [new(247, 112, 24, 14)],
            "unknown-outcome-coverage" => null,
            "out-of-bounds-hazard" => [new(-10, 20, 25, 14)],
            _ => [groundHazard]
        };
        var afterHazards = new SkullRidersHazardRead(scenario == "old-outcome-hazards" ? frame.Frame : after.Frame, afterBounds);
        var result = SkullRidersFlight.VerifyMovement(frame, windows, options, 2, advice, "lift-1", receipt,
            after, afterHazards, movement, 190);
        if (scenario == "lift-observed")
        {
            var verified = Assert.IsType<SkullRidersMovementOutcome>(result);
            Assert.Equal((50f, 74d, 54d), (verified.MovementPx, verified.CueToObservationMs, verified.ReleaseToObservationMs));
        }
        else Assert.Null(result);
    }

    [Theory]
    [InlineData("pickup")]
    [InlineData("already-overlapping")]
    [InlineData("missed-contact")]
    [InlineData("only-disappeared")]
    [InlineData("only-score")]
    [InlineData("score-changed-before-contact")]
    [InlineData("another-skull-missing")]
    [InlineData("other-overlap-at-approach")]
    [InlineData("other-overlap-at-contact")]
    [InlineData("other-overlap-at-score")]
    [InlineData("unknown-visibility")]
    [InlineData("unknown-score")]
    [InlineData("other-round")]
    [InlineData("repeated-frame")]
    [InlineData("gap-too-long")]
    [InlineData("stale-result")]
    public void SkullPickupNeedsObservedContactDisappearanceAndAScoreChange(string scenario)
    {
        var scene = Seen();
        var skull = new RectangleF(270, 160, 12, 12);
        var incidental = new RectangleF(400, 160, 12, 12);
        var visible = new Dictionary<string, RectangleF> { ["target"] = skull, ["other"] = incidental };
        var approach = new SkullRidersPickupRead(scene, visible, 40);
        var contact = new SkullRidersPickupRead(scene with
        {
            Frame = scene.Frame with { CapturedMs = 145, ImageSha256 = new('b', 64) },
            Rider = new(265, 160, 20, 16)
        }, visible, 40);
        var after = new SkullRidersPickupRead(scene with
        {
            Frame = scene.Frame with { CapturedMs = 188, ImageSha256 = new('c', 64) },
            Rider = new(280, 160, 20, 16)
        }, new Dictionary<string, RectangleF> { ["other"] = incidental }, 49);
        double now = 200, maximumGap = 50;
        switch (scenario)
        {
            case "already-overlapping": approach = approach with { Scene = approach.Scene with { Rider = contact.Scene.Rider } }; break;
            case "missed-contact": contact = contact with { Scene = contact.Scene with { Rider = approach.Scene.Rider } }; break;
            case "only-disappeared": after = after with { Score = contact.Score }; break;
            case "only-score": after = after with { Skulls = visible }; break;
            case "score-changed-before-contact": contact = contact with { Score = 41 }; break;
            case "another-skull-missing": after = after with { Skulls = new Dictionary<string, RectangleF>() }; break;
            case "other-overlap-at-approach":
                approach = approach with { Skulls = new Dictionary<string, RectangleF>(visible) { ["other"] = approach.Scene.Rider } };
                break;
            case "other-overlap-at-contact":
                contact = contact with { Skulls = new Dictionary<string, RectangleF>(visible) { ["other"] = contact.Scene.Rider } };
                break;
            case "other-overlap-at-score":
                after = after with { Skulls = new Dictionary<string, RectangleF> { ["other"] = after.Scene.Rider } };
                break;
            case "unknown-visibility": after = after with { Skulls = null }; break;
            case "unknown-score": after = after with { Score = null }; break;
            case "other-round":
                after = after with { Scene = after.Scene with { Frame = after.Scene.Frame with { Binding = new("target", "geometry", "another-round") } } };
                break;
            case "repeated-frame":
                after = after with { Scene = after.Scene with { Frame = after.Scene.Frame with { ImageSha256 = approach.Scene.Frame.ImageSha256 } } };
                break;
            case "gap-too-long": maximumGap = 44; break;
            case "stale-result": now = 489; break;
        }

        var result = SkullRidersFlight.VerifyPickup("target", approach, contact, after, now, maximumGap);
        if (scenario == "pickup")
        {
            var verified = Assert.IsType<SkullRidersPickupOutcome>(result);
            Assert.Equal(("target", 40, 49, 88d, 43d, after.Scene.Frame),
                (verified.TrackId, verified.BeforeScore, verified.AfterScore, verified.ApproachToConfirmationMs,
                    verified.ContactToConfirmationMs, verified.Frame));
        }
        else Assert.Null(result);
    }

    private static SkullRidersFrame Seen() =>
        new(new(new('a', 64), 100, new(1280, 720), new("target", "geometry", "skull-riders-round"), "manual-annotation"),
            new(20, 20, 460, 280), Body, true);

    private static SkullRidersHazardWindow[] Windows(params RectangleF[] blocked) => [new(25, []), new(75, blocked)];

    private static SkullRidersFlightOption[] Options() =>
    [
        new(SkullRidersMove.Hold, [Body, Body], Body),
        new(SkullRidersMove.Left, [new(190, 160, 56, 16), new(161, 160, 49, 16)], new(165, 160, 24, 16), new(10, 54)),
        new(SkullRidersMove.Right, [new(226, 160, 56, 16), new(262, 160, 49, 16)], new(280, 160, 24, 16), new(10, 54)),
        new(SkullRidersMove.Lift, [new(226, 135, 20, 41), new(226, 100, 20, 45)], new(226, 106, 20, 24), new(10, 54))
    ];
}
