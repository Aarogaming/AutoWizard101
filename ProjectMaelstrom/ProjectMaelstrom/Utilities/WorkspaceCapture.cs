using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using Windows.Graphics.Capture;
using Windows.Graphics.Imaging;
using Windows.Storage.Streams;

namespace ProjectMaelstrom.Utilities;

/// <summary>Routes each owned frame to the one video writer and the view publisher.</summary>
internal sealed class WorkspaceFrameSource<T>(string targetId, Size size, Func<T, ValueTask<Bitmap>> readback)
    : IAsyncDisposable where T : class, IDisposable
{
    private readonly object _gate = new();
    private VideoConnection? _video;
    private long _sequence;
    private double _latestMs = -1;
    private volatile Exception? _error;
    private bool _closed;
    internal CaptureFramePublisher Views { get; } = new(targetId);
    internal Exception? Error => _error;

    internal IDisposable AttachVideo(Action<SharedLease<T>, double> accept, Action<Exception> failed)
    {
        lock (_gate)
        {
            if (_closed || _error is not null) throw new InvalidOperationException("The capture source is unavailable.", _error);
            if (_video is not null) throw new InvalidOperationException("The capture source is already recording.");
            return _video = new(this, accept, failed);
        }
    }

    internal void Receive(T frame, double timestampMs)
    {
        using var lease = new SharedLease<T>(frame);
        lock (_gate)
        {
            if (_closed || _error is not null || !double.IsFinite(timestampMs) || timestampMs < 0 || timestampMs <= _latestMs) return;
            _latestMs = timestampMs;
            _sequence++;
            try { _video?.Accept(lease, timestampMs); }
            catch (Exception error) { _video?.Failed(error); }
            Views.Offer(_sequence, timestampMs, size, lease, readback);
        }
    }

    internal void Fail(Exception error)
    {
        lock (_gate)
        {
            if (_closed || _error is not null) return;
            _error = error;
            _video?.Failed(error);
        }
    }

    public async ValueTask DisposeAsync()
    {
        lock (_gate)
        {
            _closed = true;
            _video = null;
        }
        await Views.DisposeAsync().ConfigureAwait(false);
    }

    private sealed class VideoConnection(WorkspaceFrameSource<T> source, Action<SharedLease<T>, double> accept,
        Action<Exception> failed) : IDisposable
    {
        internal Action<SharedLease<T>, double> Accept { get; } = accept;
        internal Action<Exception> Failed { get; } = failed;
        public void Dispose()
        {
            lock (source._gate)
                if (ReferenceEquals(source._video, this)) source._video = null;
        }
    }
}

/// <summary>Owns one selected window. Only the owner disposes it. Observers,
/// teaching stills, and Timeline can independently borrow the same source.</summary>
internal sealed class WorkspaceCapture : IAsyncDisposable
{
    private readonly WindowObserver _observer;
    private readonly WorkspaceFrameSource<Direct3D11CaptureFrame> _source;
    private readonly CancellationTokenSource _stop = new();
    private readonly object _gate = new();
    private bool _started, _disposed;
    internal GameWindow Target => _observer.Target;
    internal Size Size { get; }
    internal CaptureFramePublisher Views => _source.Views;

    internal WorkspaceCapture(GameWindow target)
    {
        _observer = new WindowObserver(target, framePoolCapacity: 16);
        Size = new(_observer.Width, _observer.Height);
        var readback = new CaptureSurfaceReadback(Size, _stop.Token);
        _source = new(FormattableString.Invariant($"window.{target.ProcessId}.{target.StartedUtcTicks}.{target.Handle}"), Size, readback.CopyAsync);
    }

    internal void Start()
    {
        lock (_gate)
        {
            if (_disposed) throw new ObjectDisposedException(nameof(WorkspaceCapture));
            if (_started) return;
            _observer.SetSurfaceReceiver(frame => _source.Receive(frame, frame.SystemRelativeTime.TotalMilliseconds), _source.Fail);
            _started = true;
        }
    }

    internal void CheckTarget()
    {
        if (_source.Error is { } error) throw new InvalidOperationException(error.Message, error);
        if (!GameWindows.IsCurrent(Target) || GameWindows.Minimized(Target))
            throw new InvalidOperationException("The selected game window closed, changed, or was minimized.");
    }

    internal IDisposable AttachVideo(Action<SharedLease<Direct3D11CaptureFrame>, double> accept, Action<Exception> failed) =>
        _source.AttachVideo(accept, failed);

    public async ValueTask DisposeAsync()
    {
        lock (_gate)
        {
            if (_disposed) return;
            _disposed = true;
            _observer.SetSurfaceReceiver(null, null);
            _stop.Cancel();
        }
        try { await _source.DisposeAsync().ConfigureAwait(false); }
        finally
        {
            await _observer.DisposeAsync().ConfigureAwait(false);
            _stop.Dispose();
        }
    }

    internal static async Task<CapturedWindowFrame?> ReadAsync(CaptureFrameSubscription subscription, CaptureView view,
        int timeoutMs, CancellationToken token, Func<double, bool>? acceptTimestamp = null)
    {
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(token);
        timeout.CancelAfter(timeoutMs);
        CapturedWindowFrame? result = null;
        try
        {
            await subscription.ReadAsync(frame =>
            {
                if ((acceptTimestamp is null || acceptTimestamp(frame.Stamp.CapturedMs)) && frame.Copy(view) is { } bitmap)
                    result = new(bitmap, TimeSpan.FromMilliseconds(frame.Stamp.CapturedMs));
                return ValueTask.CompletedTask;
            }, timeout.Token).ConfigureAwait(false);
        }
        catch (OperationCanceledException) when (!token.IsCancellationRequested && timeout.IsCancellationRequested) { }
        return result;
    }
}

/// <summary>Scratch readback storage belongs to the publisher's single worker.</summary>
internal sealed class CaptureSurfaceReadback(Size size, CancellationToken token)
{
    private Windows.Storage.Streams.Buffer? _buffer;
    private byte[]? _pixels;

    internal async ValueTask<Bitmap> CopyAsync(Direct3D11CaptureFrame frame)
    {
        using var pixels = await SoftwareBitmap.CreateCopyFromSurfaceAsync(frame.Surface).AsTask(token);
        if (pixels.PixelWidth != size.Width || pixels.PixelHeight != size.Height)
            throw new InvalidDataException("The captured surface changed size.");
        var bytes = _pixels ??= new byte[checked(size.Width * size.Height * 4)];
        var buffer = _buffer ??= new Windows.Storage.Streams.Buffer((uint)bytes.Length);
        pixels.CopyToBuffer(buffer);
        using (var reader = DataReader.FromBuffer(buffer)) reader.ReadBytes(bytes);
        var bitmap = new Bitmap(size.Width, size.Height, PixelFormat.Format32bppArgb);
        try
        {
            var data = bitmap.LockBits(new Rectangle(Point.Empty, size), ImageLockMode.WriteOnly, bitmap.PixelFormat);
            try { Marshal.Copy(bytes, 0, data.Scan0, bytes.Length); }
            finally { bitmap.UnlockBits(data); }
            OperationPerformance.Observe(OperationTimingStage.CaptureToPixels, frame.SystemRelativeTime.TotalMilliseconds, FrameTimeline.TimestampMs());
            return bitmap;
        }
        catch { bitmap.Dispose(); throw; }
    }
}
