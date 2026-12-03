using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class W101BattleCardRecordingEnvTests
{
    [Fact]
    public void PublishRecordingManifestToDataHub_EnforcesCausalBarrierStripsScorerTruthAndLocksDispatch()
    {
        string tempDir = Path.Combine(Path.GetTempPath(), $"maelstrom-cs-rec-{Guid.NewGuid():N}");
        Directory.CreateDirectory(tempDir);
        try
        {
            byte[] assetBytes = Encoding.UTF8.GetBytes("""{"duel":"night-orb","round":1}""");
            File.WriteAllBytes(Path.Combine(tempDir, "frame_1000.json"), assetBytes);
            string sha = Convert.ToHexString(SHA256.HashData(assetBytes)).ToLowerInvariant();

            string manifestJson = $$"""
            {
              "schema_version": 1,
              "session_id": "cs-night-orb-01",
              "target_window_id": "hwnd-99",
              "game_id": "wizard101",
              "viewport": { "width": 1280, "height": 720, "dpi": 96, "build_id": "w101-test", "schema_version": 1 },
              "assets": [
                {
                  "asset_id": "a0",
                  "relative_path": "frame_1000.json",
                  "sha256": "{{sha}}",
                  "kind": "TelemetrySnapshot",
                  "byte_len": {{assetBytes.Length}}
                }
              ],
              "frames": [
                {
                  "frame_id": "f-1000",
                  "clock": { "source_clock_ms": 1000, "virtual_time_ms": 1000, "uncertainty_ms": 2, "gap_ms": 0 },
                  "binding": { "target_session_id": "cs-night-orb-01", "target_window_id": "hwnd-99", "encounter_id": "enc-1", "actor_id": "wiz-1", "round": 1, "revision": 1 },
                  "asset_ids": ["a0"],
                  "telemetry_observation": { "in_combat": true, "round": 1 },
                  "scorer_truth": { "filmed_action_id": "secret-future-label", "observed_outcome": "win" }
                },
                {
                  "frame_id": "f-2000",
                  "clock": { "source_clock_ms": 2000, "virtual_time_ms": 2000, "uncertainty_ms": 2, "gap_ms": 1000 },
                  "binding": { "target_session_id": "cs-night-orb-01", "target_window_id": "hwnd-99", "encounter_id": "enc-1", "actor_id": "wiz-1", "round": 2, "revision": 2 },
                  "asset_ids": ["a0"],
                  "telemetry_observation": { "in_combat": false, "round": 2 }
                }
              ]
            }
            """;
            string manifestPath = Path.Combine(tempDir, "recording-manifest.json");
            File.WriteAllText(manifestPath, manifestJson);

            using var hub = new MaelstromDataHub();
            var received = new List<DataContextSnapshot>();
            using var sub = hub.SubscribeTopics(DataTopic.Context, evt =>
            {
                if (evt.Borrow.ContextDomain is { } ctx)
                {
                    received.Add(ctx);
                }
            });

            // Causal barrier: decisionTimeMs = 1000 must publish only f-1000, never f-2000 or scorer_truth.
            RecordedReplaySummary summary = W101BattleCardReplay.PublishRecordingManifestToDataHub(
                manifestPath,
                tempDir,
                hub,
                decisionTimeMs: 1000);

            Assert.Equal("replay::cs-night-orb-01", summary.ReplayNamespace);
            Assert.Equal(1, summary.PublishedFrames);
            Assert.Equal(2, summary.TotalFrames);
            Assert.Equal(1000, summary.LastVirtualTimeMs);
            Assert.False(summary.PhysicalDispatchAllowed);

            Assert.Single(received);
            Assert.Equal("replay::cs-night-orb-01", received[0].ReplayNamespace);
            Assert.True(received[0].InCombat);
            Assert.NotNull(received[0].RecordedObservationJson);
            Assert.DoesNotContain("secret-future-label", received[0].RecordedObservationJson!, StringComparison.Ordinal);
            Assert.DoesNotContain("f-2000", received[0].RecordedObservationJson!, StringComparison.Ordinal);

            var current = hub.Borrow();
            Assert.NotNull(current.GovernanceDomain);
            Assert.Equal("ReplayReadOnly", current.GovernanceDomain!.OperatingMode);
            Assert.Equal("ReplayBlocked", current.GovernanceDomain.DispatchState);
            Assert.False(current.GovernanceDomain.MayDispatch);
        }
        finally
        {
            if (Directory.Exists(tempDir))
            {
                Directory.Delete(tempDir, recursive: true);
            }
        }
    }

    [Fact]
    public void PublishRecordingManifestToDataHub_FailsClosedOnCorruptHashTraversalAndCrossWindowLeakage()
    {
        string tempDir = Path.Combine(Path.GetTempPath(), $"maelstrom-cs-rec-neg-{Guid.NewGuid():N}");
        Directory.CreateDirectory(tempDir);
        try
        {
            byte[] assetBytes = Encoding.UTF8.GetBytes("""{"ok":true}""");
            File.WriteAllBytes(Path.Combine(tempDir, "ok.json"), assetBytes);
            string goodSha = Convert.ToHexString(SHA256.HashData(assetBytes)).ToLowerInvariant();
            string badSha = new string('f', 64);
            using var hub = new MaelstromDataHub();

            // 1. Corrupt hash fails closed.
            string corruptPath = Path.Combine(tempDir, "corrupt.json");
            File.WriteAllText(corruptPath, $$"""
            {
              "schema_version": 1,
              "session_id": "neg-1",
              "target_window_id": "hwnd-1",
              "assets": [{ "asset_id": "a0", "relative_path": "ok.json", "sha256": "{{badSha}}" }],
              "frames": [{
                "frame_id": "f0",
                "clock": { "virtual_time_ms": 1000 },
                "binding": { "target_session_id": "neg-1", "target_window_id": "hwnd-1" },
                "asset_ids": ["a0"]
              }]
            }
            """);
            Assert.Throws<InvalidDataException>(() =>
                W101BattleCardReplay.PublishRecordingManifestToDataHub(corruptPath, tempDir, hub));

            // 2. Path traversal fails closed.
            string traversalPath = Path.Combine(tempDir, "traversal.json");
            File.WriteAllText(traversalPath, $$"""
            {
              "schema_version": 1,
              "session_id": "neg-2",
              "target_window_id": "hwnd-1",
              "assets": [{ "asset_id": "a0", "relative_path": "..\\outside.json", "sha256": "{{goodSha}}" }],
              "frames": [{
                "frame_id": "f0",
                "clock": { "virtual_time_ms": 1000 },
                "binding": { "target_session_id": "neg-2", "target_window_id": "hwnd-1" },
                "asset_ids": ["a0"]
              }]
            }
            """);
            Assert.Throws<InvalidDataException>(() =>
                W101BattleCardReplay.PublishRecordingManifestToDataHub(traversalPath, tempDir, hub));

            // 3. Cross-window leakage fails closed.
            string leakPath = Path.Combine(tempDir, "leak.json");
            File.WriteAllText(leakPath, $$"""
            {
              "schema_version": 1,
              "session_id": "neg-3",
              "target_window_id": "hwnd-1",
              "assets": [{ "asset_id": "a0", "relative_path": "ok.json", "sha256": "{{goodSha}}" }],
              "frames": [{
                "frame_id": "f0",
                "clock": { "virtual_time_ms": 1000 },
                "binding": { "target_session_id": "neg-3", "target_window_id": "hwnd-OTHER" },
                "asset_ids": ["a0"]
              }]
            }
            """);
            var leak = Assert.Throws<InvalidDataException>(() =>
                W101BattleCardReplay.PublishRecordingManifestToDataHub(leakPath, tempDir, hub));
            Assert.Contains("hwnd-OTHER", leak.Message, StringComparison.Ordinal);

            // 4. Stale session identity in a frame fails closed (claimed by 0524af2a, untested).
            string stalePath = Path.Combine(tempDir, "stale.json");
            File.WriteAllText(stalePath, $$"""
            {
              "schema_version": 1,
              "session_id": "neg-4",
              "target_window_id": "hwnd-1",
              "assets": [{ "asset_id": "a0", "relative_path": "ok.json", "sha256": "{{goodSha}}" }],
              "frames": [{
                "frame_id": "f0",
                "clock": { "virtual_time_ms": 1000 },
                "binding": { "target_session_id": "neg-OLD", "target_window_id": "hwnd-1" },
                "asset_ids": ["a0"]
              }]
            }
            """);
            var stale = Assert.Throws<InvalidDataException>(() =>
                W101BattleCardReplay.PublishRecordingManifestToDataHub(stalePath, tempDir, hub));
            Assert.Contains("Stale session identity", stale.Message, StringComparison.Ordinal);

            // 5. Virtual time going backwards fails closed (claimed by 0524af2a, untested).
            string backwardsPath = Path.Combine(tempDir, "backwards.json");
            File.WriteAllText(backwardsPath, $$"""
            {
              "schema_version": 1,
              "session_id": "neg-5",
              "target_window_id": "hwnd-1",
              "assets": [{ "asset_id": "a0", "relative_path": "ok.json", "sha256": "{{goodSha}}" }],
              "frames": [
                {
                  "frame_id": "f0",
                  "clock": { "virtual_time_ms": 2000 },
                  "binding": { "target_session_id": "neg-5", "target_window_id": "hwnd-1" },
                  "asset_ids": ["a0"]
                },
                {
                  "frame_id": "f1",
                  "clock": { "virtual_time_ms": 1000 },
                  "binding": { "target_session_id": "neg-5", "target_window_id": "hwnd-1" },
                  "asset_ids": ["a0"]
                }
              ]
            }
            """);
            var backwards = Assert.Throws<InvalidDataException>(() =>
                W101BattleCardReplay.PublishRecordingManifestToDataHub(backwardsPath, tempDir, hub));
            Assert.Contains("Non-monotonic", backwards.Message, StringComparison.Ordinal);
        }
        finally
        {
            if (Directory.Exists(tempDir))
            {
                Directory.Delete(tempDir, recursive: true);
            }
        }
    }
}
