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

        internal Action<Graphics>? RecordedScene;

        protected override void OnPaint(PaintEventArgs e)
        {
            e.Graphics.Clear(Color.Black);
            if (RecordedScene != null) { RecordedScene(e.Graphics); return; }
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

    [DllImport("user32.dll")]
    private static extern nint SendMessageW(nint hwnd, uint message, nuint wParam, nint lParam);

    private sealed class RecordingFactAttribute : FactAttribute
    {
        public RecordingFactAttribute()
        {
            if (Environment.GetEnvironmentVariable("MAELSTROM_RECORDING_ROOT") == null)
                Skip = "Requires the local recording archive and an interactive disposable window.";
        }
    }

    [RecordingFact]
    public void ClicksRecordedButtonsAndIndependentRunFromLivePixels()
    {
        var root = Environment.GetEnvironmentVariable("MAELSTROM_RECORDING_ROOT")!;
        Bitmap Crop(string file, Rectangle box)
        {
            using var original = new Bitmap(Path.Combine(root, file));
            return original.Clone(box, PixelFormat.Format32bppArgb);
        }
        using var c1 = Crop("diego-reward-ocr-probe-20261121/continue-color-2x.png", new(15, 36, 178, 44));
        using var c2 = Crop("diego-guided-result-20261122-211727/frame-265.png", new(1189, 403, 165, 41));
        using var x1 = Crop("inspect-current-wizard-20261124/live-deck-04/deck-root/operations/8748e00067314e8da1defa0dfb029f42/character-sheet.png", new(1721, 1015, 48, 43));
        using var x2 = Crop("full-native-20261127-145018/operations/4e17806c1b87451ba96d75cc4197ed89/character-sheet.png", new(1047, 679, 44, 38));
        var vision = new MaelstromVisionEngine();
        using var window = Open(false);
        Point? received = null;
        window.MouseDown += (_, e) => received = e.Location;
        foreach (var heldOut in new[] { false, true })
        {
            var close = heldOut ? x2 : x1;
            var next = heldOut ? c2 : c1;
            var cr = new Rectangle(heldOut ? new Point(35, 130) : new Point(278, 42), close.Size);
            var nr = new Rectangle(heldOut ? new Point(240, 36) : new Point(25, 125), next.Size);
            window.RecordedScene = g =>
            {
                g.DrawImageUnscaled(close, cr.Location);
                g.DrawImageUnscaled(next, nr.Location);
            };
            window.Refresh();
            using var frame = window.CapturePixels();
            foreach (var (label, truth, reference) in new[] { ("Continue", nr, c1), ("X", cr, x1) })
            {
                var hit = Task.Run(() => vision.ResolveControlAsync(0, frame, label, allowVlm: false)).GetAwaiter().GetResult();
                output.WriteLine($"holdout={heldOut} {label} OCR={hit?.PixelBounds}");
                hit ??= Task.Run(() => vision.ResolveControlAsync(0, frame, label, reference,
                    context: "recorded-buttons", transitionEpoch: heldOut ? 2 : 1, allowVlm: false)).GetAwaiter().GetResult();
                Assert.NotNull(hit);
                var box = Assert.IsType<Rectangle>(hit.PixelBounds);
                var center = new Point(box.Left + box.Width / 2, box.Top + box.Height / 2);

                Assert.True(truth.Contains(center));
                received = null;
                var location = (nint)((center.Y << 16) | center.X);
                SendMessageW(window.Handle, 0x0201, 1, location);
                SendMessageW(window.Handle, 0x0202, 0, location);
                Assert.Equal(center, received);
                output.WriteLine($"holdout={heldOut} {label} route={hit.TierRoute} received={received}");
            }
        }
    }

    [RecordingFact]
    public void ClicksOnlyTheRequestedControlOnFullRecordedScenes()
    {
        var previous = SetThreadDpiAwarenessContext(-4);
        Assert.NotEqual(0, previous);
        try { FullSceneReplay(); }
        finally { SetThreadDpiAwarenessContext(previous); }
    }

    private void FullSceneReplay()
    {
        var root = Environment.GetEnvironmentVariable("MAELSTROM_RECORDING_ROOT")!;
        using var continueSource = new Bitmap(Path.Combine(root, "diego-reward-ocr-probe-20261121/continue-color-2x.png"));
        using var closeSource = new Bitmap(Path.Combine(root, "inspect-current-wizard-20261124/live-deck-04/deck-root/operations/8748e00067314e8da1defa0dfb029f42/character-sheet.png"));
        using var continueRef = continueSource.Clone(new Rectangle(15, 36, 178, 44), PixelFormat.Format32bppArgb);
        using var closeRef = closeSource.Clone(new Rectangle(1721, 1015, 48, 43), PixelFormat.Format32bppArgb);
        var vision = new MaelstromVisionEngine();
        using var window = Open(false);
        Point? received = null;
        window.MouseDown += (_, e) => received = e.Location;
        foreach (var (file, expected, truth) in new[] {
            ("diego-guided-result-20261122-211727/frame-265.png", "Continue", new Rectangle(1189, 403, 165, 41)),
            ("full-native-20261127-145018/operations/4e17806c1b87451ba96d75cc4197ed89/character-sheet.png", "X", new Rectangle(1047, 679, 44, 38)) })
        {
            using var scene = new Bitmap(Path.Combine(root, file));
            window.ClientSize = scene.Size;
            Assert.Equal(scene.Size, window.ClientSize);
            window.RecordedScene = g => g.DrawImage(scene, new Rectangle(Point.Empty, scene.Size), 0, 0, scene.Width, scene.Height, GraphicsUnit.Pixel);
            window.Refresh();
            using var frame = window.CapturePixels();
            for (int y = 37; y < scene.Height; y += 113)
                for (int x = 41; x < scene.Width; x += 139)
                    Assert.Equal(scene.GetPixel(x, y).ToArgb() & 0xffffff, frame.GetPixel(x, y).ToArgb() & 0xffffff);
            foreach (var (label, reference) in new[] { ("Continue", continueRef), ("X", closeRef) })
            {
                received = null;
                var ocr = Task.Run(() => vision.ResolveControlAsync(0, frame, label, allowVlm: false)).GetAwaiter().GetResult();
                var hit = Task.Run(() => vision.ResolveRecordedControlAsync(frame, label, reference,
                    file, 1, graphicalSymbol: label == "X")).GetAwaiter().GetResult();
                output.WriteLine($"{expected} scene, requested {label}, OCR={ocr?.PixelBounds}, resolved={hit?.TierRoute} {hit?.PixelBounds}");
                if (hit?.PixelBounds is Rectangle box)
                {
                    var center = new Point(box.Left + box.Width / 2, box.Top + box.Height / 2);
                    var location = (nint)((center.Y << 16) | center.X);
                    SendMessageW(window.Handle, 0x0201, 1, location);
                    SendMessageW(window.Handle, 0x0202, 0, location);
                }
                if (label == expected) Assert.True(received.HasValue && truth.Contains(received.Value));
                else Assert.Null(received);
            }
            window.RecordedScene = null;
        }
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
