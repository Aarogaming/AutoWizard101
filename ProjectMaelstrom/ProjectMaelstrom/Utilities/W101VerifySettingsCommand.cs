using System.Runtime.InteropServices;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// The outbound half of "--verify-settings": read the live Wizard101 window's actual
/// client area (via the existing <see cref="GameWindows.ClientSize"/>) and its actual DPI,
/// then run the internal check (<see cref="W101ClientSettings"/>) against what the real
/// window reports. The internal check alone only ever validates a layout someone hands it;
/// this is what actually asks the running window what size and scale it is.
/// </summary>
internal static class W101VerifySettingsCommand
{
    [DllImport("user32.dll")] private static extern uint GetDpiForWindow(nint window);

    internal static ClientSettingsResult RunOutbound(GameWindow window)
    {
        if (!GameWindows.IsCurrent(window))
            throw new InvalidOperationException("The selected game window is no longer available.");
        var size = GameWindows.ClientSize(window);
        var dpi = GetDpiForWindow(window.Handle);
        var minimized = size.Width == 0 && size.Height == 0;
        var layout = new ClientWindowLayout(dpi, size.Width, size.Height, Minimized: minimized, Maximized: false);
        return W101ClientSettings.Check(layout);
    }
}
