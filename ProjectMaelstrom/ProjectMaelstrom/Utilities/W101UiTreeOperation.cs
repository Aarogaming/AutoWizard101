using System.Text.Json;
using System.Text.RegularExpressions;

namespace ProjectMaelstrom.Utilities;

/// <summary>Trusted reader rejection after independently checked disconnect.
/// It never grants input or converts unavailable evidence into an observation.</summary>
internal sealed class W101UiObservationCancelledException(string message, CancellationToken token) : OperationCanceledException(message, token);

internal sealed class W101UiObservationUnavailableException(string message) : InvalidOperationException(message);

internal sealed record W101UiTreeRequest(int SchemaVersion, string RunId, string Operation, bool Enabled,
    bool NetworkAllowed, WizwalkerTarget Target, string SourceRoot, string SourceSha256, int TimeoutSeconds,
    int DurationSeconds, bool UiTreeEnabled, bool IncludeQuestContext = false, bool IncludeCombatContext = false,
    bool StopAfterTwoTrees = false, bool IncludePoseContext = false, bool IncludeResourceContext = false, bool IncludeDanceEntryContext = false, int MovingPoseSeconds = 0, string? PoseStreamId = null);
internal sealed record W101PosePoint(double X, double Y, double Z);
internal sealed record W101PoseCandidate(string LayoutId, string Status, bool LiveQualified, bool MovementAuthorized,
    W101PosePoint? Position, double? YawRadians, long ObservedUtcTicks, int ReadCalls, int ReadBytes,
    JsonElement? ZoneCandidate = null, JsonElement? MovingWindowCandidate = null);
// Structural candidates are deliberately not the actionable turn snapshot.
// Raw layout rectangles have no qualified conversion to client pixels yet.
internal sealed record W101CombatUiControl(int Index, int? Parent, string Name, string Kind,
    int[]? RawRectangle, bool? Visible, bool? Enabled, int? CombatantIndex = null, string? DisplayedHealth = null);
internal record W101CombatPanels(int SchemaVersion, string Qualification, string GeometrySpace,
    bool? MetadataQualified, bool? CastabilityKnown, bool? PlanningVisible, bool? HandVisible, W101CombatUiControl[] Controls);
internal sealed record W101CombatUiContext(int SchemaVersion, string Qualification, string GeometrySpace,
    bool? MetadataQualified, bool? CastabilityKnown, bool? PlanningVisible, bool? HandVisible, W101CombatUiControl[] Controls,
    W101CombatFieldCandidates? FieldCandidates = null, W101CombatDuelCandidates? DuelCandidates = null,
    W101CombatDuelContinuityCandidate? DuelContinuityCandidate = null)
    : W101CombatPanels(SchemaVersion, Qualification, GeometrySpace, MetadataQualified, CastabilityKnown, PlanningVisible, HandVisible, Controls)
{
    // Set exclusively by the paired screen reader. Tree deserialization cannot supply this fact.
    internal W101CombatSelectionPrompt? ScreenPrompt { get; init; }
}
internal sealed record W101UiTreeResult(int SchemaVersion, string RunId, string Operation, string SourceSha256,
    WizwalkerTarget Target, string Status, string Code, bool? Loading, Dictionary<string, bool?> States,
    long ObservedUtcTicks, long StatesObservedUtcTicks, int DurationMs, bool CleanupConfirmed, bool HookRestored,
    int LoadingSamples, int TreeSamples, int TreeFailures, Dictionary<string, bool?> StableStates,
    W101QuestContext? QuestContext = null, W101QuestContext? StableQuestContext = null, W101CombatUiContext? CombatContext = null,
    string? InteractionTitle = null, string? StableInteractionTitle = null, W101PoseCandidate? PoseCandidate = null, W101ResourceReading? Resources = null, JsonElement? ResourceCandidate = null,
    W101WizardSubject? WizardSubject = null, W101WizardReference? WizardReference = null, W101DanceEntryContext? DanceEntryContext = null,
    JsonElement? PoseFailure = null, int? QuestGuideDistance = null, long? QuestGuideObservedUtcTicks = null,
    W101QuestArrowVisual? QuestArrowVisual = null, string? QuestArrowVisualStatus = null);
internal sealed record W101UiTreeRuntime(Func<WizwalkerTarget, bool> IsCurrent,
    Func<WizwalkerLaunch, W101UiTreeRequest, OperationContext, CancellationToken, Task<W101UiTreeResult>> Execute);

/// <summary>Explicit observation only. One optional scoped root-window hook under
/// the existing control owner. States are candidates until independently qualified;
/// no action, focus, model, network or arbitrary memory command is exposed.</summary>
internal static class W101UiTreeOperation
{
    internal static bool SupportsClientImage(string imageSha256) =>
        string.Equals(imageSha256, "544ab726ef7b920a5ccb67aa3d06b245db7e0012317d2fe7856d58c17c31cf7e", StringComparison.OrdinalIgnoreCase) ||
        string.Equals(imageSha256, "818dbe66037bcb6913a87ab4c2b5f77b0c4fad8d2d10bed921c9fe36ef7d1114", StringComparison.OrdinalIgnoreCase) ||
        string.Equals(imageSha256, "d410a2463e7ff0e221d6d11ca10fa53de265abd17cacfba211f9eeca8ec8511a", StringComparison.OrdinalIgnoreCase) ||
        // Owner-accepted 2026-11-24, not reviewed (see W101BuildHashCheck.OwnerAcceptedBuilds).
        string.Equals(imageSha256, "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960", StringComparison.OrdinalIgnoreCase);
    internal const string Id = "w101.ui-tree-observe";
    internal const string UnusableStateMessage = "UI state evidence is stale, inconsistent or unavailable; no action is authorized.";
    internal const string Version = "w101-ui-tree-v1";
    internal const int MaximumResultBytes = 262144;
    // Startup import/hook setup can consume the original 18s allowance before the
    // bounded observation starts. Leave headroom, and let the worker's own 3s
    // client.close() verification finish before the native forced-kill deadline.
    internal const int StartupAllowanceSeconds = 30;
    internal const int CooperativeStopSeconds = 8;
    internal const int TimeoutAllowanceSeconds = 45;
    internal const string WorkerSha256 = "a547ccc7867a9217c8244860b9f41b8686c94d5d38566657e7539f63dfea90c5";
    internal const string CommonHelperFileName = "w101_ui_common.py";
    internal const string CommonHelperSha256 = "9918da2f39835f9ede436aacd2fdfd488c203aa379b03e41a5c7a7fcc53c50cb";
    internal const string PoseReaderSha256 = "ee1dce9722c525c867bbee8d7701a349f0c223bbf5b22a9271ea7c3778503e63";
    private static readonly string[] StateNames = ["interactionPrompt", "dialogue", "menu", "nativeIdle"];
    private static readonly W101UiTreeRuntime Runtime = new(target => target.IsCurrent(), (launch, request, context, token) => ExecuteObservedAsync(launch, request, context, token));

    internal static string CommonHelperPath(WizwalkerLaunch launch) =>
        Path.GetFullPath(Path.Combine(Path.GetDirectoryName(launch.Worker)!, CommonHelperFileName));

    internal static string CommonHelperDigest(string path, bool verify)
    {
        var digest = GameExperiments.Digest(path);
        if (verify && !digest.Equals(CommonHelperSha256, StringComparison.OrdinalIgnoreCase))
            throw new InvalidDataException("The reviewed UI observation helper changed.");
        return digest;
    }

    private static async Task<W101UiTreeResult> ExecuteObservedAsync(WizwalkerLaunch launch, W101UiTreeRequest request,
        OperationContext context, CancellationToken token, string? expectedWizard = null, string? expectedZone = null,
        Action<PathObservation>? onSample = null)
    {
        if (request.MovingPoseSeconds == 0)
            return await WizwalkerWorker.ExecuteJsonAsync<W101UiTreeResult>(launch, request, context, token,
                request.DurationSeconds + StartupAllowanceSeconds, MaximumResultBytes,
                cooperativeStopSeconds: CooperativeStopSeconds).ConfigureAwait(false);
        var stream = new W101PoseStreamObservation(request.RunId, request.PoseStreamId!, request.Target, expectedWizard, expectedZone, onSample);
        var clock = System.Diagnostics.Stopwatch.StartNew();
        try
        {
            return await WizwalkerWorker.ExecuteJsonAsync<W101UiTreeResult>(launch, request, context, token,
                request.DurationSeconds + StartupAllowanceSeconds + (request.MovingPoseSeconds == 55 ? 55 : 0), MaximumResultBytes,
                line => stream.Receive(line, DateTime.UtcNow.Ticks, clock.Elapsed.TotalMilliseconds,
                    !token.IsCancellationRequested && context.Input?.CanDispatch == true &&
                    ReferenceEquals(context.Input, GameInputLease.Current) && request.Target.IsCurrent()),
                cooperativeStopSeconds: CooperativeStopSeconds).ConfigureAwait(false);
        }
        finally
        {
            stream.End("worker-ended");
            GameExperiments.WriteAtomic(Path.Combine(context.Directory, "pose-stream-consumption.json"), new
            {
                schemaVersion = 1, request.RunId, request.PoseStreamId, request.Target,
                stream.Accepted, stream.CandidateZone, stream.Ended, stream.SawLoading, stream.Reason,
                wizardIdentityQualified = false, zoneIdentityQualified = false, movementAuthorized = false
            });
        }
    }

    internal static OperationTicket Submit(OperationScheduler scheduler, WizwalkerSession session, WizwalkerLaunch launch,
        bool uiTreeEnabled, int durationSeconds = 15, W101UiTreeRuntime? runtime = null, bool includeQuestContext = false,
        bool includeCombatContext = false, bool includePoseContext = false, bool includeResourceContext = false, bool includeDanceEntryContext = false, int movingPoseSeconds = 0, bool capturePlanningFrame = false)
    {
        var request = PrepareObservation(session, launch, uiTreeEnabled, durationSeconds, runtime, includeQuestContext,
            includeCombatContext, includePoseContext, movingPoseSeconds);
        return scheduler.Submit(request, async (context, token) => {
            var worker = RunAsync(context, session.Target, launch, durationSeconds, includeQuestContext, runtime ?? Runtime, token, includeCombatContext, includePoseContext: includePoseContext, includeResourceContext: includeResourceContext, includeDanceEntryContext: includeDanceEntryContext, movingPoseSeconds: movingPoseSeconds, advisory: capturePlanningFrame);
            OperationOutcome outcome;
            try
            {
                if (capturePlanningFrame)
                    await W101AdvisoryWatch.PairWhileReadingAsync(worker, context.Directory, session.Target, token);
            }
            finally { outcome = await worker; }
            return outcome;
        });
    }

    internal static OperationRequest PrepareObservation(WizwalkerSession session, WizwalkerLaunch launch, bool uiTreeEnabled,
        int durationSeconds, W101UiTreeRuntime? runtime = null, bool includeQuestContext = false,
        bool includeCombatContext = false, bool includePoseContext = false, int movingPoseSeconds = 0)
    {
        if ((movingPoseSeconds is < 0 or > 3 && !(movingPoseSeconds == 55 && durationSeconds == 3 && includeQuestContext)) || movingPoseSeconds > 0 && !includePoseContext) throw new ArgumentOutOfRangeException(nameof(movingPoseSeconds));
        if (!uiTreeEnabled) throw new InvalidOperationException("Enable the optional UI-tree reader for this check first.");
        if (durationSeconds is < 1 or > 60) throw new ArgumentOutOfRangeException(nameof(durationSeconds));
        WizwalkerWorker.ValidateLimits(durationSeconds + StartupAllowanceSeconds, MaximumResultBytes, CooperativeStopSeconds);
        var validation = runtime is null ? null : new WizwalkerRuntime(runtime.IsCurrent, (_, _, _, _) => throw new InvalidOperationException("Validation only."));
        var request = WizwalkerOperation.Prepare(session, launch, validation, Id, Version, WorkerSha256);
        var helper = CommonHelperPath(launch);
        var helperDigest = CommonHelperDigest(helper, verify: runtime is null);
        var pins = request.Pins.ToDictionary(pair => pair.Key, pair => pair.Value);
        pins[helper] = helperDigest;
        if (includePoseContext)
        {
            foreach (var (name, expected) in new[] { ("w101_pose_reader.py", PoseReaderSha256), ("w101_combat_reader.py", W101CombatRuntime.FieldReaderSha256),
                ("w101_zone_reader.py", "2c50619b1f004af7acc2e6c159efe4a787cb75b02ea042db38ecf61bbfb4ff13"),
                ("w101_moving_pose.py", "59c279dde2a8e97d03e0fc1823d7fbb85528c85803a9bffc73abec4dd45eb4b6") })
            {
                var path = Path.Combine(Path.GetDirectoryName(launch.Worker)!, name);
                if (!GameExperiments.Digest(path).Equals(expected, StringComparison.OrdinalIgnoreCase))
                    throw new InvalidDataException("Reviewed pose dependency changed.");
                pins[Path.GetFullPath(path)] = expected;
            }
        }
        if (includeCombatContext)
        {
            var fields = Path.Combine(Path.GetDirectoryName(launch.Worker)!, "w101_combat_reader.py");
            if (runtime is null && !GameExperiments.Digest(fields).Equals(W101CombatRuntime.FieldReaderSha256, StringComparison.OrdinalIgnoreCase))
                throw new InvalidOperationException("The reviewed combat field reader changed.");
            pins[Path.GetFullPath(fields)] = GameExperiments.Digest(fields);
            var duel = Path.Combine(Path.GetDirectoryName(launch.Worker)!, "w101_duel_reader.py");
            if (runtime is null && !GameExperiments.Digest(duel).Equals(W101CombatRuntime.DuelReaderSha256, StringComparison.OrdinalIgnoreCase))
                throw new InvalidOperationException("The reviewed duel reader changed.");
            pins[Path.GetFullPath(duel)] = GameExperiments.Digest(duel);
        }
        // The operation deadline must exceed the worker budget plus its forced-stop
        // grace so the scheduler does not cancel before cleanup can be verified.
        request = request with { TimeoutSeconds = durationSeconds + TimeoutAllowanceSeconds + movingPoseSeconds, Pins = pins };
        return request;
    }

    internal static async Task<OperationOutcome> RunAsync(OperationContext context, WizwalkerTarget target, WizwalkerLaunch launch,
        int durationSeconds, bool includeQuestContext, W101UiTreeRuntime runtime, CancellationToken token, bool includeCombatContext = false,
        bool stopAfterTwoTrees = false, bool includePoseContext = false, bool includeResourceContext = false, bool includeDanceEntryContext = false, int movingPoseSeconds = 0, bool advisory = false)
    {
        token.ThrowIfCancellationRequested();
        if (context.Input is not { CanDispatch: true } || !ReferenceEquals(context.Input, GameInputLease.Current) || !runtime.IsCurrent(target))
            throw new InvalidOperationException("The selected client or control ownership changed.");
        var request = new W101UiTreeRequest(1, context.Request.Id, Version, true, false, target,
            launch.SourceRoot, WizwalkerOperation.SourceSha256, 8, durationSeconds, true, includeQuestContext, includeCombatContext, stopAfterTwoTrees, includePoseContext, includeResourceContext, includeDanceEntryContext, movingPoseSeconds,
            movingPoseSeconds > 0 ? Guid.NewGuid().ToString("N") : null);
        var requestPath = Path.Combine(context.Directory, "ui-request.json");
        GameExperiments.WriteAtomic(requestPath, request);
        W101UiTreeResult result;
        try { result = await runtime.Execute(launch, request, context, token).ConfigureAwait(false); }
        catch
        {
            context.Input.RequireRecovery("UI observer ended without verified hook restoration and disconnect.");
            throw;
        }
        if (!result.CleanupConfirmed || result.RunId != request.RunId || result.Target != target ||
            result.SchemaVersion != 1 || result.Operation != Version || result.SourceSha256 != WizwalkerOperation.SourceSha256 ||
            result.Status is not ("observed" or "unavailable" or "cancelled") || result.Status == "observed" && !result.HookRestored)
        {
            context.Input.RequireRecovery("UI observation restoration or result identity is unconfirmed.");
            return new(OperationState.CleanupFailed, "UI hook restoration or disconnect needs review; gameplay remains blocked.", [requestPath]);
        }
        if (runtime == Runtime && !stopAfterTwoTrees && includeQuestContext && result.Loading == false &&
            result.Status == "observed" && result.StableQuestContext?.ObjectiveText is not null &&
            !includePoseContext && result.CombatContext?.HandVisible != true &&
            result.CombatContext?.PlanningVisible != true && result.QuestGuideObservedUtcTicks == result.StatesObservedUtcTicks)
        {
            using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
            deadline.CancelAfter(TimeSpan.FromSeconds(2));
            bool Ready() => !deadline.IsCancellationRequested && context.Input is { CanDispatch: true } &&
                ReferenceEquals(context.Input, GameInputLease.Current) && runtime.IsCurrent(target);
            try
            {
                var visual = await W101ModuleObserver.ReadCapturedFrameAsync(target, WindowObserver.GetCaptureSize(target.Window), Ready,
                    (frame, stamp, ct) =>
                    {
                        var age = FrameTimeline.TimestampMs() - stamp;
                        long ticks = DateTime.UtcNow.Ticks - (long)(age * TimeSpan.TicksPerMillisecond);
                        return ticks < result.StatesObservedUtcTicks || ticks - result.StatesObservedUtcTicks > 2 * TimeSpan.TicksPerSecond
                            ? Task.FromResult<W101QuestArrowVisual?>(null)
                            : W101QuestArrowVisual.ReadAsync(frame, ticks, result.QuestGuideDistance is null, ct);
                    }, deadline.Token).ConfigureAwait(false);
                if (Ready()) result = result with
                {
                    QuestArrowVisual = visual,
                    QuestArrowVisualStatus = visual is null ? "no-fresh-unique-arrow" : "screen-angle-candidate"
                };
            }
            catch (Exception e) when (!token.IsCancellationRequested && e is not OutOfMemoryException)
            {
                result = result with { QuestArrowVisualStatus = e.GetType().Name };
            }
            token.ThrowIfCancellationRequested();
        }
        var resultPath = Path.Combine(context.Directory, "ui-result.json");
        GameExperiments.WriteAtomic(resultPath, result);
        var trace = Path.Combine(context.Directory, "ui-observations.jsonl");
        string[] artifacts = File.Exists(trace) ? [requestPath, resultPath, trace] : [requestPath, resultPath];
        var consumption = Path.Combine(context.Directory, "pose-stream-consumption.json");
        if (File.Exists(consumption)) artifacts = [.. artifacts, consumption];
        if (result.Status == "cancelled") return new(OperationState.Cancelled, "UI observation stopped; cleanup confirmed. No game inputs sent.", artifacts);
        if (result.Status != "observed")
        {
            var message = result.Code is "root-signature-unavailable" or "root-instruction-changed" or "scratch-signature-unavailable" or "client-build-unreviewed"
                ? "This W101 client does not match the reviewed UI reader. Hook setup was withheld; disconnected cleanly. Visual observation remains available."
                : "No complete UI tree was obtained; cleanup confirmed. Visual observation remains available.";
            return new(OperationState.Failed, message, artifacts);
        }
        var now = DateTime.UtcNow.Ticks;
        bool ValidStates(Dictionary<string, bool?>? values) => values is { Count: 4 } && StateNames.All(values.ContainsKey);
        if (!runtime.IsCurrent(target) || !ValidStates(result.States) || !ValidStates(result.StableStates) ||
            result.TreeSamples is < 1 or > 120 || result.LoadingSamples is < 0 or > 1000 || result.TreeFailures is < 0 or > 120 ||
            result.DurationMs < 0 || result.DurationMs > (durationSeconds + movingPoseSeconds + 20) * 1000 ||
            result.ObservedUtcTicks <= 0 || result.ObservedUtcTicks > now || now - result.ObservedUtcTicks > TimeSpan.FromSeconds(5).Ticks ||
            result.StatesObservedUtcTicks > now || result.StatesObservedUtcTicks > result.ObservedUtcTicks ||
            result.States.Values.Any(value => value is not null) && (result.StatesObservedUtcTicks <= 0 || now - result.StatesObservedUtcTicks > TimeSpan.FromSeconds(5).Ticks) ||
            result.StableStates.Any(pair => pair.Value is not null && result.States[pair.Key] != pair.Value) ||
            !ValidQuestContext(result, includeQuestContext, now) || !ValidCombatContext(result, includeCombatContext, now, advisory) ||
            !ValidInteractionTitle(result, now, 5000) || !ValidPose(result.PoseCandidate, includePoseContext, now) ||
            !ValidResources(result, includeResourceContext, now) || !W101DanceEntryContext.Valid(result.DanceEntryContext, includeDanceEntryContext, result, now))
            return new(OperationState.Failed, UnusableStateMessage, artifacts);
        if (includeCombatContext)
        {
            var readiness = Path.Combine(context.Directory, "combat-readiness.json");
            GameExperiments.WriteAtomic(readiness, W101CombatRuntime.Assess(result, now));
            artifacts = [.. artifacts, readiness];
        }
        if (result.Resources is not null)
        {
            var values = new Dictionary<string, System.Text.Json.JsonElement>();
            W101ResourceFacts.Add(values, result.Resources, result.StatesObservedUtcTicks);
            var subject = W101WizardFacts.AddObserved(values, result, DateTime.UtcNow.Ticks);
            var facts = new JobFacts("wizard101", W101QuestStep.TargetBinding(target),
                new DateTime(result.StatesObservedUtcTicks, DateTimeKind.Utc), values, "reviewed-w101-ui-tree", subject);
            var path = Path.Combine(context.Directory, "resource-facts.json");
            GameExperiments.WriteAtomic(path, new { schemaVersion = 1, facts, aliases = JobAliasRegister.Snapshot(facts, DateTime.UtcNow) });
            artifacts = [.. artifacts, path];
        }
        return new(OperationState.Completed,
            $"Observed {result.TreeSamples} UI trees and {result.LoadingSamples} loading samples; root hook restored and disconnected. Candidate states only; no game inputs sent.", artifacts);
    }

    internal static bool ValidResources(W101UiTreeResult result, bool included, long now)
    {
        if (result.Resources is not { } reading) return true;
        return included && result.Status == "observed" && result.CleanupConfirmed && result.HookRestored && result.Loading == false &&
            result.StatesObservedUtcTicks > 0 && reading.Status == "observed" && reading.ObservedUtcTicks >= result.StatesObservedUtcTicks &&
            reading.ObservedUtcTicks <= now && reading.ObservedUtcTicks - result.StatesObservedUtcTicks <= TimeSpan.FromSeconds(2).Ticks &&
            reading.Values is { Count: <= 4 } && reading.CurrentValues is { Count: >= 2 and <= 4 } values &&
            values.ContainsKey("health") && values.ContainsKey("mana") && values.All(p =>
                p.Key is "health" or "mana" or "energy" or "potions" && double.IsFinite(p.Value) && p.Value >= 0 &&
                (p.Key == "potions" ? p.Value <= 100 && reading.Values.ContainsKey("potions") : p.Value <= 100000 && p.Value == Math.Truncate(p.Value))) &&
            reading.Values.All(p => reading.Source == "hud-controls-and-correlated-stats" &&
                p.Key is "health" or "mana" or "energy" or "potions" && p.Value is { } pair &&
                values.TryGetValue(p.Key, out var current) && current == pair.Current && double.IsFinite(pair.Maximum) &&
                pair.Maximum > 0 && (p.Key == "potions" ? pair.Maximum <= 100 : pair.Maximum <= 100000 && pair.Maximum == Math.Truncate(pair.Maximum)) && pair.Current <= pair.Maximum);
    }

    internal static bool ValidPose(W101PoseCandidate? pose, bool included, long now)
    {
        if (pose is null) return true;
        if (!included || pose.LiveQualified || pose.MovementAuthorized || pose.LayoutId != "archived-wizwalker-actor-body" ||
            pose.ObservedUtcTicks <= 0 || pose.ObservedUtcTicks > now || now - pose.ObservedUtcTicks > TimeSpan.FromSeconds(5).Ticks ||
            pose.ReadCalls is < 0 or > 6 || pose.ReadBytes is < 0 or > 72) return false;
        if (pose.Status == "unknown") return pose.Position is null && pose.YawRadians is null;
        return pose.Status == "candidate" && pose.ReadCalls == 6 && pose.ReadBytes == 72 && pose.Position is { } point &&
            new[] { point.X, point.Y, point.Z }.All(value => double.IsFinite(value) && Math.Abs(value) <= 10000000) &&
            pose.YawRadians is { } yaw && double.IsFinite(yaw) && Math.Abs(yaw) <= 2 * Math.PI + .01;
    }

    /// <summary>Bounded serial observation for a trusted parent operation, reusing
    /// its current lease. The parent must admit the same worker/helper/image pins.</summary>
    internal static Task<W101UiTreeResult> ReadOwnedAsync(OperationContext parent, WizwalkerTarget target,
        WizwalkerLaunch launch, int index, CancellationToken token) => ReadOwnedAsync(parent, target, launch, index, token, false);

    /// <summary>One bounded streaming observer for a trusted owned navigation stage.
    /// Caller must await cleanup before another UI reader starts.</summary>
    internal static Task<OperationOutcome> WatchOwnedAsync(OperationContext parent, WizwalkerTarget target,
        WizwalkerLaunch launch, CancellationToken token, bool includeCombatContext = false, int durationSeconds = 40)
    {
        if (!parent.Request.WritesGame || parent.Request.DelegatedInput)
            throw new InvalidOperationException("Streaming observation requires owned control.");
        if (durationSeconds is < 1 or > 60) throw new ArgumentOutOfRangeException(nameof(durationSeconds));
        foreach (var path in new[] { launch.Worker, CommonHelperPath(launch), target.ImagePath })
            if (!parent.Request.Pins.TryGetValue(Path.GetFullPath(path), out var digest) || GameExperiments.Digest(path) != digest)
                throw new InvalidDataException("Navigation observer pins changed.");
        if (includeCombatContext)
            foreach (var name in new[] { "w101_combat_reader.py", "w101_duel_reader.py" })
            {
                var path = Path.GetFullPath(Path.Combine(Path.GetDirectoryName(launch.Worker)!, name));
                if (!parent.Request.Pins.TryGetValue(path, out var pin) || GameExperiments.Digest(path) != pin)
                    throw new InvalidDataException("Combat observer pins changed.");
            }
        return RunAsync(parent, target, launch, durationSeconds, false, Runtime, token, includeCombatContext);
    }

    internal static async Task<W101UiTreeResult> ReadOwnedAsync(OperationContext parent, WizwalkerTarget target,
        WizwalkerLaunch launch, int index, CancellationToken token, bool includePoseContext, bool includeResourceContext = false,
        bool includeDanceEntryContext = false, int movingPoseSeconds = 0, bool includeCombatContext = false,
        string? expectedWizard = null, string? expectedZone = null, Action<PathObservation>? onSample = null)
    {
        if (index is < 0 or > 31) throw new InvalidDataException("Quest observation budget exceeded.");
        if (!parent.Request.WritesGame || parent.Request.DelegatedInput)
            throw new InvalidOperationException("Owned UI reads require the existing exclusive scheduler admission.");
        foreach (var path in new[] { launch.Worker, CommonHelperPath(launch), target.ImagePath })
            if (!parent.Request.Pins.TryGetValue(Path.GetFullPath(path), out var digest) ||
                !GameExperiments.Digest(path).Equals(digest, StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("Parent UI observer pins changed or are missing.");
        if (includePoseContext)
            foreach (var name in new[] { "w101_pose_reader.py", "w101_combat_reader.py" })
            {
                var path = Path.GetFullPath(Path.Combine(Path.GetDirectoryName(launch.Worker)!, name));
                if (!parent.Request.Pins.TryGetValue(path, out var pin) || GameExperiments.Digest(path) != pin)
                    throw new InvalidDataException("Parent pose observer pins changed or are missing.");
            }
        if (includeCombatContext)
            foreach (var name in new[] { "w101_combat_reader.py", "w101_duel_reader.py" })
            {
                var path = Path.GetFullPath(Path.Combine(Path.GetDirectoryName(launch.Worker)!, name));
                if (!parent.Request.Pins.TryGetValue(path, out var pin) || GameExperiments.Digest(path) != pin)
                    throw new InvalidDataException("Parent combat observer pins changed or are missing.");
            }
        var directory = Path.Combine(parent.Directory, "read-" + index.ToString("D2", System.Globalization.CultureInfo.InvariantCulture));
        if (Directory.Exists(directory)) throw new IOException("Observation folder already exists.");
        Directory.CreateDirectory(directory);
        var observer = onSample is null ? Runtime : new W101UiTreeRuntime(Runtime.IsCurrent,
            (worker, request, owner, cancellation) => ExecuteObservedAsync(worker, request, owner, cancellation, expectedWizard, expectedZone, onSample));
        var outcome = await RunAsync(parent with { Directory = directory }, target, launch, 2, true, observer, token,
            includeCombatContext, stopAfterTwoTrees: true, includePoseContext: includePoseContext,
            includeResourceContext: includeResourceContext, includeDanceEntryContext: includeDanceEntryContext,
            movingPoseSeconds: movingPoseSeconds).ConfigureAwait(false);
        if (outcome.State != OperationState.Completed)
        {
            var resultPath = Path.Combine(directory, "ui-result.json");
            if (outcome.State is OperationState.Failed or OperationState.Cancelled && File.Exists(resultPath))
            {
                var rejected = JsonSerializer.Deserialize<W101UiTreeResult>(GameExperiments.BoundedBytes(resultPath, MaximumResultBytes), WizwalkerOperation.Json);
                if (VerifiedCleanNonObservation(rejected, target, parent.Request.Id))
                {
                    if (outcome.State == OperationState.Cancelled && rejected!.Status == "cancelled")
                        throw new W101UiObservationCancelledException(outcome.Message, token);
                    if (outcome.State == OperationState.Failed && rejected!.Status == "unavailable")
                        throw new W101UiObservationUnavailableException(outcome.Message);
                }
            }
            throw new InvalidOperationException(outcome.Message);
        }
        return JsonSerializer.Deserialize<W101UiTreeResult>(GameExperiments.BoundedBytes(Path.Combine(directory, "ui-result.json"), MaximumResultBytes), WizwalkerOperation.Json)
            ?? throw new InvalidDataException("Missing UI observation.");
    }

    internal static bool VerifiedCleanNonObservation(W101UiTreeResult? result, WizwalkerTarget target, string runId) =>
        result is { Status: "unavailable" or "cancelled", CleanupConfirmed: true, HookRestored: true } &&
        result.Target == target && result.RunId == runId && result.SchemaVersion == 1 &&
        result.Operation == Version && result.SourceSha256 == WizwalkerOperation.SourceSha256;

    /// <summary>Bounded source-backed prompt evidence, not permission to press X.
    /// An absent title remains unknown; a stable title must agree with this reading.</summary>
    internal static bool ValidInteractionTitle(W101UiTreeResult result, long now, int maximumAgeMs = 2000)
    {
        if (result.InteractionTitle is null) return result.StableInteractionTitle is null;
        return W101QuestStep.ValidText(result.InteractionTitle, 160, optional: false) &&
            (result.StableInteractionTitle is null || result.StableInteractionTitle == result.InteractionTitle &&
                result.TreeSamples >= 2 && result.StableStates.GetValueOrDefault("interactionPrompt") == true) &&
            result.States.GetValueOrDefault("interactionPrompt") == true && result.Loading == false &&
            result.StatesObservedUtcTicks > 0 && result.StatesObservedUtcTicks <= result.ObservedUtcTicks &&
            result.ObservedUtcTicks <= now && now - result.StatesObservedUtcTicks <= TimeSpan.FromMilliseconds(maximumAgeMs).Ticks;
    }

    internal static bool ValidQuestContext(W101UiTreeResult result, bool included, long now)
    {
        if (result.QuestContext is null) return result.StableQuestContext is null;
        return included && W101QuestStep.ValidText(result.QuestContext.ObjectiveText, 256, optional: true) &&
            W101QuestStep.ValidText(result.QuestContext.DialogueText, 2048, optional: true) &&
            (result.StableQuestContext is null || result.StableQuestContext == result.QuestContext) &&
            result.Loading == false && result.StatesObservedUtcTicks > 0 && result.StatesObservedUtcTicks <= now &&
            result.StatesObservedUtcTicks <= result.ObservedUtcTicks && now - result.StatesObservedUtcTicks <= TimeSpan.FromSeconds(5).Ticks;
    }

    internal static bool ValidCombatContext(W101UiTreeResult result, bool included, long now, bool advisory = false)
    {
        var combat = result.CombatContext;
        if (combat is null) return true;
        return included && result.Loading == false &&
            ValidCombatPanels(combat, result.StatesObservedUtcTicks, result.ObservedUtcTicks, now) &&
            (advisory && result.Target?.ImageSha256 == "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960" ? W101CombatRuntime.ValidAdvisoryFields(combat) : W101CombatRuntime.ValidCandidates(combat)) && W101CombatRuntime.ValidDuelContinuity(combat, result.StatesObservedUtcTicks);
    }

    internal static bool ValidCombatPanels(W101CombatPanels combat, long acquired, long emitted, long now)
    {
        if (combat.SchemaVersion != 1 || combat.Qualification != "structural-unqualified" ||
            combat.GeometrySpace != "raw-layout-unqualified" || combat.MetadataQualified != false || combat.CastabilityKnown != false ||
            combat.PlanningVisible is null || combat.HandVisible is null || combat.HandVisible == true && combat.PlanningVisible != true ||
            combat.Controls is null || combat.Controls.Length > 64 || acquired <= 0 || acquired > now ||
            acquired > emitted || now - acquired > TimeSpan.FromSeconds(5).Ticks)
            return false;
        var ids = new HashSet<int>();
        foreach (var control in combat.Controls)
        {
            if (control is null || control.Index is < 0 or >= 384 || !ids.Add(control.Index) ||
                control.Parent is < 0 or >= 384 || control.Parent == control.Index || control.Name is null ||
                control.Name.Length > 128 || control.Name.Any(char.IsControl) || control.Visible != true || control.Enabled is null ||
                control.Kind is not ("planning-container" or "hand-container" or "hand-descendant" or "combatant-container" or
                    "combatant-label" or "done-container" or "button-candidate")) return false;
            if (control.RawRectangle is { } rect && (rect.Length != 4 || rect.Any(v => v is < -65536 or > 65536) ||
                rect[0] >= rect[2] || rect[1] >= rect[3])) return false;
            if (control.CombatantIndex is { } combatantIndex &&
                (control is not { Name: "Health", Kind: "combatant-label" } ||
                 !combat.Controls.Any(owner => owner is { Kind: "combatant-container" } && owner.Index == combatantIndex)))
                return false;
            if (control.DisplayedHealth is { } health && (control.CombatantIndex is null || health.Length > 32 ||
                !Regex.IsMatch(health, @"\A(?:[0-9]{1,8}|[0-9]{1,3}(?:,[0-9]{3}){1,2})(?: */ *(?:[0-9]{1,8}|[0-9]{1,3}(?:,[0-9]{3}){1,2}))?\z")))
                return false;
        }
        return combat.Controls.Count(c => c.Kind == "planning-container") == (combat.PlanningVisible == true ? 1 : 0) &&
            combat.Controls.Count(c => c.Kind == "hand-container") == (combat.HandVisible == true ? 1 : 0);
    }
}




