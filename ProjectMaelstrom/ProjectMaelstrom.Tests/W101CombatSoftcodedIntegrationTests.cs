using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Onboarding;
using ProjectMaelstrom.Routing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101CombatSoftcodedIntegrationTests : IDisposable
{
    private readonly string _tempDir = Path.Combine(Path.GetTempPath(), "maelstrom-softcoded-" + Guid.NewGuid().ToString("N"));

    public W101CombatSoftcodedIntegrationTests()
    {
        Directory.CreateDirectory(_tempDir);
    }

    [Fact]
    public async Task SaveAndLoadPackPersistsCombatKnowledgeIntoDataHubAndRouter()
    {
        using var hub = new MaelstromDataHub();
        var router = new MaelstromCapabilityRouter(hub);

        var customKnowledge = """
        {
          "pack_id": "w101.custom.bosses",
          "version": 2,
          "boss_profiles": [
            {
              "boss_name": "Custom Trap Hater",
              "cheats": [
                {
                  "name": "Forbid All Traps",
                  "trigger": { "RoundNumber": { "modulo": 1, "offset": 0 } },
                  "phase": "ImmediateReaction",
                  "effect": "RemoveWards",
                  "counter_constraint": "ForbidTraps"
                }
              ]
            }
          ]
        }
        """;

        string packDir = Path.Combine(_tempDir, "pack-alpha");
        var saveOutcome = await router.DispatchAsync(new CapabilityRequest(
            Capability: "onboard.save-pack",
            Context: "Wizard101",
            AssetDirectory: packDir,
            CombatKnowledgeJson: customKnowledge));

        Assert.True(saveOutcome.Executed);
        var savedManifest = Assert.IsType<OnboardedPackManifest>(saveOutcome.Payload);
        Assert.Equal("combat_knowledge.json", savedManifest.CombatKnowledgeFile);
        Assert.True(File.Exists(Path.Combine(packDir, "combat_knowledge.json")));
        Assert.Contains("Custom Trap Hater", hub.Borrow().CombatKnowledgePackJson);

        // Fresh hub + router loads the pack and automatically publishes CombatKnowledgePackJson
        using var reloadedHub = new MaelstromDataHub();
        var reloadedRouter = new MaelstromCapabilityRouter(reloadedHub);
        var loadOutcome = await reloadedRouter.DispatchAsync(new CapabilityRequest(
            Capability: "onboard.load-pack",
            AssetDirectory: packDir));

        Assert.True(loadOutcome.Executed);
        Assert.Contains("w101.custom.bosses", reloadedHub.Borrow().CombatKnowledgePackJson);
        Assert.Contains(reloadedRouter.Registry.List(), d => d.Name == "combat.knowledge-default");
        Assert.Contains(reloadedRouter.Registry.List(), d => d.Name == "combat.evaluate-aux");
    }

    [Fact]
    public void CorroborateHandWithVisionFiltersEmptySlotsAndPropagatesCastabilityAndEnchantment()
    {
        var cards = new[]
        {
            new CombatCardState("Firecat", "Fire", "Attack", 1, BaseDamage: 100, IsCastable: true, IsEnchanted: false, HandIndex: 0),
            new CombatCardState("Meteor Strike", "Fire", "Attack", 4, BaseDamage: 320, IsAoe: true, IsCastable: true, IsEnchanted: false, HandIndex: 1),
            new CombatCardState("Ghost Card", "Fire", "Attack", 2, BaseDamage: 180, IsCastable: true, IsEnchanted: false, HandIndex: 2),
        };

        var vision = new[]
        {
            new MaelstromHandSlotObservation { SlotIndex = 0, IsOccupied = 1, IsCastable = 1, IsEnchanted = 1, MeanLuma = 0.7f, MeanChroma = 0.4f },
            new MaelstromHandSlotObservation { SlotIndex = 1, IsOccupied = 1, IsCastable = 0, IsEnchanted = 0, MeanLuma = 0.25f, MeanChroma = 0.05f },
            new MaelstromHandSlotObservation { SlotIndex = 2, IsOccupied = 0, IsCastable = 0, IsEnchanted = 0, MeanLuma = 0.05f, MeanChroma = 0.01f },
        };

        var corroborated = W101TelemetryBridge.CorroborateHandWithVision(cards, vision);
        Assert.Equal(2, corroborated.Count);
        Assert.True(corroborated[0].IsCastable);
        Assert.True(corroborated[0].IsEnchanted);
        Assert.False(corroborated[1].IsCastable);
    }

    [Fact]
    public void AllowDiscardGuardSuppressesBackgroundRightClickDiscardAndFallsBackToPass()
    {
        var controls = new List<W101CombatControl>
        {
            new("self-local", "wizard-1", W101CombatControlRole.Self, new(.2f, .2f, .1f, .1f), true, true),
            new("enemy-local", "enemy-1", W101CombatControlRole.Enemy, new(.6f, .2f, .1f, .1f), true, true),
            new("pass-local", "pass", W101CombatControlRole.Pass, new(.5f, .8f, .1f, .1f), true),
        };
        var hand = new List<W101CombatPlanningCard>();
        for (int i = 0; i < 6; i++)
        {
            string cid = $"card-{i}";
            controls.Add(new($"local-{cid}", cid, W101CombatControlRole.Card, new(.1f * i, .7f, .08f, .15f), false));
            hand.Add(new(cid, new("Stormzilla", "Storm", "Attack", 5, BaseDamage: 600, IsCastable: false, HandIndex: i), W101CombatControlRole.Enemy));
        }

        var snapshot = new W101CombatSnapshot(
            "obs-bg-1",
            new(123, 101, 234, "WizardGraphicalClient", "unused", "digest"),
            "duel-bg",
            1,
            "geom-1",
            1000,
            W101CombatPhase.Planning,
            controls.ToArray(),
            CleanupConfirmed: true,
            PlayerSubjectId: "wizard-1");

        var facts = new W101CombatPlanningFacts(
            "obs-bg-1",
            new("wizard-1", new("Player", "Fire", 500, 500, NormalPips: 1, PowerPips: 0, IsClient: true, BattleSlot: 4,
                ActiveBlades: [], ActiveShields: [], ActiveTraps: [], ActiveWeaknesses: [])),
            [new("enemy-1", new("Mob", "Ice", 400, 400, NormalPips: 1, PowerPips: 0, IsClient: false, BattleSlot: 0,
                ActiveBlades: [], ActiveShields: [], ActiveTraps: [], ActiveWeaknesses: []))],
            hand);

        var fgPlan = W101CombatPlanning.Plan(snapshot, facts, allowDiscard: true);
        Assert.NotNull(fgPlan);
        Assert.Equal(W101CombatPlanKind.Discard, fgPlan!.Kind);

        var bgPlan = W101CombatPlanning.Plan(snapshot, facts, allowDiscard: false);
        Assert.NotNull(bgPlan);
        Assert.Equal(W101CombatPlanKind.Pass, bgPlan!.Kind);
        Assert.Equal("pass", bgPlan.ControlSubjectId);
    }

    [Fact]
    public async Task BattleOperationTracksSpentCardSubjectsAcrossVerifiedRounds()
    {
        string image = Path.Combine(_tempDir, "WizardGraphicalClient.exe");
        File.WriteAllText(image, "inert test identity");
        var target = new WizwalkerTarget(123, 42, 100, "WizardGraphicalClient", image, GameExperiments.Digest(image));
        long utc = new DateTime(2026, 11, 27, 12, 0, 0, DateTimeKind.Utc).Ticks;
        double time = 1000;
        var sent = new List<W101CombatDispatch>();
        var plannedRounds = new List<int>();
        var states = new (W101CombatPhase Phase, int Round)[]
        {
            (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Planning, 1),
            (W101CombatPhase.Planning, 2),
            (W101CombatPhase.Planning, 2),
            (W101CombatPhase.Planning, 2),
            (W101CombatPhase.Victory, 2),
        };
        int reads = 0;
        int observedDispatches = 0;

        var runtime = new W101CombatTurnRuntime(
            _ => true,
            () => 1u,
            (_, _) => true,
            (_, _, _, _) =>
            {
                int idx = reads++;
                time += 150;
                var st = states[Math.Min(idx, states.Length - 1)];
                var snap = new W101CombatSnapshot(
                    "snap-" + idx,
                    target,
                    "enc-spent",
                    st.Round,
                    "1280x720.client",
                    utc + (long)(time * TimeSpan.TicksPerMillisecond),
                    st.Phase,
                    [
                        new("pass-" + idx, "pass", W101CombatControlRole.Pass, new(.5f, .8f, .1f, .1f), true),
                        new("card-" + idx, "spell-r" + st.Round, W101CombatControlRole.Card, new(.1f, .7f, .1f, .2f), true),
                        new("wiz-" + idx, "wizard-1", W101CombatControlRole.Self, new(.25f, .4f, .1f, .1f), true, Alive: true),
                    ],
                    CleanupConfirmed: true,
                    PlayerSubjectId: "wizard-1");

                if (observedDispatches < sent.Count)
                {
                    var last = sent[^1];
                    observedDispatches = sent.Count;
                    snap = snap with
                    {
                        ActionObserved = new(
                            plannedRounds[^1],
                            "wizard-1",
                            W101CombatActionOutcome.SpellCast,
                            last.Control.SubjectId,
                            null,
                            snap.ObservedUtcTicks),
                    };
                }
                return Task.FromResult(snap);
            },
            (snap, _) =>
            {
                plannedRounds.Add(snap.Round!.Value);
                return Task.FromResult<W101CombatTurnPlan?>(new(snap.Id, W101CombatPlanKind.Card, "spell-r" + snap.Round));
            },
            (action, _, gate, _) =>
            {
                Assert.True(gate());
                sent.Add(action);
                time += 40;
                return Task.FromResult(new RoutineReceipt(action.ProposalId, action.ActionId, time, true, true));
            },
            () => time,
            () => utc + (long)(time * TimeSpan.TicksPerMillisecond),
            (delay, token) =>
            {
                token.ThrowIfCancellationRequested();
                time += delay;
                return Task.CompletedTask;
            });

        IReadOnlyList<string> latestSpent = Array.Empty<string>();
        await using var scheduler = new OperationScheduler(_tempDir, Path.Combine(_tempDir, "locks"));
        var prepared = W101CombatBattleOperation.Prepare(
            target,
            true,
            runtime,
            new W101CombatBattleLimits(MaximumReads: 16, TurnLimits: new(MaximumReads: 8)),
            onSpentCardsUpdated: spent => latestSpent = spent);

        var receipt = await scheduler.Submit(prepared.Request, prepared.Execute).Completion;
        Assert.Equal(OperationState.Completed, receipt.State);
        Assert.Equal(new[] { "spell-r1", "spell-r2" }, latestSpent);

        using var doc = JsonDocument.Parse(File.ReadAllBytes(receipt.Artifacts[0]));
        string[] spentJson = doc.RootElement
            .GetProperty("spentCardSubjects")
            .EnumerateArray()
            .Select(e => e.GetString() ?? string.Empty)
            .ToArray();
        Assert.Equal(new[] { "spell-r1", "spell-r2" }, spentJson);
    }

    public void Dispose()
    {
        try
        {
            if (Directory.Exists(_tempDir))
                Directory.Delete(_tempDir, recursive: true);
        }
        catch
        {
            // Best-effort temp cleanup.
        }
    }
}
