using System.Runtime.InteropServices;
using System.Text;

namespace ProjectMaelstrom.Vision;

internal sealed record DesktopControlBox(
    nint Handle,
    string Text,
    string ClassName,
    Rectangle ScreenBounds,
    Rectangle ClientBounds,
    bool Visible,
    bool Enabled);

/// <summary>
/// Fast, zero-dependency Tier 1 Win32 desktop control inspector (<c>&lt; 1 ms</c>) for standard
/// desktop windows (launchers, dialogs, editors), returning exact control bounds without OCR.
/// Rendered game canvases that expose no child HWNDs fall back to <see cref="MaelstromVisionEngine"/>.
/// </summary>
internal static partial class DesktopUiAutomation
{
    private delegate bool EnumWindowsProc(nint hWnd, nint lParam);

    [StructLayout(LayoutKind.Sequential)]
    private struct Rect { public int Left, Top, Right, Bottom; }

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool EnumChildWindows(nint hWndParent, EnumWindowsProc lpEnumFunc, nint lParam);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetWindowTextW(nint hWnd, StringBuilder lpString, int nMaxCount);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetClassNameW(nint hWnd, StringBuilder lpClassName, int nMaxCount);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool GetWindowRect(nint hWnd, out Rect lpRect);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool IsWindowVisible(nint hWnd);

    [LibraryImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static partial bool IsWindowEnabled(nint hWnd);

    internal static IReadOnlyList<DesktopControlBox> InspectChildControls(nint parentHwnd, int maxControls = 128)
    {
        if (parentHwnd == 0 || !GetWindowRect(parentHwnd, out var parentRect))
            return Array.Empty<DesktopControlBox>();

        var controls = new List<DesktopControlBox>();
        var textBuf = new StringBuilder(256);
        var classBuf = new StringBuilder(128);

        EnumChildWindows(parentHwnd, (child, _) =>
        {
            if (controls.Count >= maxControls) return false;
            if (!IsWindowVisible(child) || !GetWindowRect(child, out var r)) return true;

            textBuf.Clear();
            _ = GetWindowTextW(child, textBuf, textBuf.Capacity);
            classBuf.Clear();
            _ = GetClassNameW(child, classBuf, classBuf.Capacity);

            var screenBounds = Rectangle.FromLTRB(r.Left, r.Top, r.Right, r.Bottom);
            var clientBounds = Rectangle.FromLTRB(
                r.Left - parentRect.Left,
                r.Top - parentRect.Top,
                r.Right - parentRect.Left,
                r.Bottom - parentRect.Top);

            controls.Add(new DesktopControlBox(
                Handle: child,
                Text: textBuf.ToString(),
                ClassName: classBuf.ToString(),
                ScreenBounds: screenBounds,
                ClientBounds: clientBounds,
                Visible: true,
                Enabled: IsWindowEnabled(child)));
            return true;
        }, 0);

        return controls;
    }

    internal static DesktopControlBox? FindControlByText(nint parentHwnd, string labelText)
    {
        if (parentHwnd == 0 || string.IsNullOrWhiteSpace(labelText)) return null;
        return InspectChildControls(parentHwnd).FirstOrDefault(c =>
            string.Equals(c.Text.Trim(), labelText.Trim(), StringComparison.OrdinalIgnoreCase) ||
            c.Text.Contains(labelText, StringComparison.OrdinalIgnoreCase));
    }
}
