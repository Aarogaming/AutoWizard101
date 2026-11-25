using System.Diagnostics;
using System.Globalization;
using System.Runtime.InteropServices;
using System.Text;

namespace ProjectMaelstrom.Utilities;

internal sealed record GameWindow(nint Handle, int ProcessId, long StartedUtcTicks, string ProcessName, string Title)
{
    public override string ToString() => $"{Title} — {ProcessName} (PID {ProcessId})";
}

/// <summary>Read-only window discovery. No input dispatch or process modification.</summary>
internal static class GameWindows
{
    public static IReadOnlyList<GameWindow> List()
    {
        var result = new List<GameWindow>();
        EnumWindows((window, _) =>
        {
            var item = Read(window);
            if (item != null && item.ProcessId != Environment.ProcessId) result.Add(item);
            return true;
        }, 0);
        return result.OrderByDescending(w => w.ProcessName.Contains("Wizard", StringComparison.OrdinalIgnoreCase))
            .ThenBy(w => w.Title).ToList();
    }

    internal static object[] DescribeAll(Func<IReadOnlyList<GameWindow>> list, Func<nint>? readForeground)
    {
        var initialForeground = readForeground?.Invoke() ?? 0;
        var windows = list();
        // A focus change during enumeration makes this snapshot inconclusive.
        nint? foreground = initialForeground != 0 && readForeground?.Invoke() == initialForeground
            ? initialForeground : null;
        return windows.Select(window => Describe(window, foreground)).ToArray();
    }

    internal static object Describe(GameWindow window, nint? foreground = null) => new
    {
        handle = window.Handle.ToInt64(),
        window.ProcessId,
        window.StartedUtcTicks,
        startedUtcTicksText = window.StartedUtcTicks.ToString(CultureInfo.InvariantCulture),
        window.ProcessName,
        window.Title,
        foreground = foreground.HasValue ? foreground.Value == window.Handle : (bool?)null
    };

    public static GameWindow? Read(nint window)
    {
        if (!IsWindowVisible(window) || GetWindowTextLength(window) == 0) return null;
        GetWindowThreadProcessId(window, out var pid);
        try
        {
            using var process = Process.GetProcessById((int)pid);
            var title = new StringBuilder(1024);
            GetWindowText(window, title, title.Capacity);
            return new(window, (int)pid, process.StartTime.ToUniversalTime().Ticks, process.ProcessName, title.ToString());
        }
        catch (Exception ex) when (ex is ArgumentException or InvalidOperationException or System.ComponentModel.Win32Exception) { return null; }
    }

    public static bool SameIdentity(GameWindow expected, GameWindow? current) => current != null &&
        expected.Handle == current.Handle && expected.ProcessId == current.ProcessId && expected.StartedUtcTicks == current.StartedUtcTicks;

    public static bool IsCurrent(GameWindow window) => SameIdentity(window, Read(window.Handle) ?? Read(window.Handle));

    // An unopened run can refresh its HWND, while an active lease stays bound to the HWND it acquired.
    internal static GameWindow? RefreshW101Attachment(nint handle, int processId, long startedUtcTicks,
        Func<nint, GameWindow?> read, Func<IReadOnlyList<GameWindow>> list)
    {
        bool BelongsToProcess(GameWindow? window) => window is { ProcessName: "WizardGraphicalClient" } &&
                                                     window.ProcessId == processId && window.StartedUtcTicks == startedUtcTicks;
        var current = read(handle) ?? read(handle);
        if (BelongsToProcess(current)) return current;
        var candidates = list().Where(BelongsToProcess).Take(2).ToArray();
        return candidates.Length == 1 && SameIdentity(candidates[0], read(candidates[0].Handle)) ? candidates[0] : null;
    }
    public static bool Visible(GameWindow window) => IsWindowVisible(window.Handle);
    public static bool Minimized(GameWindow window) => IsIconic(window.Handle);
    internal static uint? ReadLayoutStyle(GameWindow window)
    {
        const int StyleIndex = -16;
        const uint LayoutStyleMask = 0x00C00000u | 0x00040000u | 0x80000000u | 0x01000000u;
        var style = GetWindowLong(window.Handle, StyleIndex);
        return style != 0 ? style & LayoutStyleMask : null;
    }
    internal static WindowPlacement? ReadPlacement(GameWindow window)
    {
        var placement = new WindowPlacement { Length = (uint)Marshal.SizeOf<WindowPlacement>() };
        return window.ProcessName == "WizardGraphicalClient" && IsCurrent(window) &&
            GetWindowPlacement(window.Handle, ref placement) && placement.ShowCommand is 1 or 3 &&
            placement.NormalRight > placement.NormalLeft && placement.NormalBottom > placement.NormalTop ? placement : null;
    }
    internal static bool RequestRestorePlacement(GameWindow window, WindowPlacement placement)
    {
        const uint AsyncWindowPlacement = 4;
        if (ReadPlacement(window) is not { } current || WinAPI.GetForegroundWindow() != window.Handle) return false;
        if (current.ShowCommand == placement.ShowCommand && current.NormalLeft == placement.NormalLeft &&
            current.NormalTop == placement.NormalTop && current.NormalRight == placement.NormalRight &&
            current.NormalBottom == placement.NormalBottom) return true;
        placement.Flags = AsyncWindowPlacement;
        return SetWindowPlacement(window.Handle, ref placement);
    }

    internal static string RequestAttachedForeground(GameWindow window) =>
        RequestAttachedForeground(window, IsCurrent, WinAPI.GetForegroundWindow, handle => WinAPI.SetForegroundWindow(handle));

    internal static string RequestAttachedForeground(GameWindow window, Func<GameWindow, bool> current,
        Func<nint> foreground, Func<nint, bool> request)
    {
        if (window.Handle == 0 || window.ProcessName != "WizardGraphicalClient" || !current(window))
            return "target-changed";
        if (foreground() == window.Handle) return "foreground-verified";
        var accepted = request(window.Handle);
        if (!current(window)) return "target-changed";
        if (foreground() == window.Handle) return "foreground-verified";
        return accepted ? "foreground-requested" : "foreground-refused";
    }
    public static Size ClientSize(GameWindow window)
    {
        if (!IsCurrent(window) || !GetClientRect(window.Handle, out var rect)) throw new InvalidOperationException("The selected game window is no longer available.");
        return new Size(rect.Right - rect.Left, rect.Bottom - rect.Top);
    }

    private delegate bool EnumWindowCallback(nint window, nint parameter);
    [DllImport("user32.dll")] private static extern bool EnumWindows(EnumWindowCallback callback, nint parameter);
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(nint window);
    [DllImport("user32.dll")] private static extern bool IsIconic(nint window);
    [DllImport("user32.dll", EntryPoint = "GetWindowLongW")] private static extern uint GetWindowLong(nint window, int index);
    [DllImport("user32.dll")] private static extern bool GetWindowPlacement(nint window, ref WindowPlacement placement);
    [DllImport("user32.dll")] private static extern bool SetWindowPlacement(nint window, ref WindowPlacement placement);
    [StructLayout(LayoutKind.Sequential)]
    internal struct WindowPlacement
    {
        internal uint Length, Flags, ShowCommand;
        internal int MinX, MinY, MaxX, MaxY;
        internal int NormalLeft, NormalTop, NormalRight, NormalBottom;
    }
    [StructLayout(LayoutKind.Sequential)] private struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] private static extern bool GetClientRect(nint window, out Rect rect);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int GetWindowText(nint window, StringBuilder text, int count);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int GetWindowTextLength(nint window);
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(nint window, out uint processId);
}
