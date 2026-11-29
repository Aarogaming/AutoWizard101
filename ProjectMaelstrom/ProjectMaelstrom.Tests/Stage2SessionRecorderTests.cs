using ProjectMaelstrom.Data;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class Stage2SessionRecorderTests
{
    [Fact]
    public async Task DataHub_SessionRecorder_PersistsSanitizedDomainEventsAndValidatedDecisionRecords()
    {
        string tempDir = Path.Combine(Path.GetTempPath(), "maelstrom-rec-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(tempDir);
        string logPath = Path.Combine(tempDir, "session.jsonl");
        try
        {
            using var hub = new MaelstromDataHub();
            var recorder = new MaelstromSessionRecorder(logPath, maxBytes: 1024 * 1024, maxArchives: 2);
            hub.AttachSessionRecorder(recorder);

            hub.PublishLoadingTransition(false, DateTime.UtcNow.Ticks);

            var decision = new MaelstromDecisionRecordDto(
                SchemaVersion: 1,
                DecisionId: "dec-001",
                GameId: "w101",
                SnapshotRevision: 42,
                PackRevision: "w101-v1.0.0",
                Candidates:
                [
                    new DecisionCandidateDto(
                        ActionId: "cast.meteor",
                        TargetId: "enemy-0",
                        Eligible: true,
                        IneligibilityReason: null,
                        Features: new Dictionary<string, DecisionFeatureValueDto>
                        {
                            ["expected_damage"] = DecisionFeatureValueDto.Known(420.0),
                            ["enemy_resist"] = DecisionFeatureValueDto.Unknown(),
                        },
                        PredictedScore: 0.91),
                ],
                Weights: new Dictionary<string, double> { ["expected_damage"] = 1.0 },
                RecommendedActionId: "cast.meteor",
                ActualActionId: "cast.meteor",
                WasUserOverride: false,
                Outcome: new DecisionOutcomeDto(
                    ActionId: "cast.meteor",
                    Label: "observed_verified",
                    Succeeded: true,
                    Summary: "Cleared wave token=ghp_123456789012345678901234567890123456"));

            Assert.True(hub.RecordDecision(decision));

            // Allow async isolated channel consumer to flush domain_event
            var sw = System.Diagnostics.Stopwatch.StartNew();
            while (recorder.EventsWritten == 0 && sw.ElapsedMilliseconds < 2000)
                await Task.Delay(25);

            hub.AttachSessionRecorder(null);

            Assert.True(File.Exists(logPath));
            string content = await File.ReadAllTextAsync(logPath);
            Assert.Contains("\"kind\":\"decision_record\"", content, StringComparison.Ordinal);
            Assert.Contains("\"decision_id\":\"dec-001\"", content, StringComparison.Ordinal);
            Assert.DoesNotContain("ghp_123456789012345678901234567890123456", content, StringComparison.Ordinal);
            Assert.True(recorder.DecisionsWritten == 1);
            Assert.True(recorder.EventsWritten >= 1);
        }
        finally
        {
            if (Directory.Exists(tempDir))
                Directory.Delete(tempDir, true);
        }
    }

    [Fact]
    public void RustBridge_KnowledgeLookupAndDecisionValidation_SafeWhenInvoked()
    {
        // Rejects invalid/empty JSON cleanly (returns false/empty whether or not native DLL is loaded)
        Assert.False(MaelstromRustBridge.ValidateDecisionRecordJson(""));
        Assert.False(MaelstromRustBridge.ValidateDecisionRecordJson("{\"schema_version\":1,\"decision_id\":\"\"}"));
        Assert.Equal(string.Empty, MaelstromRustBridge.LookupKnowledgeEntityJson("", "Meteor Strike"));
    }
}
