using System.Drawing;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101IdleCycleOperationTests : IDisposable
{
    private readonly string _root = Path.Combine(Path.GetTempPath(), "idle-cycle-operation-" + Guid.NewGuid().ToString("N"));
    private readonly WizwalkerLaunch _launch;
    private readonly WizwalkerTarget _target;
    public W101IdleCycleOperationTests()
    {
        Directory.CreateDirectory(_root);
        string Make(string name) { var path = Path.Combine(_root, name); File.WriteAllText(path, "inert"); return path; }
        _launch = new(Make("python.exe"), Make("w101_ui_tree.py"), _root);
        Make(W101UiTreeOperation.CommonHelperFileName); var image = Make("WizardGraphicalClient.exe");
        _target = W101QuestConversationTests.Target with { ImagePath = image, ImageSha256 = GameExperiments.Digest(image) };
    }

    [Theory]
    [InlineData("direct", 2, true)]
    [InlineData("awake", 3, true)]
    [InlineData("ignored", 1, false)]
    [InlineData("same-pixels-before-wake", 0, false)]
    [InlineData("blank-after-wake", 1, false)]
    [InlineData("unchanged-image-menu", 1, false)]
    [InlineData("unchanged-image-awake", 1, false)]
    [InlineData("recoverable-menu", 2, false)]
    [InlineData("retry-idle", 3, true)]
    [InlineData("blank-idle", 0, false)]
    [InlineData("stale-idle", 0, false)]
    [InlineData("standalone-idle", 0, true)]
    [InlineData("takeover", 0, false)]
    [InlineData("focus-lost-after-idle-capture", 2, false)]
    [InlineData("focus-lost-after-unknown-capture", 2, false)]
    [InlineData("geometry", 0, false)]
    [InlineData("dialogue", 0, false)]
    [InlineData("unreleased", 1, false)]
    public async Task OneOwnerVerifiesEntireCycle(string scenario, int expectedInputs, bool completed)
    {
        double time = 10000; int inputs = 0; bool ready = true; var geometry = new Size(1280, 720);
        var interruptedAfterClick = scenario.StartsWith("focus-lost-after-", StringComparison.Ordinal);
        var runtime = new W101IdleCycleRuntime(() => ready, geometry,
            (context, index, binding, _) =>
            {
                Assert.Same(context.Input, GameInputLease.Current); time += 500;
                if (scenario == "takeover") ready = false;
                var recheck = Path.GetFileName(context.Directory) == "idle-recheck";
                var idle = inputs == 0 || scenario == "ignored" || inputs == (scenario == "awake" || scenario == "retry-idle" && recheck ? 3 : 2);
                var blankAfterWake = scenario == "blank-after-wake" && inputs > 0;
                var menu = !idle && !blankAfterWake && scenario != "unchanged-image-awake" && (scenario != "awake" || inputs >= 2);
                var states = new Dictionary<string, bool?>
                {
                    ["nativeIdle"] = idle,
                    ["menu"] = menu,
                    ["dialogue"] = scenario == "dialogue",
                    ["interactionPrompt"] = false
                };
                var reading = W101QuestConversationTests.Read(time, null) with
                { Target = _target, States = states, StableStates = new(states), Loading = false };
                var size = scenario == "geometry" ? new Size(640, 480) : geometry;
                var frozen = scenario.StartsWith("unchanged-image-", StringComparison.Ordinal) || scenario == "recoverable-menu" && !recheck;
                var visibleScene = scenario == "blank-idle" || blankAfterWake ? "Unknown" : frozen || idle ? "NativeIdle" : menu ? "MenuObserved" : "Unknown";
                if (scenario == "focus-lost-after-unknown-capture" && inputs == 2) visibleScene = "Unknown";
                var hash = scenario == "same-pixels-before-wake" ? 'a' : frozen && inputs > 0 ? 'b' : "abcdef"[index % 6];
                var visual = new ModuleVisualRecognition(new(new string(hash, 64), scenario == "stale-idle" ? time - 301 : time,
                    size, binding, "local-windows-ocr"),
                    visibleScene, visibleScene == "MenuObserved" ? [new("game-menu.idle", new(50, 50, 100, 30))] : [],
                    [], blankAfterWake ? W101MenuRecognition.BlankClientFrameReason : "synthetic-fixture");
                var sample = new W101ModuleObservation(new(reading, new()), visual);
                if (interruptedAfterClick && inputs == 2)
                {
                    ready = false;
                    var error = new W101ModuleReadinessChangedException("Focus lost after capture.");
                    error.Data[W101ModuleObserver.InterruptedObservationKey] = sample;
                    throw error;
                }
                return Task.FromResult(sample);
            }, (context, proposal, _, fresh, _) =>
            {
                Assert.True(fresh()); Assert.Same(context.Input, GameInputLease.Current); inputs++; time += 40;
                return Task.FromResult(new RoutineReceipt(proposal.ProposalId!, proposal.ActionId!, time, true, scenario != "unreleased"));
            }, () => time, () => W101QuestConversationTests.Stamp(time));
        var validation = new WizwalkerRuntime(_ => true, (_, _, _, _) => throw new InvalidOperationException());
        var mode = scenario == "standalone-idle" ? "idle" : "round-trip";
        var job = W101IdleCycleOperation.Prepare(new(_target, true), _launch, true, runtime, validation, mode);
        await using var scheduler = new OperationScheduler(_root, Path.Combine(_root, "locks"));
        var result = await scheduler.Submit(job.Request, job.Execute).Completion;
        Assert.Equal(expectedInputs, inputs);
        Assert.Equal(completed, result.State == OperationState.Completed);
        var rechecked = inputs > 0 && scenario != "unreleased" && !interruptedAfterClick || scenario == "standalone-idle";
        Assert.Equal(rechecked ? 2 : 1, result.Artifacts.Length);
        if (interruptedAfterClick)
        {
            using var report = System.Text.Json.JsonDocument.Parse(File.ReadAllText(Assert.Single(result.Artifacts)));
            var idleEvidence = scenario == "focus-lost-after-idle-capture";
            Assert.False(report.RootElement.GetProperty("finalIdleVerified").GetBoolean());
            Assert.Equal(idleEvidence ? System.Text.Json.JsonValueKind.Object : System.Text.Json.JsonValueKind.Null,
                report.RootElement.GetProperty("interruptedIdleEvidence").ValueKind);
            Assert.Equal(idleEvidence, result.Message.Contains("both showed native Idle", StringComparison.Ordinal));
        }
        if (scenario is "recoverable-menu" or "retry-idle") Assert.Contains("native Idle independently rechecked", result.Message);
        if (scenario == "same-pixels-before-wake") Assert.Equal("window-pixels-unchanged-before-wake", result.Message);
        if (scenario == "unreleased") Assert.Equal(OperationState.CleanupFailed, result.State);
    }

    [Theory]
    [InlineData("during-idle-read")]
    [InlineData("before-recheck")]
    [InlineData("stop-while-waiting")]
    public async Task RoundTripWaitsForFocusAndRechecksWithoutRepeatingInput(string scenario)
    {
        var waitEntered = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var focusReturned = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var geometry = new Size(1280, 720);
        var time = 10000d;
        var ready = true;
        var loseAfterCheck = false;
        var reads = 0;
        var inputs = new List<string>();
        GameInputLease? owner = null;
        var runtime = new W101IdleCycleRuntime(() =>
        {
            if (!loseAfterCheck) return ready;
            loseAfterCheck = false;
            ready = false;
            return true;
        }, geometry, (context, _, binding, _) =>
        {
            owner ??= context.Input;
            Assert.Same(owner, context.Input);
            Assert.Same(owner, GameInputLease.Current);
            Assert.True(ready);
            time += 500;
            reads++;
            var idle = inputs.Count != 1;
            var states = new Dictionary<string, bool?> { ["nativeIdle"] = idle, ["menu"] = !idle, ["dialogue"] = false };
            var reading = W101QuestConversationTests.Read(time, null) with
            { Target = _target, States = states, StableStates = new(states), Loading = false };
            var frame = new ModuleVisualFrame(reads.ToString("x64"), time, geometry, binding, "local-windows-ocr");
            var visual = new ModuleVisualRecognition(frame, idle ? "NativeIdle" : "MenuObserved",
                idle ? [] : [new("game-menu.idle", new(50, 50, 100, 30))], [], "synthetic-fixture");
            var sample = new W101ModuleObservation(new(reading, new()), visual);
            if (reads == 4)
            {
                if (scenario == "before-recheck") loseAfterCheck = true;
                else
                {
                    ready = false;
                    var error = new W101ModuleReadinessChangedException("Focus lost during the post-click read.");
                    error.Data[W101ModuleObserver.InterruptedObservationKey] = sample;
                    throw error;
                }
            }
            return Task.FromResult(sample);
        }, (context, proposal, _, fresh, _) =>
        {
            Assert.Same(owner, context.Input);
            Assert.True(fresh());
            inputs.Add(proposal.ActionId!);
            return Task.FromResult(new RoutineReceipt(proposal.ProposalId!, proposal.ActionId!, time += 40, true, true));
        }, () => time, () => W101QuestConversationTests.Stamp(time), WaitForFocus: async token =>
        {
            Assert.False(ready);
            waitEntered.TrySetResult();
            await focusReturned.Task.WaitAsync(token);
            ready = true;
            return true;
        });
        var validation = new WizwalkerRuntime(_ => true, (_, _, _, _) => throw new InvalidOperationException());
        var job = W101IdleCycleOperation.Prepare(new(_target, true), _launch, true, runtime, validation);
        Assert.True(job.Request.PersistentFocusWait);
        await using var scheduler = new OperationScheduler(_root, Path.Combine(_root, "locks"));
        var ticket = scheduler.Submit(job.Request, job.Execute);
        await waitEntered.Task.WaitAsync(TimeSpan.FromSeconds(5));
        Assert.False(ticket.Completion.IsCompleted);
        Assert.Equal(4, reads);
        Assert.Equal([W101IdleCycle.Wake.ActionId, W101IdleCycle.SelectIdle.ActionId], inputs);

        if (scenario == "stop-while-waiting") ticket.Cancel();
        else focusReturned.SetResult();
        var result = await ticket.Completion.WaitAsync(TimeSpan.FromSeconds(5));
        Assert.Equal(2, inputs.Count);
        if (scenario == "stop-while-waiting")
        {
            Assert.Equal(OperationState.Cancelled, result.State);
            Assert.Equal(4, reads);
        }
        else
        {
            Assert.Equal(OperationState.Completed, result.State);
            Assert.Contains("native Idle independently rechecked", result.Message);
            Assert.Equal(scenario == "before-recheck" ? 5 : 6, reads);
        }
    }
    [Theory]
    [InlineData(false, "Failed")]
    [InlineData(true, "CleanupFailed")]
    public async Task ObservationFailurePreservesObserversCleanupDecision(bool uncertainCleanup, string expected)
    {
        var runtime = new W101IdleCycleRuntime(() => true, new Size(1280, 720),
            (context, _, _, _) =>
            {
                if (uncertainCleanup) context.Input!.RequireRecovery("Synthetic unconfirmed observer cleanup.");
                throw new IOException("Synthetic recognition failure after observation.");
            }, (_, _, _, _, _) => throw new InvalidOperationException("No input expected."),
            () => 10000, () => W101QuestConversationTests.Stamp(10000));
        var validation = new WizwalkerRuntime(_ => true, (_, _, _, _) => throw new InvalidOperationException());
        var job = W101IdleCycleOperation.Prepare(new(_target, true), _launch, true, runtime, validation);
        await using var scheduler = new OperationScheduler(_root, Path.Combine(_root, "locks"));
        var result = await scheduler.Submit(job.Request, job.Execute).Completion;
        Assert.Equal(expected, result.State.ToString());
        Assert.Single(result.Artifacts);
    }

    public void Dispose() => Directory.Delete(_root, true);

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public async Task FailedObservationKeepsBoundedDiagnosticWithoutMaskingFailure(bool diagnosticThrows)
    {
        var runtime = new W101IdleCycleRuntime(() => true, new Size(1280, 720),
            (_, _, _, _) => throw new IOException("Observation failed."),
            (_, _, _, _, _) => throw new InvalidOperationException("No input expected."),
            () => 10000, () => W101QuestConversationTests.Stamp(10000),
            () => diagnosticThrows ? throw new IOException("Diagnostic failed.") : "target-not-foreground;" + new string('x', 600));
        var validation = new WizwalkerRuntime(_ => true, (_, _, _, _) => throw new InvalidOperationException());
        var job = W101IdleCycleOperation.Prepare(new(_target, true), _launch, true, runtime, validation);
        await using var scheduler = new OperationScheduler(_root, Path.Combine(_root, "locks"));
        var result = await scheduler.Submit(job.Request, job.Execute).Completion;
        Assert.Equal(OperationState.Failed, result.State);
        Assert.Contains("Observation failed", result.Message);
        using var report = System.Text.Json.JsonDocument.Parse(File.ReadAllText(Assert.Single(result.Artifacts)));
        var detail = report.RootElement.GetProperty("readinessDiagnostic").GetString()!;
        if (diagnosticThrows) Assert.Equal("diagnostic-unavailable", detail);
        else { Assert.Equal(512, detail.Length); Assert.StartsWith("target-not-foreground;", detail); }
    }
}
