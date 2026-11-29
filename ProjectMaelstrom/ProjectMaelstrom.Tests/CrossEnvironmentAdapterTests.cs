using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class CrossEnvironmentAdapterTests
{
    private static string TempDir()
    {
        string dir = Path.Combine(Path.GetTempPath(), "maelstrom-xenv-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(dir);
        return dir;
    }

    /// <summary>
    /// One unchanged game-neutral Approach -> Interact -> Verify card stack shared across environments.
    /// </summary>
    private static Dictionary<string, SubDeckDefinition> BuildUnchangedCardCatalog() => new(StringComparer.Ordinal)
    {
        ["deck.approach"] = new("deck.approach", "Approach Target",
        [
            new("a1", "MoveForward", LeafActionId: "MoveForward", CostUnits: 2),
            new("a2", "VerifyArrival", LeafActionId: "VerifyArrival", CostUnits: 1),
        ]),
        ["deck.approach-interact-verify"] = new("deck.approach-interact-verify", "Approach -> Interact -> Verify",
        [
            new("s1", "Approach", SubDeckId: "deck.approach", CostUnits: 0),
            new("s2", "Interact", LeafActionId: "Interact", CostUnits: 1),
            new("s3", "VerifyInteraction", LeafActionId: "VerifyInteraction", CostUnits: 1),
        ]),
    };

    private static async Task<OperationReceipt> RunUnchangedCardInEnvironmentAsync(
        OperationScheduler scheduler,
        string dir,
        string checkpointName,
        GameAdapterManifest adapter,
        Func<AdapterControlBinding, bool> dispatchAndVerify,
        Func<string, bool> checkObservation)
    {
        var catalog = BuildUnchangedCardCatalog();
        var job = SubDeckOperation.Prepare(
            "deck.approach-interact-verify",
            catalog,
            (entry, _, _) =>
            {
                string action = entry.LeafActionId!;
                if (action is "VerifyArrival" or "VerifyInteraction")
                {
                    if (!checkObservation(action))
                        throw new InvalidOperationException($"Observation '{action}' failed in '{adapter.GameId}'.");
                    return Task.FromResult(entry.CostUnits);
                }

                var binding = adapter.ResolveVerifiedBinding(action)
                    ?? throw new InvalidOperationException($"No verified binding for '{action}' in '{adapter.GameId}'.");
                if (!dispatchAndVerify(binding))
                    throw new InvalidOperationException($"Binding '{binding.InputKind}:{binding.InputToken}' produced no effect in '{adapter.GameId}'.");

                return Task.FromResult(entry.CostUnits);
            },
            Path.Combine(dir, checkpointName),
            target: adapter.GameId);

        return await scheduler.Submit(job.Request, job.Execute).Completion;
    }

    [Fact]
    public async Task PortabilityProof_SameUnchangedCardRunsInTwoEnvironments_AndManualBindingRepairFixesCard()
    {
        string dir = TempDir();
        try
        {
            await using var scheduler = new OperationScheduler(dir);

            // Environment A: W / X keys + 3D coordinate arrival
            double envAX = 0.0;
            bool envAInteracted = false;
            var envA = new GameAdapterManifest(
                "env-a-coords",
                ["skill.locomotion.wasd3d", "skill.interact.key"],
                new Dictionary<string, Func<string>> { ["arrival"] = () => envAX >= 10.0 ? "arrived" : "moving" });
            envA.ProposeBinding("MoveForward", "key", "W", "manual", "deck.approach", "deck.approach-interact-verify");
            envA.PromoteBinding("MoveForward");
            envA.ProposeBinding("Interact", "key", "X", "manual", "deck.approach-interact-verify");
            envA.PromoteBinding("Interact");

            var receiptA = await RunUnchangedCardInEnvironmentAsync(
                scheduler, dir, "cp-env-a.json", envA,
                b =>
                {
                    if (b.InputKind == "key" && b.InputToken == "W") { envAX = 12.5; return true; }
                    if (b.InputKind == "key" && b.InputToken == "X" && envAX >= 10.0) { envAInteracted = true; return true; }
                    return false;
                },
                obs => obs == "VerifyArrival" ? envA.ProvidesData["arrival"]() == "arrived" : envAInteracted);
            Assert.Equal(OperationState.Completed, receiptA.State);

            // Environment B: Remapped Up Arrow + Right Mouse Click + vision-only arrival (zero coordinates)
            bool envBVisualMarkerVisible = false;
            bool envBMenuOpened = false;
            var envB = new GameAdapterManifest(
                "env-b-vision-only",
                ["skill.locomotion.wasd3d", "skill.hud.ocr_prompts"],
                new Dictionary<string, Func<string>> { ["arrival"] = () => envBVisualMarkerVisible ? "prompt-visible" : "none" });
            envB.ProposeBinding("MoveForward", "key", "UP", "remapped", "deck.approach", "deck.approach-interact-verify");
            envB.PromoteBinding("MoveForward");
            // Intentionally misconfigured Interact binding ("F" instead of "MOUSE_RIGHT")
            envB.ProposeBinding("Interact", "key", "F", "wrong-key", "deck.approach-interact-verify");
            envB.PromoteBinding("Interact");

            // Card fails closed under broken Env B binding
            var brokenReceiptB = await RunUnchangedCardInEnvironmentAsync(
                scheduler, dir, "cp-env-b-broken.json", envB,
                b =>
                {
                    if (b.InputKind == "key" && b.InputToken == "UP") { envBVisualMarkerVisible = true; return true; }
                    if (b.InputKind == "mouse" && b.InputToken == "MOUSE_RIGHT" && envBVisualMarkerVisible) { envBMenuOpened = true; return true; }
                    return false;
                },
                obs => obs == "VerifyArrival" ? envB.ProvidesData["arrival"]() == "prompt-visible" : envBMenuOpened);
            Assert.Equal(OperationState.Failed, brokenReceiptB.State);

            // Repair ONLY Env B's adapter binding (zero changes to the card!) -> card succeeds!
            envBVisualMarkerVisible = false;
            envBMenuOpened = false;
            envB.ProposeBinding("Interact", "mouse", "MOUSE_RIGHT", "repaired-binding", "deck.approach-interact-verify");
            envB.PromoteBinding("Interact");

            var fixedReceiptB = await RunUnchangedCardInEnvironmentAsync(
                scheduler, dir, "cp-env-b-fixed.json", envB,
                b =>
                {
                    if (b.InputKind == "key" && b.InputToken == "UP") { envBVisualMarkerVisible = true; return true; }
                    if (b.InputKind == "mouse" && b.InputToken == "MOUSE_RIGHT" && envBVisualMarkerVisible) { envBMenuOpened = true; return true; }
                    return false;
                },
                obs => obs == "VerifyArrival" ? envB.ProvidesData["arrival"]() == "prompt-visible" : envBMenuOpened);
            Assert.Equal(OperationState.Completed, fixedReceiptB.State);
        }
        finally
        {
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
        }
    }

    [Fact]
    public void LearningAndRollbackProof_RetainsFailedObservation_RestoresLkg_AndListsDependentCards()
    {
        var adapter = new GameAdapterManifest(
            "minecraft-starter",
            ["skill.locomotion.wasd3d", "skill.hud.bar_gauges"],
            new Dictionary<string, Func<string>>());

        // 1. Discover & verify rev-1 (last-known-good)
        int rev1 = adapter.ProposeBinding("MoveForward", "key", "W", "empirical-demo-1", "deck.approach", "deck.deliver");
        Assert.Equal(1, rev1);
        Assert.Null(adapter.ResolveVerifiedBinding("MoveForward")); // candidate cannot act before verification
        Assert.True(adapter.PromoteBinding("MoveForward"));
        Assert.Equal("W", adapter.ResolveVerifiedBinding("MoveForward")!.InputToken);

        // 2. Propose rev-2 after scale/keymap change, then observe failure -> rollback to rev-1
        int rev2 = adapter.ProposeBinding("MoveForward", "key", "I", "scale-change-candidate", "deck.patrol");
        Assert.Equal(2, rev2);

        var rollback = adapter.RecordFailureAndRollback("MoveForward", "no-motion-observed-after-scale-change", 123456);
        Assert.NotNull(rollback);
        Assert.Equal(2, rollback!.FailedRevision);
        Assert.Equal(1, rollback.RestoredRevision);
        Assert.Equal(["deck.approach", "deck.deliver", "deck.patrol"], rollback.DependentCards);

        // 3. Last-known-good rev-1 is restored and failed observation is retained
        var active = adapter.ResolveVerifiedBinding("MoveForward");
        Assert.NotNull(active);
        Assert.Equal(1, active!.Revision);
        Assert.Equal("W", active.InputToken);
        var failedHistory = adapter.Bindings["MoveForward"].FailedObservations;
        Assert.Single(failedHistory);
        Assert.Equal("I", failedHistory[0].FailedToken);

        // 4. Generic desktop sensor bar gauge works with zero game-specific code
        const int W = 100, H = 20;
        var bgra = new byte[W * H * 4];
        for (int y = 0; y < H; y++)
        {
            for (int x = 0; x < 60; x++) // 60% filled health bar
            {
                int idx = (y * W + x) * 4;
                bgra[idx + 2] = 220; // red
                bgra[idx + 3] = 255;
            }
        }
        double fill = MaelstromDesktopSensors.ReadBarGaugeHorizontal(
            bgra, W, H, new RectangleF(0f, 0f, 1f, 1f), (b, g, r) => r >= 180 && g <= 60);
        Assert.InRange(fill, 0.58, 0.62);
    }

    [Fact]
    public void OnboardingRegistry_ImportsW101AndMinecraftManifests_AndReadsTypedFacts()
    {
        const string w101Json = """
        {
          "schema_version": 1,
          "game_id": "w101",
          "inherits_skills": ["skill.locomotion.wasd3d", "skill.audio.wasapi_splash"],
          "provides_data": { "vital.health_ratio": { "kind": "bar_gauge" } },
          "requires_functions": {
            "MoveForward": { "trigger": { "Key": 87 }, "status": "Verified", "provenance": "ManualSeed", "dependent_cards": ["w101.travel"] }
          },
          "skeleton_slots": {}
        }
        """;
        const string mcJson = """
        {
          "schema_version": 1,
          "game_id": "minecraft",
          "inherits_skills": ["skill.locomotion.wasd3d"],
          "provides_data": { "vital.health_ratio": { "kind": "bar_gauge" } },
          "requires_functions": {
            "MoveForward": { "trigger": { "Key": 87 }, "status": "Verified", "provenance": "ManualSeed", "dependent_cards": ["deck.approach"] }
          },
          "skeleton_slots": {
            "Sprint": { "status": "Candidate", "active_trigger": { "Key": 162 }, "provenance": "EmpiricalLiveObservation", "dependent_cards": ["deck.approach"] }
          }
        }
        """;

        var w101 = ProjectMaelstrom.Onboarding.OnboardingRegistry.ImportAdapterManifest(
            w101Json,
            key => key == "vital.health_ratio" ? "0.95" : "ok");
        var mc = ProjectMaelstrom.Onboarding.OnboardingRegistry.ImportAdapterManifest(
            mcJson,
            key => key == "vital.health_ratio" ? "0.80" : "ok");

        Assert.Equal("w101", w101.GameId);
        Assert.Equal("87", w101.ResolveVerifiedBinding("MoveForward")!.InputToken);
        Assert.Equal("0.95", w101.ReadAllData()["vital.health_ratio"]);

        Assert.Equal("minecraft", mc.GameId);
        Assert.Equal("87", mc.ResolveVerifiedBinding("MoveForward")!.InputToken);
        Assert.Null(mc.ResolveVerifiedBinding("Sprint")); // Candidate until promoted
        Assert.Equal("0.80", mc.ReadAllData()["vital.health_ratio"]);
    }
}
