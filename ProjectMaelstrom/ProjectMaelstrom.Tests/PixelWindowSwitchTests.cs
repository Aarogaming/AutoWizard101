using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using ProjectMaelstrom.Utilities;
using ProjectMaelstrom.Vision;
using Xunit.Abstractions;

namespace ProjectMaelstrom.Tests;

public sealed class PixelWindowSwitchTests(ITestOutputHelper output)
{
    private sealed class InteractiveFactAttribute : FactAttribute
    {
        public InteractiveFactAttribute()
        {
            if (Environment.GetEnvironmentVariable("MAELSTROM_PIXEL_WINDOW_TEST") != "1")
                Skip = "Set MAELSTROM_PIXEL_WINDOW_TEST=1 on an interactive Windows desktop.";
        }
    }

    [DllImport("user32.dll")]
    private static extern nint SetThreadDpiAwarenessContext(nint context);

    [DllImport("user32.dll")]
    private static extern uint GetDpiForWindow(nint hwnd);

    [DllImport("user32.dll")]
    private static extern bool PrintWindow(nint hwnd, nint dc, uint flags);

    private sealed class PanelWindow(bool alternate) : Form
    {
        protected override bool ShowWithoutActivation => true;
        internal Rectangle Target => alternate ? new(286, 128, 180, 60) : new(24, 32, 120, 40);

        protected override void OnPaint(PaintEventArgs e)
        {
            e.Graphics.Clear(Color.Black);
            using var font = new Font("Segoe UI", alternate ? 30 : 20, GraphicsUnit.Pixel);
            var other = Target;
            other.Offset((alternate ? -1 : 1) * (Target.Width + 12), 0);
            foreach (var (rect, label) in new[] { (Target, "Continue"), (other, "Back") })
            {
                e.Graphics.FillRectangle(Brushes.White, rect);
                TextRenderer.DrawText(e.Graphics, label, font, rect, Color.Black,
                    TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.NoPadding);
            }
        }

        internal Bitmap CapturePixels()
        {
            var image = new Bitmap(ClientSize.Width, ClientSize.Height, PixelFormat.Format32bppArgb);
            using var graphics = Graphics.FromImage(image);
            var dc = graphics.GetHdc();
            bool captured;
            try { captured = PrintWindow(Handle, dc, 1); }
            finally { graphics.ReleaseHdc(dc); }
            if (captured) return image;
            image.Dispose();
            throw new InvalidOperationException("PrintWindow failed.");
        }
    }

    [InteractiveFact]
    public void ReacquiresPaintedContinueAcrossTargets()
    {
        var previous = SetThreadDpiAwarenessContext(-4); // Per-monitor V2, scoped to this test thread.
        Assert.NotEqual(0, previous);
        try
        {
            using var a = Open(false);
            using var b = Open(true);
            var primary = Screen.FromHandle(a.Handle);
            var dpi = GetDpiForWindow(a.Handle);
            foreach (var monitor in Screen.AllScreens.Where(s => s.DeviceName != primary.DeviceName))
            {
                b.Location = monitor.WorkingArea.Location;
                b.Update();
                if (GetDpiForWindow(b.Handle) != dpi) break;
            }
            output.WriteLine($"Displays={Screen.AllScreens.Length}, A dpi={dpi}, B dpi={GetDpiForWindow(b.Handle)}");
            var vision = new MaelstromVisionEngine();
            foreach (var window in new[] { a, b, a })
            {
                Assert.Empty(window.Controls);
                using var frame = window.CapturePixels();
                // Supply pixels alone. The resolver cannot query either window handle.
                var hit = Task.Run(() => vision.ResolveControlAsync(0, frame, "Continue", allowVlm: false)).GetAwaiter().GetResult();
                Assert.NotNull(hit);
                Assert.Equal("tier2-windows-ocr", hit.TierRoute);
                var word = Assert.IsType<Rectangle>(hit.PixelBounds);
                var row = Assert.Single(MaelstromVision.FindButtonRows(frame, 2,
                    c => c.R > 230 && c.G > 230 && c.B > 230, CancellationToken.None));
                var box = Assert.Single(row, r => r.Contains(word));
                output.WriteLine($"HWND={window.Handle} OCR={word} button={box}");
                Assert.Equal(window.Target, box);
            }
        }
        finally { SetThreadDpiAwarenessContext(previous); }
    }

    private static PanelWindow Open(bool alternate)
    {
        var window = new PanelWindow(alternate)
        {
            AutoScaleMode = AutoScaleMode.None,
            FormBorderStyle = FormBorderStyle.None,
            StartPosition = FormStartPosition.Manual,
            Location = Screen.PrimaryScreen!.WorkingArea.Location,
            ClientSize = new Size(500, 220),
            ShowInTaskbar = false
        };
        window.Show();
        window.Refresh();
        return window;
    }
}
