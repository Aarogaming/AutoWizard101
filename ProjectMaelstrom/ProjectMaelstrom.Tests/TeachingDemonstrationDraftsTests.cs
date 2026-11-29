using System.Drawing;
using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class TeachingDemonstrationDraftsTests
{
    private static readonly TeachingTarget Target = new(123, 456, 789, "Game");

    [Fact]
    public void PairsHumanInputsAndKeepsMousePlacementAndHoldDuration()
    {
        var gestures = TeachingDemonstrationDrafts.Extract([
            new(0, "focus_gained"), new(5, "key_down", "C"), new(25, "key_down", "C"), new(45, "key_up", "C"),
            new(70, "mouse_down", "Left", 11, 20), new(100, "mouse_up", "Left", 12, 20),
            new(105, "mouse_down", "Left", 11, 20), new(125, "mouse_move", X: 37, Y: 30), new(140, "mouse_up", "Left", 11, 20)
        ], 200);

        Assert.Collection(gestures, key => Assert.Equal(40, key.HeldMs), click =>
        {
            Assert.Equal("mouse-click", click.Kind);
            Assert.Equal(new Point(11, 20), click.Start);
            Assert.Equal(new Point(12, 20), click.End);
        }, drag => Assert.Equal("mouse-drag", drag.Kind));
    }

    [Fact]
    public void DiscardsFocusCrossingsInjectedEventsAndOverlappingGestures()
    {
        Assert.Empty(TeachingDemonstrationDrafts.Extract([
            new(0, "focus_gained"), new(1, "key_down", "W"), new(2, "key_down", "D"),
            new(3, "key_up", "W"), new(4, "key_up", "D"), new(5, "mouse_down", "Left", 11, 20),
            new(6, "focus_lost"), new(7, "focus_gained"), new(8, "mouse_up", "Left", 11, 20),
            new(9, "key_down", "X", Injected: true), new(10, "key_up", "X", Injected: true)
        ], 20));
    }

    [Fact]
    public void OutcomeStopsAtNextHumanInputOrStateTransitionBoundary()
    {
        GameplayInputEvent[] inputs = [new(0, "focus_gained"), new(10, "key_down", "C"), new(20, "key_up", "C"),
            new(30, "mouse_down", "Left", 10, 20)];
        var gesture = Assert.Single(TeachingDemonstrationDrafts.Extract(inputs, 200));
        Assert.Equal("observed-transition", TeachingDemonstrationDrafts.Associate(gesture, inputs,
            [State(105, "World"), State(125, "Sheet")], 100, 200).Status);
        Assert.Equal("needs-outcome-state", TeachingDemonstrationDrafts.Associate(gesture, inputs,
            [State(105, "World"), State(130, "Sheet")], 100, 200).Status);
        Assert.Equal("needs-outcome-state", TeachingDemonstrationDrafts.Associate(gesture, inputs,
            [State(105, "World"), State(117, null, "loading"), State(125, "Sheet")], 100, 200).Status);
        Assert.Equal("needs-before-state", TeachingDemonstrationDrafts.Associate(gesture, inputs,
            [State(99, "World"), State(125, "Sheet")], 100, 200).Status);
    }

    [Fact]
    public void ExportsAnUndealtPrototypeWithLayoutAndSourceEvidence()
    {
        var root = Directory.CreateTempSubdirectory("maelstrom-demonstration-").FullName;
        try
        {
            var chunk = Directory.CreateDirectory(Path.Combine(root, "chunk-001")).FullName;
            var video = Path.Combine(chunk, "capture.mp4");
            File.WriteAllBytes(video, [1, 2, 3]); // Synthetic video identity for the binding test.
            var videoHash = GameExperiments.Digest(video);
            var sessionPath = Path.Combine(root, "teaching-session.json");
            var session = new TeachingSession(1, "test-session", "test-game", 1000, "complete",
                [new("chunk-001", 0, 1000, "complete", 1100)], [], Target, DateTime.UtcNow.Ticks);
            var track = Path.Combine(root, "candidate.jsonl");
            File.WriteAllLines(track, new[] { State(110, "World"), State(150, "Sheet") }.Select(sample => JsonSerializer.Serialize(sample)));
            var attached = TeachingStateTrack.Attach(track, sessionPath, session);
            LongTeachingSession.Save(sessionPath, session with { StateTrack = Path.GetFileName(attached) });
            GameExperiments.WriteNew(Path.Combine(chunk, "input-events.json"), new
            {
                Version = 1, Kind = "observed-game-input", VideoCaptureOriginMs = 1100, CaptureEndMs = 1300,
                VideoFile = "capture.mp4", VideoVerified = true, VideoSha256 = videoHash, Truncated = false,
                TargetProcessId = Target.ProcessId, TargetProcessStartUtcTicks = Target.StartedUtcTicks, TargetProcessName = Target.ProcessName,
                Events = new GameplayInputEvent[] { new(0, "focus_gained"), new(20, "mouse_down", "Left", 50, 25), new(40, "mouse_up", "Left", 50, 25) }
            });
            GameExperiments.WriteNew(Path.Combine(chunk, "source-timestamps.json"), new
            { width = 220, height = 130, encoded_width = 220, encoded_height = 130, captured = new[] { 1100d } });
            var layout = Path.Combine(root, "layout.json");
            var clientBuild = new string('a', 64);
            File.WriteAllBytes(layout, JsonSerializer.SerializeToUtf8Bytes(new DemonstrationLayout(videoHash, 200, 100, "Tiny", clientBuild), JobDeckRules.Json));
            var output = Path.Combine(root, "review");
            TeachingDemonstrationDrafts.Export(sessionPath, "chunk-001", output, layout);
            using var report = JsonDocument.Parse(File.ReadAllBytes(Path.Combine(output, "demonstration-drafts.json")));
            Assert.Equal(0, report.RootElement.GetProperty("inputsSent").GetInt32());
            Assert.Equal("Tiny", report.RootElement.GetProperty("uiScale").GetString());
            Assert.Equal(clientBuild, report.RootElement.GetProperty("clientBuildSha256").GetString());
            Assert.Equal(new DateTime(session.UtcOriginTicks, DateTimeKind.Utc).AddMilliseconds(100),
                report.RootElement.GetProperty("startedUtc").GetDateTime());
            Assert.Equal(220, report.RootElement.GetProperty("captureGeometry").GetProperty("width").GetInt32());
            var candidate = Assert.Single(report.RootElement.GetProperty("drafts").EnumerateArray());
            Assert.Equal(.25f, candidate.GetProperty("normalizedStart").GetProperty("X").GetSingle());
            var routines = JobDeckRoutines.Create().ToDictionary(routine => routine.Info.Id, StringComparer.Ordinal);
            var prototype = CardPrototype.Load(Path.Combine(output, candidate.GetProperty("Prototype").GetString()!), routines);
            Assert.False(prototype.Card.InDeck);
            Assert.Equal("", prototype.Card.Settings!["sessionFile"]);
            var graph = RoutineGraphs.Read(File.ReadAllText(prototype.Card.Settings["graphFile"]));
            Assert.Equal("demonstration.unbound-input", Assert.Single(graph.Nodes[0].Edges).ActionId);
            File.WriteAllBytes(layout, JsonSerializer.SerializeToUtf8Bytes(new DemonstrationLayout(new string('0', 64), 200, 100, "Tiny"), JobDeckRules.Json));
            Assert.Throws<InvalidDataException>(() => TeachingDemonstrationDrafts.Export(sessionPath, "chunk-001", Path.Combine(root, "invalid"), layout));
        }
        finally { Directory.Delete(root, recursive: true); }
    }

    private static TeachingStateSample State(double time, string? scene, string status = "observed") =>
        new(1, "test-session", Target, time, "test-observer", "menu", status, scene, []);
}
