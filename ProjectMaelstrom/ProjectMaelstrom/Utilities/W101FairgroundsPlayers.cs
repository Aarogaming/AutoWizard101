namespace ProjectMaelstrom.Utilities;

/// <summary>What a minigame player gets from the shared Fairgrounds wrapper: the owned visit,
/// the selected window and capture geometry, the time Play was pressed, the wrapper's readiness
/// check and input tag. The wrapper owns everything before Play and after the round.</summary>
internal sealed record FairgroundsPlayContext(OperationContext Owner, GameWindow Window, Size Geometry, double AfterPlayMs,
    Func<bool> Ready, nuint InputTag, Func<string>? ReadinessReason = null,
    Func<string, CancellationToken, Task<bool>>? Resume = null);

/// <summary>Framework input ownership and NORMAL-mode pause/resume for every minigame player (previously
/// copied into each card). Owned() is the single ownership predicate; EnsureOwnedAsync pauses on focus
/// loss or user activity, asks the wrapper to resume after its quiet-focus countdown, and counts each
/// resume as a new epoch so the player can reset its trackers. Escape, recovery and a replaced window
/// never resume.</summary>
internal sealed class FairgroundsInputGate(FairgroundsPlayContext context, string stage, int maximumResumes = 20)
{
    private readonly List<object> _pauses = [];
    private double _pausedMs;
    private bool _blocked;

    internal int Epoch { get; private set; }
    internal double PausedMs => _pausedMs;
    internal IReadOnlyList<object> Pauses => _pauses;

    internal bool Owned()
    {
        var owner = context.Owner;
        return owner.Request.WritesGame && !owner.Request.DelegatedInput && owner.Input is { CanDispatch: true } &&
            ReferenceEquals(owner.Input, GameInputLease.Current) && context.Ready();
    }

    internal string Why()
    {
        var input = context.Owner.Input;
        return input is null ? "no-input-owner" : !input.CanDispatch ? "dispatch-disabled" :
            !ReferenceEquals(input, GameInputLease.Current) ? "lease-changed" :
            "scope-not-ready:" + (context.ReadinessReason?.Invoke() ?? "unknown");
    }

    /// <summary>True when input is owned now, possibly after a pause and resume. Call <paramref name="release"/>
    /// first so no player key stays held while paused. On false, <paramref name="reason"/> says why play must stop.</summary>
    internal async Task<(bool Owned, string? Reason)> EnsureOwnedAsync(Action? release, CancellationToken token)
    {
        if (Owned()) return (true, null);
        release?.Invoke();
        var why = Why();
        var started = FrameTimeline.TimestampMs();
        _pauses.Add(new { t = Math.Round(started - context.AfterPlayMs), why });
        if (_blocked || _pauses.Count > maximumResumes || context.Owner.Input?.RecoveryRequired == true ||
            !GameWindows.IsCurrent(context.Window) || context.Resume is not { } resume ||
            !await resume(stage, token).ConfigureAwait(false) || !Owned())
        {
            _blocked = true;
            return (false, "control-interrupted:" + why);
        }
        _pausedMs += FrameTimeline.TimestampMs() - started;
        Epoch++;
        return (true, null);
    }
}

/// <summary>Framework end-of-round detection for every player (previously each card guessed from its own
/// colours, and High Scores art fooled both Skull Riders and Doodle Doug). The shared PLAY! and close X
/// templates on the full frame mean a panel (High Scores, instructions) has replaced the board.
/// Checked at most every <paramref name="intervalMs"/>; two consecutive hits confirm.</summary>
internal sealed class FairgroundsEndProbe(double intervalMs = 500) : IDisposable
{
    private readonly W101FairgroundsPanel? _panel = W101FairgroundsPanel.TryLoadDefault();
    private double _lastCheckMs = double.NegativeInfinity;
    private int _hits;

    internal bool Available => _panel is not null;

    /// <summary>Feed every captured frame; returns true once a panel is confirmed on two checks.</summary>
    internal bool PanelShown(CaptureFrameViews frame, double stamp)
    {
        if (_panel is null || stamp - _lastCheckMs < intervalMs) return _hits >= 2;
        _lastCheckMs = stamp;
        using var whole = frame.Copy(CaptureView.Real);
        var buttons = whole is null ? null : _panel.Read(whole);
        _hits = buttons is { Play: not null, Close: not null } ? _hits + 1 : 0;
        return _hits >= 2;
    }

    public void Dispose() => _panel?.Dispose();
}

/// <summary>A round's result: frames observed, and whether the game reached its own end screen.</summary>
internal sealed record FairgroundsPlayResult(int Frames, bool NaturalResult);

/// <summary>One minigame's play loop, separate from the shared wrapper (sigil, tile, PLAY!,
/// close/continue, Idle). A player only plays the round; it never opens or closes the game.</summary>
internal interface IFairgroundsGamePlayer
{
    W101FairgroundsGame Game { get; }
    Task<FairgroundsPlayResult> PlayAsync(FairgroundsPlayContext context, CancellationToken token);
}

/// <summary>Registered players. A game with no player still runs through the wrapper, which
/// records its board so a player can be built from the frames.</summary>
internal static class W101FairgroundsPlayers
{
    // Pointer games join only once calibrated (reader, replay timing, qualified pointer adapter).
    private static readonly IFairgroundsGamePlayer[] Players =
        [new SkullRidersPlayer(), new DoodleDougPlayer(), .. W101FairgroundsPointerCalibrations.All.Select(c => new PointerGamePlayer(c))];

    private sealed class DoodleDougPlayer : IFairgroundsGamePlayer
    {
        public W101FairgroundsGame Game => W101FairgroundsGame.DoodleDoug;
        public Task<FairgroundsPlayResult> PlayAsync(FairgroundsPlayContext context, CancellationToken token) =>
            W101DoodleDougPlay.RunAsync(context, token);
    }

    internal static IFairgroundsGamePlayer? For(W101FairgroundsGame game) => Players.FirstOrDefault(player => player.Game == game);

    private sealed class SkullRidersPlayer : IFairgroundsGamePlayer
    {
        public W101FairgroundsGame Game => W101FairgroundsGame.SkullRiders;

        public async Task<FairgroundsPlayResult> PlayAsync(FairgroundsPlayContext context, CancellationToken token)
        {
            var result = await W101SkullRidersPlay.RunAsync(context, token).ConfigureAwait(false);
            return new(result.Frames, result.NaturalResult);
        }
    }
}
