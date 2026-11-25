namespace ProjectMaelstrom.Utilities;

/// <summary>
/// IGameActionProvider for the registered W101 build. Dispatches bounded key actions
/// (W/A/D/S steering pulses) and clicks through DesktopInputActuator, gated on the
/// single-owner GameInputLease + verified identity (CanDispatch). Receipts report what
/// was sent; outcomes are verified by routines/receipts, never invented here.
/// </summary>
internal sealed class W101ActionProvider : IGameActionProvider
{
    private const int PulseMaxMs = 300; // DesktopInputActuator caps turn pulses at 300 ms.
    private readonly DesktopInputActuator _actuator;
    private readonly GameTargetIdentity _identity;

    internal W101ActionProvider(GameTargetIdentity identity, DesktopInputActuator actuator)
    {
        _actuator = actuator;
        _identity = identity;
    }

    public bool CanDispatch => GameInputLease.Current is { CanDispatch: true } && GameWindows.IsCurrent(IdentityWindow());

    public async Task<ActionReceipt> DispatchKeyAsync(OperationContext context, string key, int holdMs, CancellationToken cancellation)
    {
        var pulseMs = Math.Clamp(Math.Max(1, holdMs), 1, PulseMaxMs);
        var p = (uint)pulseMs;
        var cmd = key.Trim().ToUpperInvariant() switch
        {
            "W" => new SteeringCommandSummary(ForwardPulseMs: p, TurnLeftPulseMs: 0, TurnRightPulseMs: 0, ReversePulseMs: 0, Curvature: 0, AngleErrorRad: 0, IsArrived: false),
            "A" => new SteeringCommandSummary(0, p, 0, 0, 0, 0, false),
            "D" => new SteeringCommandSummary(0, 0, p, 0, 0, 0, false),
            _ => new SteeringCommandSummary(0, 0, 0, p, 0, 0, false),
        };
        var receipt = await _actuator.DispatchSteeringAsync(cmd, context, _identity.ImageSha256, () => CanDispatch, cancellation).ConfigureAwait(false);
        return new ActionReceipt(key, (int)(DateTime.UtcNow.Ticks / 10000), "w101.desktop-input", receipt.Accepted);
    }

    public async Task<ActionReceipt> DispatchClickAsync(OperationContext context, int x, int y, CancellationToken cancellation)
    {
        var plan = new KinematicPlanSummary(PointCount: 1, TotalDurationMs: 100, DwellMs: 0, TargetX: x, TargetY: y);
        var receipt = await _actuator.DispatchKinematicClickAsync(plan, context, _identity.ImageSha256, () => CanDispatch, cancellation).ConfigureAwait(false);
        return new ActionReceipt("click", (int)(DateTime.UtcNow.Ticks / 10000), "w101.desktop-input", receipt.Accepted);
    }

    private GameWindow IdentityWindow() => new((nint)_identity.Handle, _identity.ProcessId, _identity.StartedUtcTicks, _identity.ProcessName, "Wizard101");
}
