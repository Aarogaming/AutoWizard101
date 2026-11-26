using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class W101PotionMotionCardTests
{
    private static JobCardSpec NewPotionMotionCard(string? mode = "refill-potions", string? score = "1000", string? timeout = "120") =>
        new(Guid.NewGuid().ToString("N"), "w101.minigame.potion-motion", "Potion Motion", InDeck: true,
            Settings: new()
            {
                ["refillMode"] = mode ?? "refill-potions",
                ["targetScore"] = score ?? "1000",
                ["timeoutSeconds"] = timeout ?? "120"
            });

    [Fact]
    public void DefaultRoutines_PotionMotionCardIsUndealtAndUnbound()
    {
        var routines = JobDeckRoutines.Create();
        var routine = Assert.Single(routines, r => r.Info.Id == "w101.minigame.potion-motion");
        Assert.False(routine.Info.Available);
        Assert.True(routine.Info.WritesGame);

        var card = NewPotionMotionCard();
        Assert.Throws<InvalidOperationException>(() => routine.Prepare(card, null));
    }

    [Theory]
    [InlineData("invalid-mode", "1000", "120")]
    [InlineData("refill-potions", "99", "120")]
    [InlineData("refill-potions", "1000001", "120")]
    [InlineData("refill-potions", "1000", "29")]
    [InlineData("refill-potions", "1000", "301")]
    public void Validation_RejectsInvalidSettings(string mode, string score, string timeout)
    {
        var routines = JobDeckRoutines.Create();
        var routine = Assert.Single(routines, r => r.Info.Id == "w101.minigame.potion-motion");
        var card = NewPotionMotionCard(mode, score, timeout);
        Assert.Throws<InvalidDataException>(() => routine.Validate(card));
    }

    [Theory]
    [InlineData("refill-potions", "100", "30")]
    [InlineData("target-score", "5000", "120")]
    [InlineData("full-game", "1000000", "300")]
    public void Validation_AcceptsValidBounds(string mode, string score, string timeout)
    {
        var routines = JobDeckRoutines.Create();
        var routine = Assert.Single(routines, r => r.Info.Id == "w101.minigame.potion-motion");
        var card = NewPotionMotionCard(mode, score, timeout);
        routine.Validate(card);
    }

    [Theory]
    [InlineData(null, null)]
    [InlineData("", null)]
    [InlineData("120", 120)]
    public void NewPotionMotionCardsFinishNaturallyAndHonorSavedTimeouts(string? savedTimeout, int? expectedTimeout)
    {
        var card = NewPotionMotionCard() with { Settings = new() };
        if (savedTimeout is not null) card.Settings!["timeoutSeconds"] = savedTimeout;
        var routine = Assert.Single(JobDeckRoutines.Create(), value => value.Info.Id == card.RoutineId);

        routine.Validate(card);

        Assert.Equal("full-game", JobDeckRoutines.PotionMotionMode(card));
        Assert.Equal(expectedTimeout, JobDeckRoutines.PotionMotionTimeout(card));
        Assert.True(JobDeckHost.UsesStartObservation(card, questEnabled: false, fairgroundsEnabled: true, factsStale: false));
        Assert.Equal(expectedTimeout is null, W101FairgroundsRuntime.FullGameRunsWithoutDeadline(
            false, null, true, JobDeckRoutines.PotionMotionTimeout(card)));
    }

    [Theory]
    [InlineData(true, null, true)]
    [InlineData(true, 5, false)]
    [InlineData(false, null, false)]
    public void ConjurationDefaultLeavesTestCutoffsOptIn(bool fullGame, int? stopLevel, bool expected)
    {
        Assert.Equal(expected, W101FairgroundsRuntime.FullGameRunsWithoutDeadline(fullGame, stopLevel, false, null));
    }

    [Fact]
    public void TrustedFairgroundsAdapter_PreparesDeckJobWhenReady()
    {
        var called = false;
        var request = new OperationRequest("test-request-id", "w101.fairgrounds.visit", "test-version", 125, true, "target-1", new Dictionary<string, string>());
        var prepared = new PreparedDeckJob(request, (_, _) => Task.FromResult(new OperationOutcome(OperationState.Completed, "Fairgrounds test completed.", [])));

        var routines = JobDeckRoutines.Create(
            fairgrounds: (c, f) =>
            {
                called = true;
                return prepared;
            },
            fairgroundsBlock: (c, f) => null);

        var routine = Assert.Single(routines, r => r.Info.Id == "w101.minigame.potion-motion");
        Assert.True(routine.Info.Available);
        Assert.Null(routine.Eligibility!(NewPotionMotionCard(), null));

        var job = routine.Prepare(NewPotionMotionCard(), null);
        Assert.True(called);
        Assert.Equal("w101.fairgrounds.visit", job.Request.Operation);
    }

    [Fact]
    public void Blocker_RejectsPreparationWhenBlocked()
    {
        const string blocker = "Connect Wizard101 and explicitly enable Fairgrounds actions.";
        var routines = JobDeckRoutines.Create(
            fairgrounds: (c, f) => throw new InvalidOperationException("Should not prepare"),
            fairgroundsBlock: (c, f) => blocker);

        var routine = Assert.Single(routines, r => r.Info.Id == "w101.minigame.potion-motion");
        Assert.True(routine.Info.Available);
        Assert.Equal(blocker, routine.Eligibility!(NewPotionMotionCard(), null));
        var ex = Assert.Throws<InvalidOperationException>(() => routine.Prepare(NewPotionMotionCard(), null));
        Assert.Equal(blocker, ex.Message);
    }
}
