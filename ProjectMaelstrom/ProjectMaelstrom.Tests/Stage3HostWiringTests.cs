using System.Text.Json;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class Stage3HostWiringTests
{
    private static JsonElement ParseArgs(string json)
    {
        using var doc = JsonDocument.Parse(json);
        return doc.RootElement.Clone();
    }

    [Fact]
    public async Task JobDeckHost_ExposesLifecycle_SessionRecorder_ManifestImport_AndQualificationPreflight()
    {
        string tempRoot = Path.Combine(Path.GetTempPath(), "maelstrom-s3-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(tempRoot);
        string sessionPath = Path.Combine(tempRoot, "live-analysis.jsonl");
        try
        {
            await using var scheduler = new OperationScheduler(tempRoot, Path.Combine(tempRoot, "locks"));
            await using var host = new JobDeckHost(tempRoot, scheduler);

            // 1. Lifecycle command is wired into JobDeckHost
            var lifeReply = host.Handle(new JobDeckRequest("lifecycle", ParseArgs("{}")));
            Assert.True(lifeReply.Ok, lifeReply.Error);
            var lifeSnap = Assert.IsType<HostLifecycleSnapshot>(lifeReply.Result);
            Assert.False(lifeSnap.InputLeaseHeld);

            // 2. Session recorder + DecisionRecord emission wired through JobDeckHost -> DataHub
            var recOn = host.Handle(new JobDeckRequest("record-session", ParseArgs(JsonSerializer.Serialize(new { path = sessionPath }))));
            Assert.True(recOn.Ok, recOn.Error);

            var decReply = host.Handle(new JobDeckRequest("record-decision", ParseArgs("""
            {
              "schema_version": 1,
              "decision_id": "host-dec-01",
              "game_id": "w101",
              "snapshot_revision": 7,
              "pack_revision": "w101-v1.0.0",
              "candidates": [],
              "weights": {},
              "recommended_action_id": null,
              "actual_action_id": null,
              "was_user_override": false,
              "outcome": null
            }
            """)));
            Assert.True(decReply.Ok, decReply.Error);

            var recOff = host.Handle(new JobDeckRequest("record-session", ParseArgs("{\"path\":null}")));
            Assert.True(recOff.Ok, recOff.Error);
            Assert.True(File.Exists(sessionPath));
            string recordedText = await File.ReadAllTextAsync(sessionPath);
            Assert.Contains("\"decision_id\":\"host-dec-01\"", recordedText, StringComparison.Ordinal);

            // 3. Manifest import wired through JobDeckHost -> OnboardingRegistry.ImportAdapterManifest
            var manifestReply = host.Handle(new JobDeckRequest("import-manifest", ParseArgs(JsonSerializer.Serialize(new
            {
                json = """
                {
                  "schema_version": 1,
                  "game_id": "w101",
                  "inherits_skills": ["skill.locomotion.wasd3d"],
                  "provides_data": { "vital.health_ratio": { "kind": "bar_gauge" } },
                  "requires_functions": {
                    "MoveForward": { "trigger": { "Key": 87 }, "status": "Verified", "provenance": "ManualSeed", "dependent_cards": ["w101.travel"] }
                  },
                  "skeleton_slots": {}
                }
                """
            }))));
            Assert.True(manifestReply.Ok, manifestReply.Error);

            // 4. Live qualification preflight wired through JobDeckHost -> W101LiveQualificationHarness
            var preflightReply = host.Handle(new JobDeckRequest("qualification-preflight", ParseArgs(JsonSerializer.Serialize(new { repoRoot = tempRoot }))));
            Assert.True(preflightReply.Ok, preflightReply.Error);
            Assert.IsType<W101QualificationPreflightReport>(preflightReply.Result);

            // 5. Stop preserves explicit Stop latch on lifecycle
            var stopReply = host.Handle(new JobDeckRequest("stop", ParseArgs("{}")));
            Assert.True(stopReply.Ok, stopReply.Error);
            var afterStop = Assert.IsType<HostLifecycleSnapshot>(host.Handle(new JobDeckRequest("lifecycle", ParseArgs("{}"))).Result);
            Assert.True(afterStop.ExplicitStopPreserved);
        }
        finally
        {
            if (Directory.Exists(tempRoot))
                Directory.Delete(tempRoot, true);
        }
    }
}
