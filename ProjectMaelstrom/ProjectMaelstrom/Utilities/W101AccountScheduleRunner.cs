using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal sealed record RewardWindowRecord(
    long LastAttemptedUtcTicks = 0,
    long LastVerifiedCollectionUtcTicks = 0,
    long NextEligibleUtcTicks = 0);

/// <summary>
/// Persisted multi-session schedule state coordinating periodic UKP Wilt-Revive sweeps and
/// Questing/Combat Autopilot cycles without losing timer history across restarts.
/// Separates <see cref="LastAttemptedUtcTicks"/>, <see cref="LastVerifiedCollectionUtcTicks"/>,
/// and <see cref="NextEligibleUtcTicks"/> so failed sweeps retry without consuming cooldowns.
/// </summary>
internal sealed record W101AccountScheduleState(
    long LastDailyCircuitUtcTicks = 0,
    int DailyCircuitSweepsCompleted = 0,
    int AutopilotRunsCompleted = 0,
    int CrownBlocksRecorded = 0,
    string LastMode = "idle",
    string? LastReason = null,
    long LastAttemptedUtcTicks = 0,
    long LastVerifiedCollectionUtcTicks = 0,
    long NextEligibleUtcTicks = 0,
    IReadOnlyDictionary<string, RewardWindowRecord>? WizardRewardWindows = null);

internal sealed record W101AccountScheduleOptions(
    int DailyCircuitIntervalMinutes = 240,
    int MaxScheduleCycles = 4,
    bool EnableDailyCircuit = true,
    bool EnableQuestAutopilot = true);

/// <summary>
/// Cron + Questing Account Schedule Coordinator orchestrating alternating
/// <see cref="W101WholeGameConductor.ComposeDailyCircuitJob"/> sweeps and
/// <see cref="W101WholeGameConductor.ComposeAutopilotJob"/> runs under one <see cref="OperationScheduler"/>
/// with atomic checkpoint persistence.
/// </summary>
internal static class W101AccountScheduleRunner
{
    internal static W101AccountScheduleState LoadCheckpoint(string checkpointPath)
    {
        if (string.IsNullOrWhiteSpace(checkpointPath) || !File.Exists(checkpointPath))
            return new W101AccountScheduleState();

        try
        {
            string raw = File.ReadAllText(checkpointPath);
            return JsonSerializer.Deserialize<W101AccountScheduleState>(raw) ?? new W101AccountScheduleState();
        }
        catch
        {
            return new W101AccountScheduleState();
        }
    }

    internal static void SaveCheckpoint(string checkpointPath, W101AccountScheduleState state)
    {
        if (string.IsNullOrWhiteSpace(checkpointPath))
            return;

        string? dir = Path.GetDirectoryName(Path.GetFullPath(checkpointPath));
        if (!string.IsNullOrWhiteSpace(dir))
            Directory.CreateDirectory(dir);
        GameExperiments.WriteAtomic(checkpointPath, state);
    }

    internal static bool IsDailyCircuitDue(long nowUtcTicks, long lastDailyCircuitUtcTicks, int intervalMinutes)
    {
        if (lastDailyCircuitUtcTicks <= 0)
            return true;
        long elapsedTicks = nowUtcTicks - lastDailyCircuitUtcTicks;
        return elapsedTicks >= TimeSpan.FromMinutes(Math.Max(1, intervalMinutes)).Ticks;
    }

    internal static bool IsDailyCircuitDue(long nowUtcTicks, W101AccountScheduleState state, int intervalMinutes)
    {
        if (state.NextEligibleUtcTicks > 0)
            return nowUtcTicks >= state.NextEligibleUtcTicks;
        long baseline = state.LastVerifiedCollectionUtcTicks > 0
            ? state.LastVerifiedCollectionUtcTicks
            : state.LastDailyCircuitUtcTicks;
        return IsDailyCircuitDue(nowUtcTicks, baseline, intervalMinutes);
    }

    internal static async Task<OperationReceipt> RunCancellableAsync(
        OperationScheduler scheduler,
        PreparedDeckJob job,
        CancellationToken token)
    {
        var ticket = scheduler.Submit(job.Request, job.Execute);
        using var cancel = token.Register(ticket.Cancel);
        return await ticket.Completion.ConfigureAwait(false);
    }

    internal static async Task<W101AccountScheduleState> RunScheduleAsync(
        OperationScheduler scheduler,
        W101WholeGameBindings bindings,
        bool enableActions,
        string dailyCircuitRequestJson,
        string checkpointPath,
        W101AccountScheduleOptions? scheduleOptions = null,
        W101DailyCircuitOptions? dailyOptions = null,
        W101AutopilotOptions? autopilotOptions = null,
        CancellationToken token = default)
    {
        ArgumentNullException.ThrowIfNull(scheduler);
        ArgumentNullException.ThrowIfNull(bindings);
        scheduleOptions ??= new W101AccountScheduleOptions();

        var state = LoadCheckpoint(checkpointPath);

        for (int cycle = 0; cycle < Math.Max(1, scheduleOptions.MaxScheduleCycles); cycle++)
        {
            token.ThrowIfCancellationRequested();
            long nowTicks = bindings.UtcTicks();

            if (scheduleOptions.EnableDailyCircuit &&
                IsDailyCircuitDue(nowTicks, state, scheduleOptions.DailyCircuitIntervalMinutes))
            {
                var dailyJob = W101WholeGameConductor.ComposeDailyCircuitJob(
                    bindings,
                    enableActions,
                    dailyCircuitRequestJson,
                    dailyOptions);
                var outcome = await RunCancellableAsync(scheduler, dailyJob, token).ConfigureAwait(false);
                bool crown = outcome.Message?.Contains("crown", StringComparison.OrdinalIgnoreCase) == true;
                bool verifiedSuccess = outcome.State == OperationState.Completed && !crown;
                long finishedTicks = bindings.UtcTicks();
                long intervalTicks = TimeSpan.FromMinutes(Math.Max(1, scheduleOptions.DailyCircuitIntervalMinutes)).Ticks;
                long nextEligible = verifiedSuccess
                    ? finishedTicks + intervalTicks
                    : state.NextEligibleUtcTicks;
                long verifiedCollection = verifiedSuccess
                    ? finishedTicks
                    : state.LastVerifiedCollectionUtcTicks;

                var windows = state.WizardRewardWindows is not null
                    ? new Dictionary<string, RewardWindowRecord>(state.WizardRewardWindows, StringComparer.OrdinalIgnoreCase)
                    : new Dictionary<string, RewardWindowRecord>(StringComparer.OrdinalIgnoreCase);
                string wizardKey = $"pid-{bindings.Target.ProcessId}";
                var prevWin = windows.GetValueOrDefault(wizardKey) ?? new RewardWindowRecord();
                windows[wizardKey] = new RewardWindowRecord(
                    LastAttemptedUtcTicks: finishedTicks,
                    LastVerifiedCollectionUtcTicks: verifiedSuccess ? finishedTicks : prevWin.LastVerifiedCollectionUtcTicks,
                    NextEligibleUtcTicks: verifiedSuccess ? finishedTicks + intervalTicks : prevWin.NextEligibleUtcTicks);

                state = state with
                {
                    LastDailyCircuitUtcTicks = verifiedSuccess ? finishedTicks : state.LastDailyCircuitUtcTicks,
                    LastAttemptedUtcTicks = finishedTicks,
                    LastVerifiedCollectionUtcTicks = verifiedCollection,
                    NextEligibleUtcTicks = nextEligible,
                    WizardRewardWindows = windows,
                    DailyCircuitSweepsCompleted = state.DailyCircuitSweepsCompleted + (verifiedSuccess ? 1 : 0),
                    CrownBlocksRecorded = state.CrownBlocksRecorded + (crown ? 1 : 0),
                    LastMode = "daily-circuit",
                    LastReason = outcome.Message,
                };
                SaveCheckpoint(checkpointPath, state);

                if (crown || outcome.State != OperationState.Completed)
                    break;
            }
            else if (scheduleOptions.EnableQuestAutopilot)
            {
                var autoJob = W101WholeGameConductor.ComposeAutopilotJob(
                    bindings,
                    enableActions,
                    autopilotOptions);
                var outcome = await RunCancellableAsync(scheduler, autoJob, token).ConfigureAwait(false);
                bool crown = outcome.Message?.Contains("crown", StringComparison.OrdinalIgnoreCase) == true;
                state = state with
                {
                    AutopilotRunsCompleted = state.AutopilotRunsCompleted + (outcome.State == OperationState.Completed ? 1 : 0),
                    CrownBlocksRecorded = state.CrownBlocksRecorded + (crown ? 1 : 0),
                    LastMode = "quest-autopilot",
                    LastReason = outcome.Message,
                };
                SaveCheckpoint(checkpointPath, state);

                if (crown || outcome.State != OperationState.Completed)
                    break;
            }
            else
            {
                break;
            }
        }

        return state;
    }
}
