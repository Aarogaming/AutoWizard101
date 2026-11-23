using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101CombatCoachTurnTests
{
    private static W101CombatSnapshot Read(WizwalkerTarget target, int round, int index, long now,
        W101CombatPhase phase = W101CombatPhase.Planning, string? selected = null) =>
        new($"sample-{index}", target, "duel-1", round, "game-client", now, phase,
            [new("hand-1", "spell:17", W101CombatControlRole.Card, new(.4f, .6f, .1f, .2f), true),
             new("hand-2", "spell:29", W101CombatControlRole.Card, new(.5f, .6f, .1f, .2f), true),
             new("seat-1", "arachna-a", W101CombatControlRole.Enemy, new(.3f, .2f, .1f, .2f), true, true),
             new("seat-2", "arachna-b", W101CombatControlRole.Enemy, new(.6f, .2f, .1f, .2f), true, true),
             new("seat-4", "self", W101CombatControlRole.Self, new(.8f, .6f, .1f, .2f), true, true)],
            selected, CleanupConfirmed: true, PlayerSubjectId: "self");

    private static W101CombatCoachExchange Advice(W101CombatSnapshot read, string card, string enemy, long stamp = 0)
    {
        var context = new W101CoachContext(read.Id, "wizard-profile", read.EncounterId!, read.Round!.Value, stamp);
        return new(context, new(1, new(context, "self", card, new("enemy", enemy))));
    }

    [Theory]
    [InlineData("other-sample")]
    [InlineData("other-round")]
    [InlineData("other-wizard")]
    [InlineData("stale")]
    [InlineData("target-disabled")]
    [InlineData("duplicate-target")]
    [InlineData("card-disabled")]
    [InlineData("area-with-single-target")]
    [InlineData("selected")]
    public void RefusesAdviceWhenItsLiveBindingCannotBeProved(string fault)
    {
        var read = Read(new(1, 2, 3, "WizardGraphicalClient", "fixture", ""), 2, 0, 400_000_000);
        var reply = Advice(read, "spell:29", "arachna-b");
        var suggestion = reply.Result.Suggestion!;
        long now = read.ObservedUtcTicks;
        switch (fault)
        {
            case "other-sample":
                reply = reply with { Result = new(1, suggestion with { Context = suggestion.Context with { SnapshotId = "old" } }) };
                break;
            case "other-round":
                read = read with { Round = 3 };
                break;
            case "other-wizard":
                reply = reply with { Result = new(1, suggestion with { ActorSubjectId = "ally" }) };
                break;
            case "stale":
                now += TimeSpan.FromMilliseconds(1501).Ticks;
                break;
            case "target-disabled":
                read.Controls[3] = read.Controls[3] with { Alive = false };
                break;
            case "duplicate-target":
                read = read with { Controls = [.. read.Controls, read.Controls[3] with { Id = "other-seat" }] };
                break;
            case "card-disabled":
                read.Controls[1] = read.Controls[1] with { Enabled = false };
                break;
            case "area-with-single-target":
                reply = reply with { Result = new(1, suggestion with { Target = new("all_enemies", "arachna-b") }) };
                break;
            case "selected":
                read = read with { SelectedCardSubjectId = "spell:17" };
                break;
        }
        Assert.Null(W101CombatCoachTurn.Resolve(read, reply, now));
    }

    [Fact]
    public void AreaAdviceSelectsTheCardWithoutAssigningAnEnemySeat()
    {
        var read = Read(new(1, 2, 3, "WizardGraphicalClient", "fixture", ""), 2, 0, 400_000_000);
        var reply = Advice(read, "spell:29", "arachna-b");
        reply = reply with { Result = new(1, reply.Result.Suggestion! with { Target = new("all_enemies") }) };
        var plan = Assert.IsType<W101CombatTurnPlan>(W101CombatCoachTurn.Resolve(read, reply, read.ObservedUtcTicks));
        Assert.Equal("spell:29", plan.ControlSubjectId);
        Assert.Null(plan.TargetSubjectId);
        read.Controls[2] = read.Controls[2] with { Alive = false };
        read.Controls[3] = read.Controls[3] with { Alive = false };
        Assert.Null(W101CombatCoachTurn.Resolve(read, reply, read.ObservedUtcTicks));
    }

    [Fact]
    public async Task TwoArachnaTargetsUseFreshPlansAndOneSchedulerLease()
    {
        var root = Path.Combine(Path.GetTempPath(), "coach-turn-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(root);
        try
        {
            var image = Path.Combine(root, "WizardGraphicalClient.exe");
            File.WriteAllText(image, "inert identity fixture");
            var target = new WizwalkerTarget(123, 42, 100, "WizardGraphicalClient", image, GameExperiments.Digest(image));
            var utc = DateTime.UtcNow.Ticks;
            long time = 1000;
            long Now() => utc + time * TimeSpan.TicksPerMillisecond;
            var readIndex = 0;
            var sent = new List<W101CombatDispatch>();
            var issued = new List<int>();
            GameInputLease? owner = null;
            var runtime = new W101CombatTurnRuntime(_ => true, () => 1, (_, _) => true,
                (context, _, _, _) =>
                {
                    owner ??= context.Input;
                    Assert.NotNull(owner);
                    Assert.Same(owner, GameInputLease.Current);
                    Assert.Same(owner, context.Input);
                    var index = readIndex++;
                    time += 150;
                    var round = index < 4 ? 1 : 2;
                    var phase = index switch
                    {
                        2 or 3 or 7 or 8 => W101CombatPhase.Targeting,
                        9 => W101CombatPhase.Victory,
                        _ => W101CombatPhase.Planning
                    };
                    var selected = phase == W101CombatPhase.Targeting ? (round == 1 ? "spell:29" : "spell:17") : null;
                    var snapshot = Read(target, round, index, Now(), phase, selected);
                    if (index == 4) snapshot = snapshot with
                    {
                        ActionObserved = new(1, "self",
                        W101CombatActionOutcome.SpellCast, "spell:29", "arachna-b", Now())
                    };
                    if (index == 9) snapshot = snapshot with
                    {
                        ActionObserved = new(2, "self",
                        W101CombatActionOutcome.SpellCast, "spell:17", "arachna-a", Now())
                    };
                    return Task.FromResult(snapshot);
                }, (_, _) => throw new InvalidOperationException("The prior planner must be replaced."),
                (action, context, gate, _) =>
                {
                    Assert.Same(owner, context.Input);
                    Assert.True(gate());
                    sent.Add(action);
                    time += 25;
                    return Task.FromResult(new RoutineReceipt(action.ProposalId, action.ActionId, time, true, true));
                },
                () => time, Now, (delay, _) => { time += delay; return Task.CompletedTask; });
            var connected = W101CombatCoachTurn.Connect(runtime, (read, _) =>
            {
                var round = read.Round!.Value;
                issued.Add(round);
                return Task.FromResult<W101CombatCoachExchange?>(Advice(read,
                    round == 1 ? "spell:29" : "spell:17", round == 1 ? "arachna-b" : "arachna-a", time));
            });
            await using var scheduler = new OperationScheduler(root, Path.Combine(root, "locks"));
            var job = W101CombatBattleOperation.Prepare(target, true, connected);
            var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;
            Assert.Equal(OperationState.Completed, receipt.State);
            Assert.Equal(new[] { 1, 1, 2, 2 }, issued);
            Assert.Equal(new[] { "spell:29", "arachna-b", "spell:17", "arachna-a" }, sent.Select(action => action.Control.SubjectId));
            Assert.Equal(new[] { "sample-1", "sample-3", "sample-6", "sample-8" }, sent.Select(action => action.SnapshotId));
            using var report = JsonDocument.Parse(File.ReadAllBytes(Assert.Single(receipt.Artifacts)));
            Assert.Equal(2, report.RootElement.GetProperty("observedSpellCasts").GetInt32());
            Assert.True(report.RootElement.GetProperty("battleVerified").GetBoolean());
        }
        finally
        {
            Directory.Delete(root, recursive: true);
        }
    }
}
