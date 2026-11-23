namespace ProjectMaelstrom.Utilities;

/// <summary>One addressed left-click on the HUD potion-flask control, under the
/// existing scheduler lease. Mirrors W101CombatInput's transport exactly (same
/// addressed WM_LBUTTONDOWN/UP messages, no desktop cursor movement, no focus
/// change); unlike combat there is only ever one possible action here, so no
/// proposal/role whitelist is needed. Accepted means the addressed message
/// returned, not that a flask was actually consumed -- live qualification is
/// required before this is trusted to do anything in the real client.</summary>
internal sealed class W101PotionsInput
{
    private readonly WizwalkerTarget _target;
    private readonly Size _clientSize;
    private readonly W101CombatInputRuntime _runtime;
    private int _busy;

    internal W101PotionsInput(WizwalkerTarget target, Size clientSize, W101CombatInputRuntime runtime)
    {
        ArgumentNullException.ThrowIfNull(target);
        ArgumentNullException.ThrowIfNull(runtime);
        if (target.Handle <= 0 || target.ProcessId <= 0 || target.StartedUtcTicks <= 0 ||
            target.ProcessName != "WizardGraphicalClient" || clientSize.Width <= 0 || clientSize.Height <= 0)
            throw new InvalidDataException("Bind the potions click to an exact W101 target and admitted client geometry.");
        _target = target; _clientSize = clientSize; _runtime = runtime;
    }

    internal static W101PotionsInput ForAddressedWindow(WizwalkerTarget target, Size clientSize, Func<double> clock) =>
        new(target, clientSize, new(t => t.IsCurrent(), t => GameWindows.ClientSize(t.Window),
            (t, point, release) => Send(t, clientSize, point, release), clock, Task.Delay));

    internal async Task<RoutineReceipt> ClickAsync(RectangleF normalizedBounds, OperationContext context, Func<bool> ready, CancellationToken token)
    {
        if (Interlocked.CompareExchange(ref _busy, 1, 0) != 0) return Receipt(false, true);
        try { return await ClickCoreAsync(normalizedBounds, context, ready, token).ConfigureAwait(false); }
        finally { Volatile.Write(ref _busy, 0); }
    }

    private async Task<RoutineReceipt> ClickCoreAsync(RectangleF normalizedBounds, OperationContext context, Func<bool> ready, CancellationToken token)
    {
        bool Owned() => !token.IsCancellationRequested && context.Request.WritesGame && !context.Request.DelegatedInput &&
            context.Request.Target == W101QuestStep.TargetBinding(_target) && context.Input is { CanDispatch: true } &&
            ReferenceEquals(context.Input, GameInputLease.Current);
        bool Ready() => Owned() && ready() && _runtime.IsCurrent(_target) &&
            _runtime.ClientSize(_target) == _clientSize && double.IsFinite(_runtime.Clock());

        if (!W101CombatInput.TryMapCenter(normalizedBounds, _clientSize, out var point))
            return Receipt(false, true);
        bool accepted = false, released = true, attempted = false;
        try
        {
            if (!Ready()) return Receipt(false, true);
            if (!Ready()) return Receipt(false, true); // recheck immediately before the only press
            attempted = true; released = false;
            accepted = _runtime.Send(_target, point, false);
            if (accepted) await _runtime.Delay(40, token).ConfigureAwait(false);
            accepted &= Ready();
        }
        catch (Exception) { accepted = false; }
        finally
        {
            if (attempted)
            {
                try { released = _runtime.IsCurrent(_target) && _runtime.Send(_target, point, true); }
                catch (Exception) { released = false; }
                if (!released) context.Input!.RequireRecovery("Potion click release was not confirmed for the original target.");
            }
        }
        return Receipt(accepted && released, released);
    }

    private RoutineReceipt Receipt(bool accepted, bool released) => new("potions.click", "deck.w101.potions", _runtime.Clock(), accepted, released);

    private static bool Send(WizwalkerTarget target, Size admittedSize, Point point, bool release)
    {
        if (!W101ControlScope.CanSendAddressedInput(target, release)) return false;
        if (!release && GameWindows.ClientSize(target.Window) != admittedSize) return false;
        return SendMessageTimeoutW((nint)target.Handle, release ? 0x202u : 0x201u, release ? 0u : 1u,
            W101CombatInput.PackClientPoint(point), 0x23, 200, out _) != 0;
    }

    [System.Runtime.InteropServices.DllImport("user32.dll", SetLastError = true)]
    private static extern nint SendMessageTimeoutW(nint window, uint message, nuint wParam, nint lParam,
        uint flags, uint timeout, out nuint result);
}
