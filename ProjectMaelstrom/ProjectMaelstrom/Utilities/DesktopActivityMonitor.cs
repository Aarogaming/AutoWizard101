using System.ComponentModel;
using System.Runtime.InteropServices;

namespace ProjectMaelstrom.Utilities;

/// <summary>Counts activity only; never stores key identities, text, or pointer positions.</summary>
internal sealed class DesktopActivityMonitor : IDisposable
{
    private readonly nuint _ownTag;
    private readonly bool _keyboardOnly;
    private readonly nint _activityTarget;
    private readonly HookProc _keyboard, _mouse;
    private nint _keyboardHook, _mouseHook;
    private long _revision;
    private double _lastActivity = FrameTimeline.TimestampMs();
    private double _lastOperatorContact = double.MinValue;
    private bool _switchTabDown;
    public long Revision => Interlocked.Read(ref _revision);
    public double LastActivityMs => Volatile.Read(ref _lastActivity);
    internal double LastOperatorContactMs => Volatile.Read(ref _lastOperatorContact);
    public bool EscapeRequested { get; private set; }
    public bool Installed => _keyboardHook != 0 && _mouseHook != 0;

    private DesktopActivityMonitor(nuint ownTag, bool keyboardOnly, nint activityTarget) { _activityTarget = activityTarget; _keyboardOnly = keyboardOnly; _ownTag = ownTag; _keyboard = Keyboard; _mouse = Mouse; }

    // Install/remove on the form's message-loop thread. Remote/injected input counts
    // as takeover unless both its injection flag and this run's private tag match.
    public static DesktopActivityMonitor Install(nuint ownTag, bool keyboardOnly = false, nint activityTarget = 0)
    {
        if (ownTag == 0) throw new ArgumentOutOfRangeException(nameof(ownTag));
        var monitor = new DesktopActivityMonitor(ownTag, keyboardOnly, activityTarget);
        try
        {
            monitor._keyboardHook = SetWindowsHookEx(13, monitor._keyboard, GetModuleHandle(null), 0);
            monitor._mouseHook = SetWindowsHookEx(14, monitor._mouse, GetModuleHandle(null), 0);
            if (!monitor.Installed) throw new Win32Exception(Marshal.GetLastWin32Error(), "Desktop activity detection is unavailable; home movement was not started.");
            return monitor;
        }
        catch { monitor.Dispose(); throw; }
    }

    internal static bool IsTakeover(bool injected, nuint extraInfo, nuint ownTag) => !injected || ownTag == 0 || extraInfo != ownTag;

    private void Activity() { Volatile.Write(ref _lastActivity, FrameTimeline.TimestampMs()); Interlocked.Increment(ref _revision); }
    private nint Keyboard(int code, nint message, nint data)
    {
        if (code >= 0 && (int)message is 0x100 or 0x101 or 0x104 or 0x105)
        {
            var value = Marshal.PtrToStructure<KeyboardData>(data);
            if (_activityTarget != 0 && IsOperatorContact(true, (int)message) &&
                IsTakeover((value.Flags & 0x10) != 0, value.ExtraInfo, _ownTag))
                Volatile.Write(ref _lastOperatorContact, FrameTimeline.TimestampMs());
            var windowSwitch = _activityTarget != 0 && WindowSwitchEvent(value.VirtualKey, value.Flags, ref _switchTabDown);
            if (!windowSwitch && TargetActivityAllowed(_activityTarget, GetForegroundWindow()) &&
                IsTakeover((value.Flags & 0x10) != 0, value.ExtraInfo, _ownTag))
            {
                if (value.VirtualKey == 0x1B) EscapeRequested = true;
                Activity();
            }
        }
        return CallNextHookEx(_keyboardHook, code, message, data);
    }
    private nint Mouse(int code, nint message, nint data)
    {
        if (code >= 0)
        {
            var value = Marshal.PtrToStructure<MouseData>(data);
            if (_activityTarget != 0 && IsOperatorContact(false, (int)message) &&
                IsTakeover((value.Flags & 1) != 0, value.ExtraInfo, _ownTag))
                Volatile.Write(ref _lastOperatorContact, FrameTimeline.TimestampMs());
            if (TargetActivityAllowed(_activityTarget, GetForegroundWindow()) && CountsActivity(false, _keyboardOnly) && IsTakeover((value.Flags & 1) != 0, value.ExtraInfo, _ownTag)) Activity();
        }
        return CallNextHookEx(_mouseHook, code, message, data);
    }
    internal static bool TargetActivityAllowed(nint target, nint foreground) => target == 0 || target == foreground;
    // The shell chord starts before Windows changes foreground. Keep the Tab
    // release paired with its switch press even if the Alt key was released first.
    internal static bool WindowSwitchEvent(uint key, uint flags, ref bool switchTabDown)
    {
        if (key is 0x12 or 0xA4 or 0xA5) return true;
        if (key != 0x09) return false;
        if ((flags & 0x80) == 0)
        {
            switchTabDown = (flags & 0x20) != 0;
            return switchTabDown;
        }
        var paired = switchTabDown;
        switchTabDown = false;
        return paired || (flags & 0x20) != 0;
    }
    internal static bool WindowSwitchModifierHeld() => (GetAsyncKeyState(0x12) & 0x8000) != 0;
    internal static bool CountsActivity(bool keyboard, bool keyboardOnly) => keyboard || !keyboardOnly;
    internal static bool IsOperatorContact(bool keyboard, int message) => keyboard
        ? message is 0x100 or 0x104
        : message is 0x201 or 0x204 or 0x207 or 0x20B or 0x20A or 0x20E;
    internal static bool IncludesHeldKey(int key, bool keyboardOnly) => !keyboardOnly || key is not (1 or 2 or 4 or 5 or 6);
    internal static bool AnyKeyHeld(bool keyboardOnly = false) => Enumerable.Range(1, 254).Any(key => IncludesHeldKey(key, keyboardOnly) && (GetAsyncKeyState(key) & 0x8000) != 0);
    public void Dispose()
    {
        if (_keyboardHook != 0) { UnhookWindowsHookEx(_keyboardHook); _keyboardHook = 0; }
        if (_mouseHook != 0) { UnhookWindowsHookEx(_mouseHook); _mouseHook = 0; }
    }
    private delegate nint HookProc(int code, nint message, nint data);
    [StructLayout(LayoutKind.Sequential)] private struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] private struct KeyboardData { public uint VirtualKey, ScanCode, Flags, Time; public nuint ExtraInfo; }
    [StructLayout(LayoutKind.Sequential)] private struct MouseData { public Point Point; public uint MouseDataValue, Flags, Time; public nuint ExtraInfo; }
    [DllImport("user32.dll", SetLastError = true)] private static extern nint SetWindowsHookEx(int id, HookProc callback, nint module, uint thread);
    [DllImport("user32.dll")] private static extern bool UnhookWindowsHookEx(nint hook);
    [DllImport("user32.dll")] private static extern nint CallNextHookEx(nint hook, int code, nint message, nint data);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] private static extern nint GetModuleHandle(string? name);
    [DllImport("user32.dll")] private static extern nint GetForegroundWindow();
    [DllImport("user32.dll")] private static extern short GetAsyncKeyState(int key);
}
