namespace ProjectMaelstrom.Utilities;

/// <summary>Everything one startup self-check learned, including which steps could not run and why.</summary>
internal sealed record W101StartupReport(
    BuildReviewResult? Build,
    ClientSettingsResult? Settings,
    UiVerificationResult? Ui,
    bool? MemoryVerified,
    W101FallbackSignals Signals,
    W101FallbackDecision Decision,
    IReadOnlyList<string> StepFailures);

/// <summary>
/// The "on summons" sequence: ask the running game what build it is, what window settings it has, whether the UI
/// channel reads, and whether memory reads verify, then hand the results to <see cref="W101FallbackController"/>.
/// Pure composition over the existing outbound steps. It adds no new game access: each step is injected, so callers
/// choose what is allowed (and tests use fakes).
///
/// A step that throws is recorded and treated as "not verified", never as healthy, and never stops the later steps:
/// a missing window must not stop the hash check from being reported as failed, and a failed UI read must not hide a
/// good memory read. Memory verification is injected because its reader lives in Python
/// (tools/w101_verify_memory_outbound.py); pass null when it is not available and it stays unverified.
/// </summary>
internal static class W101StartupSelfCheck
{
    internal static async Task<W101StartupReport> RunAsync(
        W101FallbackController controller,
        IGameIdentityProvider identity,
        IGamePerceptionProvider perception,
        OperationContext context,
        bool processObservationAllowed,
        Func<IReadOnlyList<GameWindow>>? listWindows = null,
        Func<GameWindow, ClientSettingsResult>? readSettings = null,
        Func<CancellationToken, Task<bool?>>? verifyMemory = null,
        bool hardStopLatched = false,
        bool cleanupUncertain = false,
        CancellationToken cancellation = default)
    {
        ArgumentNullException.ThrowIfNull(controller);
        ArgumentNullException.ThrowIfNull(identity);
        ArgumentNullException.ThrowIfNull(perception);
        var failures = new List<string>();

        BuildReviewResult? build = null;
        try { build = W101CheckHashCommand.RunOutbound(identity, listWindows); }
        catch (Exception ex) when (ex is not OperationCanceledException) { failures.Add("check-hash: " + ex.Message); }

        ClientSettingsResult? settings = null;
        try
        {
            var windows = (listWindows ?? GameWindows.List)().Where(w => w.ProcessName == "WizardGraphicalClient").ToArray();
            if (windows.Length != 1) throw new InvalidOperationException(
                windows.Length == 0 ? "No Wizard101 window is currently running." : $"{windows.Length} Wizard101 windows are running.");
            settings = (readSettings ?? W101VerifySettingsCommand.RunOutbound)(windows[0]);
        }
        catch (Exception ex) when (ex is not OperationCanceledException) { failures.Add("verify-settings: " + ex.Message); }

        UiVerificationResult? ui = null;
        try { ui = await W101VerifyUiCommand.RunOutboundAsync(perception, context, cancellation).ConfigureAwait(false); }
        catch (Exception ex) when (ex is not OperationCanceledException) { failures.Add("verify-ui: " + ex.Message); }

        bool? memory = null;
        if (verifyMemory is not null)
        {
            try { memory = await verifyMemory(cancellation).ConfigureAwait(false); }
            catch (Exception ex) when (ex is not OperationCanceledException) { failures.Add("verify-memory: " + ex.Message); }
        }

        var signals = new W101FallbackSignals(build, processObservationAllowed, memory, settings, ui, hardStopLatched, cleanupUncertain);
        return new W101StartupReport(build, settings, ui, memory, signals, controller.Evaluate(signals), failures);
    }
}
