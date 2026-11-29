using System.ComponentModel;
using System.Runtime.InteropServices;

namespace ProjectMaelstrom.Utilities;

internal sealed record PetDanceMenuReceipt(bool Accepted, bool InputReleased, string Reason, bool InputAttempted = false);

/// <summary>Small UI-only postgame dispatcher. It never activates a window, navigates
/// arbitrary coordinates, sends purchase/feeding actions or obtains input ownership.</summary>
internal sealed class PetDanceMenuInput(nuint tag)
{
    internal static Point? MapPoint(Rectangle capture, Rectangle client, Size image, RectangleF button)
    {
        if (capture.Size != image || !capture.Contains(client) || !PetDancePostGameClassifier.ValidBounds(button, image)) return null;
        var point = new Point(capture.X + (int)(button.X + button.Width / 2), capture.Y + (int)(button.Y + button.Height / 2));
        return client.Contains(point) ? point : null;
    }

    /// <summary>Optional continuing must retain current target, geometry, input
    /// owner and takeover checks throughout the admitted click. If omitted, ready
    /// remains the guard for every phase. Each later action needs fresh admission.</summary>
    public async Task<PetDanceMenuReceipt> DispatchAsync(PetDancePostGamePlan plan, GameWindow target, Size image,
        Func<bool> ready, CancellationToken token, Func<bool>? continuing = null)
    {
        var owner = GameInputLease.Current;
        bool Owned() => owner is { CanDispatch: true } && ReferenceEquals(owner, GameInputLease.Current) && GameWindows.IsCurrent(target);
        bool Ready() => Owned() && W101ControlScope.TargetHasFocus(target) && ready();
        bool Continuing() => Owned() && W101ControlScope.TargetHasFocus(target) && (continuing ?? ready)();
        if (!plan.IsProposal || !Ready() || DesktopActivityMonitor.AnyKeyHeld()) return new(false, true, "input-not-ready");
        if (plan.Action is not (PetDanceLifecycleAction.Next or PetDanceLifecycleAction.FinishWithoutSnack or
            PetDanceLifecycleAction.OpenMenu or PetDanceLifecycleAction.SelectIdle or PetDanceLifecycleAction.QuitToCharacterSelection or PetDanceLifecycleAction.SelectWizardCandidate or PetDanceLifecycleAction.EnterSelectedWizard or PetDanceLifecycleAction.ExitWorldGate or PetDanceLifecycleAction.TravelWorldGate or PetDanceLifecycleAction.SelectWorldGate or
            PetDanceLifecycleAction.InteractX or PetDanceLifecycleAction.ChooseLevel or PetDanceLifecycleAction.Play or
            PetDanceLifecycleAction.CloseFairgroundsSelector or PetDanceLifecycleAction.ConjurationFlip or PetDanceLifecycleAction.SorceryResume or PetDanceLifecycleAction.SorcerySwap or PetDanceLifecycleAction.InspectAdvancedStats or PetDanceLifecycleAction.InspectCloseBook)) return new(false, true, "action-not-allowed");
        if (plan.Action is (PetDanceLifecycleAction.InspectAdvancedStats or PetDanceLifecycleAction.InspectCloseBook) && owner?.Owner != W101InspectCurrentWizard.Id)
            return new(false, true, "action-not-allowed-for-owner");
        if (plan.Action is (PetDanceLifecycleAction.CloseFairgroundsSelector or PetDanceLifecycleAction.ConjurationFlip or PetDanceLifecycleAction.SorceryResume or PetDanceLifecycleAction.SorcerySwap) &&
            owner?.Owner != W101FairgroundsVisit.Id)
            return new(false, true, "action-not-allowed-for-owner");
        token.ThrowIfCancellationRequested();
        var keyboard = plan.Action is PetDanceLifecycleAction.OpenMenu or PetDanceLifecycleAction.InteractX or PetDanceLifecycleAction.SorceryResume;
        Action? move = null, clearLevelHover = null;
        if (!keyboard)
        {
            if (plan.ActionBounds is not { } bounds || !TryGetBounds(target, out var outer, out var client))
                return new(false, true, "geometry-unavailable");
            var point = MapPoint(outer, client, image, bounds);
            if (point == null) return new(false, true, "geometry-changed");
            move = MoveTo(point.Value);
            if (move is null || !Ready()) return new(false, true, "input-not-ready");
            if (plan.Action is PetDanceLifecycleAction.ChooseLevel or PetDanceLifecycleAction.ConjurationFlip)
            {
                // Park in the client margin so the next capture can distinguish selection from hover.
                var parked = new Point(client.Left + Math.Min(16, client.Width / 2), client.Top + Math.Min(16, client.Height / 2));
                var inCapture = new Point(parked.X - outer.Left, parked.Y - outer.Top);
                clearLevelHover = bounds.Contains(inCapture) ? null : MoveTo(parked);
                if (clearLevelHover is null) return new(false, true, "level-hover-clear-point-unavailable");
            }
        }
        ushort scan = plan.Action switch
        {
            PetDanceLifecycleAction.InteractX => 0x2D,
            PetDanceLifecycleAction.SorceryResume => 0x19,
            _ => 0x01
        };
        var down = keyboard ? Key(scan, false) : Mouse(false);
        var up = keyboard ? Key(scan, true) : Mouse(true);
        return await DispatchSequenceAsync(move, () => Send(down), () => Send(up), Ready, Continuing,
            keyboard ? 40 : 80, Task.Delay, token,
            () => owner!.RequireRecovery("Postgame input release could not be confirmed."), clearLevelHover).ConfigureAwait(false);
    }

    internal Task<PetDanceMenuReceipt> DragPotionMotionAsync(GameWindow target, Size geometry, PointF start, PointF end,
        Func<bool> ready, Func<bool> continuing, CancellationToken token)
    {
        var owner = GameInputLease.Current;
        bool Owned() => owner is { CanDispatch: true, Owner: W101FairgroundsVisit.Id } &&
            ReferenceEquals(owner, GameInputLease.Current) && GameWindows.IsCurrent(target);
        bool Focused() => Owned() && W101ControlScope.TargetHasFocus(target);
        if (!Focused() || !ready() || DesktopActivityMonitor.AnyKeyHeld())
            return Task.FromResult(new PetDanceMenuReceipt(false, true, "drag-not-ready"));
        if (!TryGetBounds(target, out var outer, out var client))
            return Task.FromResult(new PetDanceMenuReceipt(false, true, "drag-geometry-unavailable"));
        Point? Map(PointF point) => MapPoint(outer, client, geometry, new RectangleF(point.X - .5f, point.Y - .5f, 1, 1));
        if (Map(start) is not { } from || Map(end) is not { } to ||
            (from.X == to.X) == (from.Y == to.Y) || Math.Abs(from.X - to.X) > geometry.Width * .45f ||
            Math.Abs(from.Y - to.Y) > geometry.Height * .6f || MoveTo(from) is not { } position)
            return Task.FromResult(new PetDanceMenuReceipt(false, true, "drag-outside-qualified-axis"));
        var path = new List<Action>();
        const int steps = 6;
        for (int i = 1; i <= steps; i++)
        {
            var point = new Point(from.X + (to.X - from.X) * i / steps, from.Y + (to.Y - from.Y) * i / steps);
            if (MoveTo(point) is not { } move)
                return Task.FromResult(new PetDanceMenuReceipt(false, true, "drag-display-geometry-changed"));
            path.Add(move);
        }
        return DispatchSequenceAsync(position, () => Send(Mouse(false)), () => Send(Mouse(true)),
            () => Focused() && ready(), () => Focused() && continuing(), 40, Task.Delay, token,
            () => owner!.RequireRecovery("Potion Motion mouse release could not be confirmed."), heldMoves: path);
    }

    internal Task<PetDanceMenuReceipt> ClickBattleControlAsync(GameWindow target, Size geometry, Point point,
        bool discard, Func<bool> ready, CancellationToken token)
    {
        var owner = GameInputLease.Current;
        if (owner is not { CanDispatch: true } || !W101CombatInput.AllowsForegroundClick(owner.Owner, discard) ||
            !TryGetBounds(target, out _, out var client) || client.Size != geometry ||
            !new Rectangle(Point.Empty, geometry).Contains(point) ||
            MoveTo(new Point(client.Left + point.X, client.Top + point.Y)) is not { } move ||
            MoveTo(new Point(client.Left + 16, client.Top + 16)) is not { } park)
            return Task.FromResult(new PetDanceMenuReceipt(false, true, "battle-click-geometry-unverified"));

        bool Current() => owner.CanDispatch && ReferenceEquals(owner, GameInputLease.Current) &&
            W101ControlScope.TargetHasFocus(target) && ready() &&
            TryGetBounds(target, out _, out var current) && current == client;
        return DispatchSequenceAsync(move, () => Send(Mouse(false, discard)), () => Send(Mouse(true, discard)), Current, Current,
            40, Task.Delay, token, () => owner.RequireRecovery("Battle mouse release was not confirmed."), afterRelease: park);
    }

    private static bool TryGetBounds(GameWindow target, out Rectangle capture, out Rectangle client)
    {
        capture = client = Rectangle.Empty;
        var origin = new NativePoint();
        if (DwmGetWindowAttribute(target.Handle, 9, out var outer, Marshal.SizeOf<Rect>()) != 0 ||
            !GetClientRect(target.Handle, out var local) || !ClientToScreen(target.Handle, ref origin)) return false;
        capture = outer.Rectangle;
        client = new(origin.X, origin.Y, local.Right, local.Bottom);
        return true;
    }

    private Action? MoveTo(Point position)
    {
        var width = GetSystemMetrics(78);
        var height = GetSystemMetrics(79);
        if (width <= 1 || height <= 1) return null;
        var x = (int)Math.Round((position.X - GetSystemMetrics(76)) * 65535d / (width - 1));
        var y = (int)Math.Round((position.Y - GetSystemMetrics(77)) * 65535d / (height - 1));
        return x is < 0 or > 65535 || y is < 0 or > 65535 ? null :
            () => Send(new() { Type = 0, Data = new() { Mouse = new() { X = x, Y = y, Flags = 0xC001, Extra = tag } } });
    }

    /// <summary>The cursor settles for 80 ms before mouse down, then holds 80 ms.
    /// The initial ready check admits this one bounded click; the continuing
    /// callback must check target/geometry/ownership/takeover throughout settling
    /// and holding, without reinterpreting natural evidence aging. The public
    /// dispatcher defaults continuing to ready for existing callers. This grants
    /// no freshness extension to any subsequent action.
    /// Release is mandatory even if delivery throws or cancellation intervenes.</summary>
    internal static async Task<PetDanceMenuReceipt> DispatchSequenceAsync(Action? move, Action down, Action up,
        Func<bool> ready, Func<bool> continuing, int holdMs, Func<int, CancellationToken, Task> delay,
        CancellationToken token, Action requireRecovery, Action? afterRelease = null, IReadOnlyList<Action>? heldMoves = null)
    {
        var requestedAt = FrameTimeline.TimestampMs();
        double? pressedAt = null;
        var attempted = false;
        var accepted = false; var released = true; var reason = "dispatched";
        async Task<bool> Wait(int milliseconds)
        {
            for (var elapsed = 0; elapsed < milliseconds; elapsed += 10)
            {
                if (token.IsCancellationRequested || !continuing()) return false;
                await delay(Math.Min(10, milliseconds - elapsed), token).ConfigureAwait(false);
            }
            return !token.IsCancellationRequested && continuing();
        }
        try
        {
            if (holdMs is not (40 or 80) || token.IsCancellationRequested || !ready()) return new(false, true, "input-not-ready");
            if (move is not null)
            {
                move();
                if (!await Wait(80).ConfigureAwait(false)) return new(false, true, "input-not-ready");
            }
            if (token.IsCancellationRequested || !(move is null ? ready() : continuing())) return new(false, true, "input-not-ready");
            attempted = true; down();
            pressedAt = FrameTimeline.TimestampMs();
            OperationPerformance.Observe(OperationTimingStage.InputRequestToPress, requestedAt, pressedAt.Value);
            bool moved = true;
            if (heldMoves is not null)
                foreach (var step in heldMoves)
                {
                    moved = await Wait(20).ConfigureAwait(false);
                    if (!moved) break;
                    step();
                }
            accepted = moved && await Wait(holdMs).ConfigureAwait(false);
            if (!accepted) reason = token.IsCancellationRequested ? "cancelled" : "input-not-ready";
        }
        catch (OperationCanceledException) { reason = "cancelled"; }
        catch (Exception error) { reason = error.Message; }
        finally
        {
            if (attempted)
            {
                try { up(); }
                catch
                {
                    try { up(); }
                    catch
                    {
                        released = false;
                        try { requireRecovery(); }
                        catch (Exception error) { reason += "; recovery notice could not be saved: " + error.Message; }
                    }
                }
                if (released && pressedAt is { } pressed)
                    OperationPerformance.Observe(OperationTimingStage.InputPressToRelease, pressed, FrameTimeline.TimestampMs());
            }
        }
        if (accepted && released && afterRelease is not null)
        {
            if (token.IsCancellationRequested || !continuing()) return new(false, true, "input-not-ready-after-release", attempted);
            try { afterRelease(); }
            catch (Exception error) { return new(false, true, error.Message, attempted); }
        }
        return new(accepted, released, reason, attempted);
    }

    private Input Key(ushort scan, bool release) => new() { Type = 1, Data = new() { Keyboard = new() { Scan = scan, Flags = 8u | (release ? 2u : 0u), Extra = tag } } };
    private Input Mouse(bool release, bool right = false)
    {
        var flags = right
            ? (release ? WinAPI.MOUSEEVENTF_RIGHTUP : WinAPI.MOUSEEVENTF_RIGHTDOWN)
            : (release ? WinAPI.MOUSEEVENTF_LEFTUP : WinAPI.MOUSEEVENTF_LEFTDOWN);
        return new() { Type = 0, Data = new() { Mouse = new() { Flags = flags, Extra = tag } } };
    }
    private static void Send(Input input)
    {
        if (SendInput(1, [input], Marshal.SizeOf<Input>()) != 1) throw new Win32Exception(Marshal.GetLastWin32Error(), "Windows rejected the menu input.");
    }
    [StructLayout(LayoutKind.Sequential)] private struct NativePoint { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] private struct Rect
    {
        public int Left, Top, Right, Bottom;
        public readonly Rectangle Rectangle => Rectangle.FromLTRB(Left, Top, Right, Bottom);
    }
    [StructLayout(LayoutKind.Sequential)] private struct Input { public uint Type; public InputData Data; }
    [StructLayout(LayoutKind.Explicit)] private struct InputData { [FieldOffset(0)] public KeyboardInput Keyboard; [FieldOffset(0)] public MouseInput Mouse; }
    [StructLayout(LayoutKind.Sequential)] private struct KeyboardInput { public ushort VirtualKey, Scan; public uint Flags, Time; public nuint Extra; }
    [StructLayout(LayoutKind.Sequential)] private struct MouseInput { public int X, Y; public uint Data, Flags, Time; public nuint Extra; }
    [DllImport("user32.dll")] private static extern bool GetClientRect(nint window, out Rect rectangle);
    [DllImport("user32.dll")] private static extern bool ClientToScreen(nint window, ref NativePoint point);
    [DllImport("user32.dll")] private static extern int GetSystemMetrics(int index);
    [DllImport("dwmapi.dll")] private static extern int DwmGetWindowAttribute(nint window, int attribute, out Rect value, int size);
    [DllImport("user32.dll", SetLastError = true)] private static extern uint SendInput(uint count, Input[] inputs, int size);
}
