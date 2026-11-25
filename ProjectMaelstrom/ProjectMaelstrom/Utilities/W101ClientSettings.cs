namespace ProjectMaelstrom.Utilities;

/// <summary>Raw client window layout, matching `tools/read_w101_window_layout.ps1`'s report
/// schema (schemaVersion 1, command "wizard101-window-layout"). This is a plain data carrier:
/// building one yourself and feeding it in is how tests exercise this without a live window.</summary>
internal sealed record ClientWindowLayout(uint Dpi, int ClientWidth, int ClientHeight, bool Minimized, bool Maximized);

/// <summary>
/// The scale this client's own window implies relative to the resolution most of Maelstrom's
/// pixel-coordinate vision/anchor code was built against. <see cref="ScaleX"/>/<see cref="ScaleY"/>
/// are the factors a coordinate captured at the reference size would need to land correctly in
/// this client's actual window; 1.0 means no adaptation is needed.
/// </summary>
internal sealed record ClientSettingsResult(bool Usable, bool MatchesReference, double ScaleX, double ScaleY,
    double DpiScale, string Message);

/// <summary>
/// The "--verify-settings" startup step: read the client's own window layout (DPI, client-area
/// size) and report how it relates to the one resolution most of today's pixel-coordinate vision
/// code actually assumes, rather than silently misfiring on a different monitor/scale setting.
///
/// The reference size (2544x1372) is not invented here -- it is the literal "bordered1440p"
/// constant already load-bearing in <c>W101MenuRecognition.cs</c>, and the same dimensions
/// recur across this session's own live capture evidence. This check does not itself rescale
/// any existing vision module's hardcoded coordinates; it only tells the caller whether this
/// client matches what those modules assume, and by how much it doesn't. Wiring that scale
/// factor into the vision/anchor code that currently assumes the reference size is a distinct,
/// separate follow-up, not claimed as done by this check.
/// </summary>
internal static class W101ClientSettings
{
    internal const int ReferenceClientWidth = 2544;
    internal const int ReferenceClientHeight = 1372;
    internal const uint ReferenceDpi = 120; // 125% Windows scaling; matches the bordered1440p capture DPI.

    internal static ClientSettingsResult Check(ClientWindowLayout layout)
    {
        if (layout.Minimized)
            return new ClientSettingsResult(false, false, 1, 1, 1,
                "The Wizard101 window is minimized; no client area to measure.");
        if (layout.ClientWidth <= 0 || layout.ClientHeight <= 0)
            return new ClientSettingsResult(false, false, 1, 1, 1,
                $"Implausible client area {layout.ClientWidth}x{layout.ClientHeight}.");
        if (layout.Dpi is < 96 or > 384)
            return new ClientSettingsResult(false, false, 1, 1, 1,
                $"Implausible DPI {layout.Dpi} (expected 96-384).");

        var scaleX = (double)layout.ClientWidth / ReferenceClientWidth;
        var scaleY = (double)layout.ClientHeight / ReferenceClientHeight;
        var dpiScale = (double)layout.Dpi / ReferenceDpi;
        var matches = layout.ClientWidth == ReferenceClientWidth && layout.ClientHeight == ReferenceClientHeight
            && layout.Dpi == ReferenceDpi;

        var message = matches
            ? $"Matches the reference {ReferenceClientWidth}x{ReferenceClientHeight} @ {ReferenceDpi} DPI " +
              "client area; today's pixel-coordinate vision/anchor modules apply directly."
            : $"Client area {layout.ClientWidth}x{layout.ClientHeight} @ {layout.Dpi} DPI differs from the " +
              $"{ReferenceClientWidth}x{ReferenceClientHeight} @ {ReferenceDpi} DPI reference " +
              $"(scale {scaleX:0.###}x{scaleY:0.###}, DPI scale {dpiScale:0.###}). Vision/anchor modules that " +
              "hardcode the reference resolution are not yet adapted for this client and may misfire here.";

        return new ClientSettingsResult(true, matches, scaleX, scaleY, dpiScale, message);
    }
}
