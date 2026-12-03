using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101QuestPotionRecoveryTests
{
    private static readonly WizwalkerTarget Target = new(1, 77, 100, "WizardGraphicalClient", "inert",
        "d410a2463e7ff0e221d6d11ca10fa53de265abd17cacfba211f9eeca8ec8511a");
    private static readonly string Owner = new('c', 64);

    // The resource scan finishes after the UI panel observation, as in the saved native reads.
    private static W101UiTreeResult Reading(long acquired, int health, int mana, double charge, string owner,
        bool menu = false, bool dialogue = false, int hpMax = 1022)
    {
        long sampled = acquired + 10;
        var states = new Dictionary<string, bool?> { ["menu"] = menu, ["dialogue"] = dialogue };
        Dictionary<string, W101ResourcePair> resources = new()
        {
            ["health"] = new(health, hpMax),
            ["mana"] = new(mana, 76),
            ["potions"] = new(charge, 2)
        };
        return new(1, Guid.NewGuid().ToString("N"), W101UiTreeOperation.Version, WizwalkerOperation.SourceSha256,
            Target, "observed", "ok", false, states, acquired + 1, acquired, 50, true, true, 2, 2, 0, states,
            StableQuestContext: new("Defeat Detolli the Destroyer and Collect Scorched Earth Charm in Forlorn Tayg", null, false),
            Resources: new("observed", sampled, resources, resources.ToDictionary(p => p.Key, p => p.Value.Current),
                "hud-controls-and-correlated-stats"),
            ResourceCandidate: JsonSerializer.SerializeToElement(new
            {
                status = "candidate",
                layout = "d410-property-registration-candidate",
                observedUtcTicks = sampled,
                wizardIdentity = new
                {
                    status = "observed",
                    source = "client-object-registry-v1",
                    characterKey = owner,
                    statsMatched = true,
                    readCalls = 24,
                    readBytes = 384
                },
                namedFields = new[]
                {
                    new { name = "m_currentGold", offset = 116, dataType = "int32", quality = "candidate", value = 1136 },
                    new { name = "m_referenceLevel", offset = 324, dataType = "int32", quality = "candidate", value = 10 },
                    new { name = "m_schoolID", offset = 328, dataType = "uint32", quality = "candidate", value = 2343174 }
                }
            }));
    }

    [Theory]
    [InlineData("immediate", 1, nameof(OperationState.Completed))]
    [InlineData("dungeon-fractional", 1, nameof(OperationState.Completed))]
    [InlineData("delayed", 1, nameof(OperationState.Completed))]
    [InlineData("vitals-only", 1, nameof(OperationState.Unknown))]
    [InlineData("bottle-only", 1, nameof(OperationState.Unknown))]
    [InlineData("partial-health", 1, nameof(OperationState.Unknown))]
    [InlineData("partial-charge", 1, nameof(OperationState.Unknown))]
    [InlineData("two-bottles", 1, nameof(OperationState.Unknown))]
    [InlineData("different-wizard", 1, nameof(OperationState.Unknown))]
    [InlineData("different-max", 1, nameof(OperationState.Unknown))]
    [InlineData("other-epoch", 1, nameof(OperationState.Unknown))]
    [InlineData("cached-reading", 1, nameof(OperationState.Unknown))]
    [InlineData("before-release", 1, nameof(OperationState.Unknown))]
    [InlineData("no-owner", 0, nameof(OperationState.Interrupted))]
    [InlineData("stale", 0, nameof(OperationState.Interrupted))]
    [InlineData("empty", 0, nameof(OperationState.Interrupted))]
    [InlineData("full", 0, nameof(OperationState.Interrupted))]
    [InlineData("menu", 0, nameof(OperationState.Interrupted))]
    [InlineData("dialogue", 0, nameof(OperationState.Interrupted))]
    [InlineData("unreleased", 1, nameof(OperationState.CleanupFailed))]
    public async Task QuestUsesOneFlaskAndWaitsForIndependentRecovery(string scenario, int expectedClicks, string expectedState)
    {
        var expected = Enum.Parse<OperationState>(expectedState);
        using var hub = new MaelstromDataHub();
        var directory = Directory.CreateTempSubdirectory();
        try
        {
            long now = new DateTime(2026, 11, 20, 12, 0, 0, DateTimeKind.Utc).Ticks;
            var pump = new MaelstromDataHubObservationPump(hub);
            int clicks = 0, waits = 0;
            void Publish(W101UiTreeResult reading)
            {
                Assert.True(pump.IngestUiTree(reading, receivedUtcTicks: now));
            }
            var baseline = Reading(now - 100, scenario == "full" ? 1022 : 200, scenario == "full" ? 76 : 24,
                scenario switch { "empty" => .75, "dungeon-fractional" => 1.5, _ => 2 }, Owner,
                scenario == "menu", scenario == "dialogue");
            if (scenario == "no-owner") baseline = baseline with { ResourceCandidate = null };
            Publish(baseline);
            if (scenario == "stale") now += 3 * TimeSpan.TicksPerSecond;
            bool dungeon = scenario == "dungeon-fractional";
            var session = new W101ProgressionSessionState { InDungeonInstance = dungeon, ActiveDungeonName = dungeon ? "Mount Olympus" : null };
            var decision = new W101ProgressionDecisionView("quest", dungeon ? "DivertToCommonsRefill" : "ConsumePotion",
                JsonSerializer.SerializeToElement(new { }), "replay");
            if (scenario == "immediate")
            {
                var proposal = await new MaelstromCapabilityRouter(hub, utcTicks: () => now).DispatchAsync(new CapabilityRequest("progression.evaluate"));
                decision = W101ProgressionConductorOperation.ParseDecisionJson(Assert.IsType<string>(proposal.Payload))!;
                Assert.Equal("ConsumePotion", decision.ActionKind);
            }
            var bindings = new W101ProgressionStepBindings(Target, _ => true, () => 1, (_, _) => true,
                hub.Borrow, () => throw new InvalidOperationException(), (_, _, _, _) => throw new InvalidOperationException(),
                (_, _, ready, _) =>
                {
                    Assert.True(ready());
                    clicks++;
                    now += TimeSpan.TicksPerMillisecond;
                    return Task.FromResult(new RoutineReceipt("replay", "potion", 1, true, scenario != "unreleased"));
                }, (_, _, _, _, _) => throw new InvalidOperationException(), () => 1,
                (delay, _) =>
                {
                    waits++;
                    now += delay * TimeSpan.TicksPerMillisecond;
                    if (scenario == "cached-reading" || (scenario == "delayed" && waits < 3)) return Task.CompletedTask;
                    if (scenario == "other-epoch") Publish(baseline with { Loading = true });
                    long stamp = scenario == "before-release" ? baseline.StatesObservedUtcTicks : now - 100;
                    Publish(Reading(stamp, scenario == "bottle-only" ? 200 : scenario == "partial-health" ? 1021 : 1022,
                        76, scenario switch { "vitals-only" => 2, "partial-charge" => 1.25, "two-bottles" => 0, "dungeon-fractional" => .5, _ => 1 },
                        scenario == "different-wizard" ? new string('d', 64) : Owner, hpMax: scenario == "different-max" ? 1100 : 1022));
                    return Task.CompletedTask;
                }, PollMilliseconds: 1000, UtcTicks: () => now);
            await using var scheduler = new OperationScheduler(directory.FullName, Path.Combine(directory.FullName, "locks"));
            var request = new OperationRequest(Guid.NewGuid().ToString("N"), "quest-replay", "1", 30, true,
                W101QuestStep.TargetBinding(Target), new Dictionary<string, string>());
            var receipt = await scheduler.Submit(request, (ctx, token) =>
                W101ProgressionStepDispatcher.ExecuteStepAsync(ctx, decision, session, bindings, token)).Completion;
            Assert.True(expected == receipt.State, receipt.Message);
            Assert.Equal(expectedClicks, clicks);
            if (scenario == "delayed") Assert.Equal(3, waits);
            if (expected is OperationState.Completed or OperationState.Unknown)
            {
                using var evidence = JsonDocument.Parse(File.ReadAllBytes(Assert.Single(receipt.Artifacts)));
                Assert.Equal(expected == OperationState.Completed, evidence.RootElement.GetProperty("verified").GetBoolean());
            }
        }
        finally { directory.Delete(true); }
    }

    [Theory]
    [InlineData("delayed", nameof(OperationState.Completed), 1)]
    [InlineData("stock-unchanged", nameof(OperationState.Unknown), 1)]
    [InlineData("wrong-wizard", nameof(OperationState.Unknown), 1)]
    [InlineData("missing-baseline", nameof(OperationState.Interrupted), 0)]
    [InlineData("baseline-arrives", nameof(OperationState.Completed), 1)]
    [InlineData("unreleased", nameof(OperationState.CleanupFailed), 1)]
    [InlineData("rejected", nameof(OperationState.Failed), 1)]
    public async Task WholeGameWaitsForTheSameWizardsRecovery(string scenario, string expectedState, int expectedClicks)
    {
        var expected = Enum.Parse<OperationState>(expectedState);
        var directory = Directory.CreateTempSubdirectory();
        try
        {
            var exe = Path.Combine(directory.FullName, "inert.exe");
            File.WriteAllText(exe, "offline integration fixture");
            var target = Target with { ImagePath = exe, ImageSha256 = GameExperiments.Digest(exe) };
            var profileId = Guid.NewGuid().ToString("N");
            long now = DateTime.UtcNow.Ticks;
            int clicks = 0, polls = 0;
            using var hub = new MaelstromDataHub();
            void Publish(int health, int mana, int bottles, string wizard)
            {
                var subject = new W101WizardSubject(profileId, "Luke", "Fire", 1, now, wizard);
                var flask = new W101PotionSnapshot(target, now, bottles, 2, wizard, VisitId: Guid.NewGuid().ToString("N"));
                var reading = new W101PotionsObservation(flask, new(health, 1022), new(mana, 76), now);
                hub.PublishFacts(new("wizard101", W101QuestStep.TargetBinding(target), new DateTime(now, DateTimeKind.Utc),
                    new()
                    {
                        ["health"] = JsonSerializer.SerializeToElement(health),
                        ["health.max"] = JsonSerializer.SerializeToElement(1022),
                        ["mana"] = JsonSerializer.SerializeToElement(mana),
                        ["mana.max"] = JsonSerializer.SerializeToElement(76),
                        ["potions"] = JsonSerializer.SerializeToElement(bottles),
                        ["dialogue"] = JsonSerializer.SerializeToElement(false),
                        ["menu"] = JsonSerializer.SerializeToElement(false),
                        [W101PotionsEvidence.ObservationFact] = JsonSerializer.SerializeToElement(reading)
                    },
                    W101FactsMapper.UiProducer, subject));
            }
            if (scenario is not ("missing-baseline" or "baseline-arrives")) Publish(200, 24, 2, Owner);
            hub.PublishResources(r => r with { HealthRatio = .2, ManaRatio = .3, Potions = 2 });
            var bindings = new W101WholeGameBindings(target, _ => true, () => 1, (_, _) => true,
                hub, new MaelstromCapabilityRouter(hub), (_, _, _, _) => throw new InvalidOperationException(),
                (_, _, ready, _) =>
                {
                    Assert.True(ready());
                    clicks++;
                    now += TimeSpan.TicksPerMillisecond;
                    return Task.FromResult(new RoutineReceipt("replay", "potion", 1, scenario != "rejected", scenario != "unreleased"));
                }, (_, _, _, _, _) => throw new InvalidOperationException(), () => 1, () => now,
                (ms, _) =>
                {
                    now += ms * TimeSpan.TicksPerMillisecond;
                    if (clicks == 0 && scenario == "baseline-arrives") Publish(200, 24, 2, Owner);
                    if (clicks > 0 && ++polls >= 3)
                        Publish(1022, 76, scenario == "stock-unchanged" ? 2 : 1, scenario == "wrong-wizard" ? new string('d', 64) : Owner);
                    return Task.CompletedTask;
                });
            var ticks = scenario is "missing-baseline" or "baseline-arrives" or "wrong-wizard" or "stock-unchanged" ? 2 : 1;
            var job = W101WholeGameConductor.ComposeAutopilotJob(bindings, true, new(MaxTicksPerRun: ticks));
            await using var scheduler = new OperationScheduler(directory.FullName, Path.Combine(directory.FullName, "locks"));
            var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;
            Assert.True(receipt.State == expected, $"{receipt.State}: {receipt.Message}");
            Assert.Equal(expectedClicks, clicks);
            var report = Assert.Single(receipt.Artifacts, path => Path.GetFileName(path) == "autopilot-loop-report.json");
            using var loop = JsonDocument.Parse(File.ReadAllBytes(report));
            var steps = loop.RootElement.GetProperty("receipts").EnumerateArray().ToArray();
            Assert.All(steps, step => Assert.Equal("ConsumePotion", step.GetProperty("actionKind").GetString()));
            Assert.Equal(scenario is "missing-baseline" or "baseline-arrives" ? 2 : 1, steps.Length);
            if (expected is OperationState.Unknown or OperationState.Completed)
            {
                using var evidence = JsonDocument.Parse(File.ReadAllBytes(Assert.Single(receipt.Artifacts, path => Path.GetFileName(path) == "potion-recovery.json")));
                Assert.Equal(expected == OperationState.Completed, evidence.RootElement.GetProperty("verified").GetBoolean());
                if (expected == OperationState.Completed) Assert.Equal(3, polls);
            }
        }
        finally { directory.Delete(true); }
    }

    [Theory]
    [InlineData(true)]
    [InlineData(false)]
    public async Task QuestRechecksMissingBaselineButDoesNotRetryAnUnverifiedClick(bool releasedClick)
    {
        var directory = Directory.CreateTempSubdirectory();
        try
        {
            string exe = Path.Combine(directory.FullName, "inert.exe");
            File.WriteAllText(exe, "offline");
            var target = Target with { ImagePath = exe, ImageSha256 = GameExperiments.Digest(exe) };
            using var hub = new MaelstromDataHub();
            var values = JsonSerializer.Deserialize<Dictionary<string, JsonElement>>(
                """{"health":200,"health.max":1022,"potions":1,"quest.objective":"Defeat Apollo in Mount Olympus"}""")!;
            hub.PublishFacts(new JobFacts("wizard101", W101QuestStep.TargetBinding(target), DateTime.UtcNow, values, "offline"));
            int calls = 0, waits = 0;
            var runtime = new W101ProgressionRuntime(_ => true, () => 1, (_, _) => true, hub.Borrow,
                (_, decision, _, _) =>
                {
                    Assert.Equal("ConsumePotion", decision.ActionKind);
                    calls++;
                    if (calls == 1)
                        return Task.FromResult(new OperationOutcome(OperationState.Interrupted, W101ProgressionStepDispatcher.AwaitPotionBaseline, []));
                    return Task.FromResult(releasedClick
                        ? new OperationOutcome(OperationState.Unknown, "potion-released-recovery-unverified", [])
                        : new OperationOutcome(OperationState.Interrupted, W101ProgressionStepDispatcher.AwaitPotionBaseline, []));
                }, () => 1000 + calls * 50, (_, _) => { waits++; return Task.CompletedTask; }, Router: new MaelstromCapabilityRouter(hub));
            await using var scheduler = new OperationScheduler(directory.FullName, Path.Combine(directory.FullName, "locks"));
            var job = W101ProgressionConductorOperation.Prepare(target, true, runtime, new(), new W101ProgressionLimits(MaximumCycles: 3));
            var receipt = await scheduler.Submit(job.Request, job.Execute).Completion;
            Assert.Equal(releasedClick ? OperationState.Unknown : OperationState.Interrupted, receipt.State);
            Assert.Equal(releasedClick ? 2 : 3, calls);
            Assert.Equal(calls - 1, waits);
        }
        finally { directory.Delete(true); }
    }
}
