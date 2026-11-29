using System.Drawing;
using System.Text.Json;
using System.Text.Json.Nodes;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class FairgroundsTeacherReplayTests
{
    private const string RequestId = "aeddd35cca42444cb82edb828ea42fb6";
    private const string TargetId = "pid-250-start-639309153237917251";
    private static readonly W101FairgroundsGame Game = W101FairgroundsGame.SorceryStones;

    [Fact]
    public void LinksTheObservedSelectionWithoutChangingItsReceipt()
    {
        var linked = FairgroundsTeacherReplay.Link(BuildVisit().Deserialize<JsonElement>(), RequestId, TargetId);

        Assert.Equal(Game.Select, linked.Action);
        Assert.Equal(W101FairgroundsSelector.Scene, linked.Before.Scene);
        Assert.True(linked.Before.ControlVerified);
        Assert.Equal(Game.Instructions, linked.After.Scene);
        Assert.Equal(linked.Before.Binding, linked.After.Binding);
        Assert.Equal(new RoutineReceipt(new string('b', 32), Game.Select.ActionId, 1300, true, true), linked.Receipt);
        Assert.Equal(linked.Receipt.ProposalId, linked.OriginalProposalId);
    }

    [Theory]
    [InlineData("stale")]
    [InlineData("missing-selector-control")]
    [InlineData("foreign-context")]
    [InlineData("duplicate-frame")]
    [InlineData("wrong-scan-role")]
    [InlineData("before-receipt")]
    [InlineData("release-unconfirmed")]
    [InlineData("close-action-different")]
    [InlineData("idle-unverified")]
    public void RejectsIncompleteOrMisboundEvidence(string defect)
    {
        var visit = BuildVisit();
        var scans = visit["frames"]!.AsArray();
        var receipts = visit["receipts"]!.AsArray();
        switch (defect)
        {
            case "stale":
                scans[1]!["Frame"]!["CapturedMs"] = 1398;
                scans[1]!["checkedMs"] = 1699;
                break;
            case "missing-selector-control": scans[0]!["Controls"]!.AsArray().RemoveAt(1); break;
            case "foreign-context": scans[1]!["Frame"]!["Binding"]!["ContextId"] = "different-context"; break;
            case "duplicate-frame": scans[1]!["Frame"]!["ImageSha256"] = new string('a', 64); break;
            case "wrong-scan-role": scans[1]!["stage"] = "before-open"; break;
            case "before-receipt": receipts[1]!["TimeMs"] = 1601; break;
            case "release-unconfirmed": receipts[1]!["InputReleased"] = false; break;
            case "close-action-different": receipts[2]!["ActionId"] = W101FairgroundsVisit.Close.ActionId; break;
            case "idle-unverified": visit["idleVerified"] = false; break;
        }

        Assert.Throws<InvalidDataException>(() => FairgroundsTeacherReplay.Link(visit.Deserialize<JsonElement>(), RequestId, TargetId));
    }

    [Theory]
    [InlineData(14999, true)]
    [InlineData(15000, false)]
    public void EvidenceUsesTheSameExclusiveDeadlineAsTheDraft(double duration, bool accepted) =>
        VerifyTimedVisit(duration, loading: false, accepted, duration);

    [Theory]
    [InlineData(true, true)]
    [InlineData(false, false)]
    public void OnlyConfirmedLoadingPausesTheSelectionClock(bool sameBinding, bool accepted) =>
        VerifyTimedVisit(18000, loading: true, accepted, 14000, sameBinding);

    private static void VerifyTimedVisit(double duration, bool loading, bool accepted, double activeDuration, bool sameBinding = true)
    {
        var visit = BuildVisit();
        var scans = visit["frames"]!.AsArray();
        var receipt = visit["receipts"]!.AsArray();
        var after = 1200 + duration;
        scans[1]!["Frame"]!["CapturedMs"] = after;
        scans[1]!["checkedMs"] = after + 20;
        receipt[2]!["TimeMs"] = after + 75;
        scans[2]!["Frame"]!["CapturedMs"] = after + 100;
        scans[2]!["checkedMs"] = after + 120;
        scans[3]!["Frame"]!["CapturedMs"] = after + 200;
        scans[3]!["checkedMs"] = after + 220;
        if (loading)
        {
            JsonNode LoadingFrame(string stage, double time, char hash)
            {
                var frame = scans[1]!.DeepClone();
                frame["stage"] = stage;
                frame["Scene"] = "Loading";
                frame["Frame"]!["CapturedMs"] = time;
                frame["Frame"]!["ImageSha256"] = new string(hash, 64);
                frame["Frame"]!["TextOrigin"] = ModuleRecognition.LoadingVisionOrigin;
                frame["Controls"] = new JsonArray();
                frame["checkedMs"] = time + 20;
                return frame;
            }
            scans[1]!["stage"] = "sorcery-stones-instructions-2";
            var first = LoadingFrame("sorcery-stones-instructions", 4000, 'e');
            var second = LoadingFrame("sorcery-stones-instructions-1", 8000, 'f');
            if (!sameBinding) second["Frame"]!["Binding"]!["ContextId"] = "different-context";
            scans.Insert(1, first);
            scans.Insert(2, second);
        }
        var data = visit.Deserialize<JsonElement>();
        if (accepted) Assert.Equal(1200 + activeDuration, FairgroundsTeacherReplay.Link(data, RequestId, TargetId).After.TimeMs);
        else Assert.Throws<InvalidDataException>(() => FairgroundsTeacherReplay.Link(data, RequestId, TargetId));
    }

    [Fact]
    public void ExportsAndReplaysTheRetainedSorceryInspectionWhenSupplied()
    {
        var visit = Environment.GetEnvironmentVariable("MAELSTROM_FAIRGROUNDS_TEACHER_VISIT");
        if (string.IsNullOrWhiteSpace(visit)) return;

        var output = Path.Combine(Path.GetTempPath(), "fairgrounds-teacher-test-" + Guid.NewGuid().ToString("N"));
        try
        {
            FairgroundsTeacherReplay.Export(visit, output);
            var graph = RoutineGraphs.Read(File.ReadAllText(Path.Combine(output, "routine.json")));
            var edge = Assert.Single(graph.Nodes[0].Edges);
            Assert.Equal(Game.Select.ActionId, edge.ActionId);
            Assert.True(edge.RequiresControl);
            Assert.True(edge.RequiresOutcomeBinding);
            Assert.Equal(FairgroundsTeacherReplay.SelectionWindowMs, graph.TimeoutMs);
            Assert.Equal(graph.TimeoutMs, edge.TimeoutMs);
            Assert.True(File.Exists(Path.Combine(output, "prototype.json")));
            Assert.True(File.Exists(Path.Combine(output, "replay.json")));
            using var provenance = JsonDocument.Parse(File.ReadAllText(Path.Combine(output, "provenance.json")));
            Assert.False(provenance.RootElement.GetProperty("live_qualified").GetBoolean());
        }
        finally
        {
            if (Directory.Exists(output)) Directory.Delete(output, recursive: true);
        }
    }

    private static JsonObject BuildVisit()
    {
        var binding = new RoutineBinding(TargetId, "capture-1280x720", W101FairgroundsVisit.Id + "." + RequestId);
        ModuleVisualControl Control(string id) => new(id, new RectangleF(600, 400, 80, 24));
        object Scan(string stage, string scene, double time, char hash, ModuleVisualControl[] controls, string[] facts) =>
            new
            {
                stage,
                Scene = scene,
                Frame = new ModuleVisualFrame(new string(hash, 64), time, new Size(1280, 720), binding, "local-windows-ocr"),
                Controls = controls,
                VisualFacts = facts,
                checkedMs = time + 20,
                ready = true,
                fresh = true,
                newerThanReceipt = true
            };
        return JsonSerializer.SerializeToNode(new
        {
            game = Game.Id,
            selectorVerified = true,
            instructionsVerified = true,
            idleVerified = true,
            boardVerified = false,
            captureCount = 0,
            frames = new[]
            {
                Scan("after-open", W101FairgroundsSelector.Scene, 1200, 'a',
                    [Control(W101FairgroundsVisit.CloseControl), Control(Game.Select.ControlId)],
                    [W101FairgroundsSelector.VisibleFact, W101FairgroundsSelector.GameVisibleFact(Game.Id)]),
                Scan("sorcery-stones-instructions-1", Game.Instructions, 1600, 'b', [Control(Game.Close.ControlId)], []),
                Scan("after-sorcery-stones-close-1", "OutsideCandidate", 1900, 'c', [], [W101MenuRecognition.FairgroundsPromptFact]),
                Scan("after-idle", "NativeIdle", 2100, 'd', [], [W101MenuRecognition.FairgroundsPromptFact])
            },
            receipts = new[]
            {
                new RoutineReceipt(new string('a', 32), W101FairgroundsVisit.Open.ActionId, 1100, true, true),
                new RoutineReceipt(new string('b', 32), Game.Select.ActionId, 1300, true, true),
                new RoutineReceipt(new string('c', 32), Game.Close.ActionId, 1700, true, true)
            }
        })!.AsObject();
    }
}
