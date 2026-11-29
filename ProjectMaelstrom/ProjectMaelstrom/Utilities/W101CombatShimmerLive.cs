using System.Drawing.Imaging;
using System.Runtime.InteropServices;

namespace ProjectMaelstrom.Utilities;

/// <summary>Read-only, time-limited alignment trial. Capture, recognition and
/// overlay use the selected window. The trial never creates an input owner.</summary>
internal static class W101CombatShimmerLive
{
    private const double MaximumAgeMs = 650;
    private sealed record Placement(double CapturedMs, Rectangle WindowBounds, Rectangle ClientBounds, W101VisibleHand Hand, int Slot = 1);

    internal static async Task<bool> RunAsync(GameWindow target, int seconds, string output)
    {
        if (seconds is < 5 or > 120 || target.ProcessName != "WizardGraphicalClient" || !GameWindows.IsCurrent(target))
            throw new ArgumentException("Select one current Wizard101 window and an alignment window of 5 to 120 seconds.");
        if (Directory.Exists(output) || File.Exists(output)) throw new IOException("Choose a new alignment folder.");
        Directory.CreateDirectory(output);

        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(seconds));
        using var lifetime = CancellationTokenSource.CreateLinkedTokenSource(deadline.Token);
        await using var capture = new WorkspaceCapture(target);
        using var subscription = capture.Views.Subscribe(CaptureView.Real, 2);
        var finished = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        Placement? latest = null;
        int observations = 0, placements = 0, shown = 0, focusChanged = 0;
        var states = new Dictionary<string, int>(StringComparer.Ordinal);
        void Record(string state) => states[state] = states.GetValueOrDefault(state) + 1;
        ValueTask Withhold(string state)
        {
            Record(state);
            Volatile.Write(ref latest, null);
            return ValueTask.CompletedTask;
        }
        var thread = new Thread(() => Pump(target, () => Volatile.Read(ref latest), lifetime, finished,
            () => Interlocked.Increment(ref shown), () => Interlocked.Increment(ref focusChanged)))
        { IsBackground = true, Name = "Maelstrom combat arrow" };
        thread.SetApartmentState(ApartmentState.STA);
        capture.Start();
        thread.Start();
        string? error = null;
        try
        {
            while (await subscription.ReadAsync(frame =>
            {
                if (!Foreground(target)) return Withhold("wizard101-not-focused");
                if (!TryBounds(target, out var window, out var client) || frame.Size(CaptureView.Real) != window.Size)
                    return Withhold("capture-geometry-unconfirmed");
                if (!Fresh(frame.Stamp.CapturedMs)) return Withhold("stale-frame");
                using var image = frame.Copy(CaptureView.Real);
                if (image is null) return Withhold("frame-unavailable");
                var hand = W101CombatHandPlacement.Read(image, advisory: true);
                observations++;
                if (hand.State != "aligned") return Withhold(hand.State);
                if (!Fresh(frame.Stamp.CapturedMs)) return Withhold("stale-alignment");
                var relativeClient = new Rectangle(client.X - window.X, client.Y - window.Y, client.Width, client.Height);
                if (hand.Cards.Any(card => !relativeClient.Contains(card.Bounds))) return Withhold("card-outside-client");
                Record(hand.State);
                Volatile.Write(ref latest, new(frame.Stamp.CapturedMs, window, client, hand));
                if (++placements != 1) return ValueTask.CompletedTask;
                var cut = hand.Cards.Select(card => card.Bounds).Aggregate(Rectangle.Union);
                cut.Inflate(12, 12);
                cut.Intersect(new(Point.Empty, image.Size));
                using var handImage = image.Clone(cut, PixelFormat.Format32bppArgb);
                handImage.Save(Path.Combine(output, "first-aligned-hand.png"), ImageFormat.Png);
                GameExperiments.WriteAtomic(Path.Combine(output, "first-placement.json"), new
                {
                    frame.Stamp, captureWidth = window.Width, captureHeight = window.Height, relativeClient, crop = cut,
                    hand.ExpectedCards,
                    cards = hand.Cards.Select(card => new { card.SlotFromRight, captured = card.Bounds,
                        client = new Rectangle(card.Bounds.X - relativeClient.X, card.Bounds.Y - relativeClient.Y,
                            card.Bounds.Width, card.Bounds.Height) }).ToArray()
                });
                return ValueTask.CompletedTask;
            }, lifetime.Token).ConfigureAwait(false)) { }
        }
        catch (OperationCanceledException) when (lifetime.IsCancellationRequested) { }
        catch (Exception ex) { error = ex.GetType().Name + ": " + ex.Message; }
        finally
        {
            lifetime.Cancel();
            try { await finished.Task.WaitAsync(TimeSpan.FromSeconds(3)).ConfigureAwait(false); }
            catch (Exception ex) { error ??= ex.GetType().Name + ": " + ex.Message; }
            GameExperiments.WriteAtomic(Path.Combine(output, "alignment.json"), new
            {
                schemaVersion = 1, mode = "visual-alignment", inputSent = false, requestedFocus = false,
                target.ProcessId, target.StartedUtcTicks, observations, states, placements, shown, focusChanged, error
            });
        }
        return shown > 0 && focusChanged == 0 && error is null;
    }

    internal static void ShowBound(GameWindow target, Rectangle window, Rectangle client, double stamp,
        W101VisibleHand hand, int slot, string directory, uint instance)
    {
        if (!Fresh(stamp) || !Foreground(target)) return;
        var thread = new Thread(() =>
        {
            using var lifetime = new CancellationTokenSource(TimeSpan.FromMilliseconds(MaximumAgeMs));
            var finished = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var shown = 0;
            Pump(target, () => new(stamp, window, client, hand, slot), lifetime, finished,
                () => shown++, lifetime.Cancel);
            try
            {
                GameExperiments.WriteAtomic(Path.Combine(directory, "coach-arrow.json"),
                    new { instance, slot, hoverSlot = hand.HoverSlotFromRight, shown, inputSent = false });
            }
            catch (IOException) { }
        }) { IsBackground = true, Name = "Maelstrom bound card arrow" };
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
    }

    private static void Pump(GameWindow target, Func<Placement?> read, CancellationTokenSource lifetime,
        TaskCompletionSource finished, Action shown, Action focusChanged)
    {
        var previousDpi = SetThreadDpiAwarenessContext(new nint(-4));
        try
        {
            using var context = new ApplicationContext();
            using var overlay = new ArrowWindow();
            using var timer = new System.Windows.Forms.Timer { Interval = 100 };
            timer.Tick += (_, _) =>
            {
                try
                {
                    if (lifetime.IsCancellationRequested || !GameWindows.IsCurrent(target))
                    { overlay.Hide(); context.ExitThread(); return; }
                    var current = read();
                    if (current is null || !Fresh(current.CapturedMs) || !Foreground(target) ||
                        !TryBounds(target, out var window, out var client) || window != current.WindowBounds || client != current.ClientBounds)
                    { overlay.Hide(); return; }
                    // Keep testing the same slot if a hovered card's edges lose support.
                    var card = Array.Find(current.Hand.Cards, candidate => candidate.SlotFromRight == current.Slot);
                    if (current.Hand.HoverSlotFromRight == current.Slot && current.Hand.HoverPreview is { } preview)
                        card = new(current.Slot, preview);
                    if (card is null) { overlay.Hide(); return; }
                    var marker = card.Bounds;
                    marker.Offset(window.X - client.X, window.Y - client.Y);
                    var arrow = W101CombatShimmer.ArrowBounds(marker, client.Size);
                    if (arrow.IsEmpty) { overlay.Hide(); return; }
                    arrow.Offset(client.Location);
                    const int labelHeight = 16;
                    var width = Math.Max(arrow.Width, 76);
                    var bounds = new Rectangle(arrow.Left - (width - arrow.Width) / 2, arrow.Top - labelHeight,
                        width, arrow.Height + labelHeight);
                    if (!client.Contains(bounds)) { overlay.Hide(); return; }
                    overlay.Bounds = bounds;
                    overlay.Arrow = new(arrow.Left - bounds.Left, labelHeight, arrow.Width, arrow.Height);
                    if (!overlay.Visible) overlay.Show();
                    if (!SetWindowPos(overlay.Handle, new nint(-1), bounds.X, bounds.Y, bounds.Width, bounds.Height, 0x0050))
                        throw new InvalidOperationException("The combat arrow window could not be placed.");
                    if (!Foreground(target))
                    { focusChanged(); overlay.Hide(); return; }
                    overlay.Invalidate();
                    overlay.Update();
                    shown();
                }
                catch (Exception error)
                { finished.TrySetException(error); lifetime.Cancel(); overlay.Hide(); context.ExitThread(); }
            };
            timer.Start();
            Application.Run(context);
        }
        catch (Exception error) { finished.TrySetException(error); lifetime.Cancel(); }
        finally
        {
            if (previousDpi != 0) SetThreadDpiAwarenessContext(previousDpi);
            finished.TrySetResult();
        }
    }

    private static bool Fresh(double captured) => FrameTimeline.TimestampMs() - captured is >= 0 and <= MaximumAgeMs;
    private static bool Foreground(GameWindow target) => GetForegroundWindow() == target.Handle && !GameWindows.Minimized(target);

    internal static bool TryBounds(GameWindow target, out Rectangle window, out Rectangle client)
    {
        window = client = Rectangle.Empty;
        var origin = new NativePoint();
        if (DwmGetWindowAttribute(target.Handle, 9, out var rect, Marshal.SizeOf<NativeRect>()) != 0 ||
            !GetClientRect(target.Handle, out var local) || !ClientToScreen(target.Handle, ref origin)) return false;
        window = Rectangle.FromLTRB(rect.Left, rect.Top, rect.Right, rect.Bottom);
        client = new(origin.X, origin.Y, local.Right, local.Bottom);
        return !window.IsEmpty && !client.IsEmpty && window.Contains(client);
    }

    private sealed class ArrowWindow : Form
    {
        internal Rectangle Arrow;
        internal ArrowWindow()
        {
            AutoScaleMode = AutoScaleMode.None;
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false;
            TopMost = true;
            StartPosition = FormStartPosition.Manual;
            BackColor = TransparencyKey = Color.Magenta;
            SetStyle(ControlStyles.UserPaint | ControlStyles.AllPaintingInWmPaint | ControlStyles.OptimizedDoubleBuffer, true);
        }
        protected override bool ShowWithoutActivation => true;
        protected override CreateParams CreateParams
        {
            get { var value = base.CreateParams; value.ExStyle |= 0x080800A0; return value; }
        }
        protected override void WndProc(ref Message message)
        {
            if (message.Msg == 0x0084) { message.Result = new nint(-1); return; }
            if (message.Msg == 0x0021) { message.Result = new nint(3); return; }
            base.WndProc(ref message);
        }
        protected override void OnPaint(PaintEventArgs e)
        {
            if (Arrow.IsEmpty) return;
            W101CombatShimmer.Draw(e.Graphics, Arrow);
            TextRenderer.DrawText(e.Graphics, "Alignment", SystemFonts.CaptionFont!, new Rectangle(0, 0, Width, Arrow.Top),
                Color.Gold, Color.FromArgb(39, 31, 22), TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter);
        }
    }

    [StructLayout(LayoutKind.Sequential)] private struct NativePoint { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] private struct NativeRect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] private static extern nint GetForegroundWindow();
    [DllImport("user32.dll")] private static extern nint SetThreadDpiAwarenessContext(nint context);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool ClientToScreen(nint window, ref NativePoint point);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool GetClientRect(nint window, out NativeRect rectangle);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool SetWindowPos(nint window, nint after, int x, int y, int w, int h, uint flags);
    [DllImport("dwmapi.dll")] private static extern int DwmGetWindowAttribute(nint window, int attribute, out NativeRect value, int size);
}
