using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Threading.Channels;

namespace ProjectMaelstrom.Utilities;

[Flags]
internal enum CaptureView { Real = 1, Reduced = 2, Both = Real | Reduced }

internal sealed record CaptureFrameStamp(Guid SessionId, string TargetId, long Sequence, double CapturedMs,
    int Width, int Height);

/// <summary>Samples the source clock without asking capture for another frame.</summary>
internal sealed class CaptureFrameRate(double framesPerSecond)
{
    private readonly double _period = double.IsFinite(framesPerSecond) && framesPerSecond is >= .1 and <= 60
        ? 1000 / framesPerSecond : throw new ArgumentOutOfRangeException(nameof(framesPerSecond));
    private double? _origin;
    private double _next;

    internal bool Take(double sourceMs)
    {
        // Windows timestamps may round down by a fraction of one microsecond.
        const double toleranceMs = .001;
        if (!double.IsFinite(sourceMs) || sourceMs < 0 || sourceMs + toleranceMs < _next) return false;
        _origin ??= sourceMs;
        _next = _origin.Value + (Math.Floor((sourceMs - _origin.Value + toleranceMs) / _period) + 1) * _period;
        return true;
    }
}

internal sealed class CaptureImage(Bitmap bitmap) : IDisposable
{
    private readonly object _gate = new();
    internal Size Size { get; } = bitmap.Size;

    internal Bitmap Copy(Rectangle? region = null)
    {
        var area = region ?? new Rectangle(Point.Empty, Size);
        if (area.Width <= 0 || area.Height <= 0 || !new Rectangle(Point.Empty, Size).Contains(area))
            throw new ArgumentOutOfRangeException(nameof(region));
        lock (_gate) return bitmap.Clone(area, PixelFormat.Format32bppArgb);
    }

    public void Dispose() { lock (_gate) bitmap.Dispose(); }
}

/// <summary>Both optional views derive from the same source. Pixels are read-only
/// to borrowers, who can take an owned copy of a region for recognition.</summary>
internal sealed class CaptureFrameViews(CaptureFrameStamp stamp, SharedLease<CaptureImage>? real,
    SharedLease<CaptureImage>? reduced) : IDisposable
{
    internal CaptureFrameStamp Stamp { get; } = stamp;
    internal Size? Size(CaptureView view) => View(view)?.Resource.Size;
    internal Bitmap? Copy(CaptureView view, Rectangle? region = null) => View(view)?.Resource.Copy(region);

    private SharedLease<CaptureImage>? View(CaptureView view) => view switch
    {
        CaptureView.Real => real,
        CaptureView.Reduced => reduced,
        _ => throw new ArgumentOutOfRangeException(nameof(view))
    };

    public void Dispose()
    {
        real?.Dispose();
        reduced?.Dispose();
    }
}

internal sealed class CaptureFrameSubscription : IDisposable
{
    private sealed record Delivery(CaptureFrameViews Frame, long Request);

    private readonly Channel<Delivery> _mailbox;
    private readonly Action<CaptureFrameSubscription> _remove;
    private int _closed;
    private int _reading;
    private long _skipped;
    private long _requestSequence;
    private long _waitingRequest;

    internal CaptureFrameSubscription(CaptureView views, double? rate, Action<CaptureFrameSubscription> remove)
    {
        Views = views;
        Rate = rate.HasValue ? new(rate.Value) : null;
        _remove = remove;
        _mailbox = Channel.CreateBounded<Delivery>(new BoundedChannelOptions(1)
        {
            FullMode = BoundedChannelFullMode.DropOldest
        }, old => { Interlocked.Increment(ref _skipped); old.Frame.Dispose(); });
    }

    internal CaptureView Views { get; }
    private CaptureFrameRate? Rate { get; }
    internal long Skipped => Interlocked.Read(ref _skipped);

    internal long RequestFor(double capturedMs) => Rate is null ? Volatile.Read(ref _waitingRequest)
        : Rate.Take(capturedMs) ? -1 : 0;

    internal void Deliver(CaptureFrameViews frame, long request)
    {
        if (request > 0 && Interlocked.CompareExchange(ref _waitingRequest, 0, request) != request)
        {
            frame.Dispose();
            return;
        }
        if (!_mailbox.Writer.TryWrite(new(frame, request))) frame.Dispose();
    }

    internal void Complete() => _mailbox.Writer.TryComplete();

    /// <summary>One borrowed frame at a time. The publisher releases it when the
    /// callback returns, including when recognition fails or is cancelled.</summary>
    internal async ValueTask<bool> ReadAsync(Func<CaptureFrameViews, ValueTask> consume, CancellationToken token = default)
    {
        if (Interlocked.Exchange(ref _reading, 1) != 0)
            throw new InvalidOperationException("Finish the current frame before borrowing another.");
        long request = Rate is null ? ++_requestSequence : -1;
        if (request > 0) Volatile.Write(ref _waitingRequest, request);
        try
        {
            while (await _mailbox.Reader.WaitToReadAsync(token).ConfigureAwait(false))
            {
                if (!_mailbox.Reader.TryRead(out var delivery)) continue;
                using (delivery.Frame)
                {
                    if (delivery.Request != request) continue;
                    token.ThrowIfCancellationRequested();
                    await consume(delivery.Frame).ConfigureAwait(false);
                    return true;
                }
            }
            return false;
        }
        finally
        {
            Volatile.Write(ref _waitingRequest, 0);
            Volatile.Write(ref _reading, 0);
        }
    }

    public void Dispose()
    {
        if (Interlocked.Exchange(ref _closed, 1) != 0) return;
        Complete();
        while (_mailbox.Reader.TryRead(out var delivery)) delivery.Frame.Dispose();
        _remove(this);
    }
}

/// <summary>One owner offers source frames. Optional readback and reduction run
/// in a bounded worker outside capture. Subscriber mailboxes keep the newest view.</summary>
internal sealed class CaptureFramePublisher : IAsyncDisposable
{
    private sealed record Pending(CaptureFrameStamp Stamp, (CaptureFrameSubscription Subscriber, long Request)[] Deliveries,
        Func<ValueTask<Bitmap>> Read, IDisposable Source);

    private readonly object _gate = new();
    private readonly Channel<Pending> _pending = Channel.CreateBounded<Pending>(1);
    private readonly List<CaptureFrameSubscription> _subscribers = [];
    private readonly string _targetId;
    private readonly Size _reducedLimit;
    private readonly Task _worker;
    private long _sequence;
    private long _skipped;
    private double _previousMs = -1;
    private Size _sourceSize;
    private bool _closed;
    private string? _error;

    internal CaptureFramePublisher(string targetId, Size? reducedLimit = null)
    {
        if (string.IsNullOrWhiteSpace(targetId)) throw new ArgumentException("A capture target is required.", nameof(targetId));
        _targetId = targetId;
        _reducedLimit = reducedLimit ?? new Size(1280, 720);
        if (_reducedLimit.Width is < 1 or > 1920 || _reducedLimit.Height is < 1 or > 1080)
            throw new ArgumentOutOfRangeException(nameof(reducedLimit));
        _worker = Task.Run(DistributeAsync);
    }

    internal Guid SessionId { get; } = Guid.NewGuid();
    internal long Skipped => Interlocked.Read(ref _skipped);
    internal string? ReadbackError => Volatile.Read(ref _error);

    /// <summary>With no rate, read only after the consumer requests its next frame.</summary>
    internal CaptureFrameSubscription Subscribe(CaptureView views, double? framesPerSecond = null)
    {
        if (views is not (CaptureView.Real or CaptureView.Reduced or CaptureView.Both))
            throw new ArgumentOutOfRangeException(nameof(views));
        lock (_gate)
        {
            if (_closed || _subscribers.Count >= 8) throw new InvalidOperationException("No capture subscription slot is available.");
            var subscriber = new CaptureFrameSubscription(views, framesPerSecond, Remove);
            _subscribers.Add(subscriber);
            return subscriber;
        }
    }

    internal bool Offer<T>(long sequence, double capturedMs, Size size, SharedLease<T> source, Func<T, ValueTask<Bitmap>> readback)
        where T : class, IDisposable
    {
        lock (_gate)
        {
            if (_closed || sequence <= _sequence || !double.IsFinite(capturedMs) || capturedMs <= _previousMs || capturedMs < 0 ||
                !ModuleRecognition.ValidGeometry(size) || (_sequence > 0 && size != _sourceSize)) return false;
            _previousMs = capturedMs;
            _sourceSize = size;
            _sequence = sequence;
            List<(CaptureFrameSubscription, long)>? candidates = null;
            foreach (var subscriber in _subscribers)
            {
                long request = subscriber.RequestFor(capturedMs);
                if (request != 0) (candidates ??= []).Add((subscriber, request));
            }
            if (candidates is null) return false;
            var retained = source.Retain();
            var stamp = new CaptureFrameStamp(SessionId, _targetId, sequence, capturedMs, size.Width, size.Height);
            if (_pending.Writer.TryWrite(new(stamp, candidates.ToArray(), () => readback(retained.Resource), retained))) return true;
            retained.Dispose();
            Interlocked.Increment(ref _skipped);
            return false;
        }
    }

    internal async Task CompleteAsync()
    {
        lock (_gate)
        {
            _closed = true;
            _pending.Writer.TryComplete();
        }
        await _worker.ConfigureAwait(false);
        lock (_gate)
            foreach (var subscriber in _subscribers) subscriber.Complete();
    }

    public async ValueTask DisposeAsync()
    {
        await CompleteAsync().ConfigureAwait(false);
        CaptureFrameSubscription[] subscribers;
        lock (_gate) subscribers = _subscribers.ToArray();
        foreach (var subscriber in subscribers) subscriber.Dispose();
    }

    private void Remove(CaptureFrameSubscription subscription)
    {
        lock (_gate) _subscribers.Remove(subscription);
    }

    private async Task DistributeAsync()
    {
        await foreach (var pending in _pending.Reader.ReadAllAsync().ConfigureAwait(false))
        {
            try
            {
                Bitmap bitmap;
                using (pending.Source) bitmap = await pending.Read().ConfigureAwait(false);
                using var real = new SharedLease<CaptureImage>(new(bitmap));
                if (bitmap.Width != pending.Stamp.Width || bitmap.Height != pending.Stamp.Height)
                    throw new InvalidDataException("The frame readback has different source geometry.");
                using var reduced = pending.Deliveries.Any(delivery => delivery.Subscriber.Views.HasFlag(CaptureView.Reduced))
                    ? new SharedLease<CaptureImage>(new(Reduce(bitmap))) : null;
                foreach (var (subscription, request) in pending.Deliveries)
                    subscription.Deliver(new(pending.Stamp, subscription.Views.HasFlag(CaptureView.Real) ? real.Retain() : null,
                        subscription.Views.HasFlag(CaptureView.Reduced) ? reduced!.Retain() : null), request);
            }
            catch (OperationCanceledException) { }
            catch (Exception error) when (error is not OutOfMemoryException)
            {
                // An optional reader may fail independently of the recorder.
                Volatile.Write(ref _error, error.GetType().Name);
            }
        }
    }

    private Bitmap Reduce(Bitmap source)
    {
        var scale = Math.Min(1, Math.Min((double)_reducedLimit.Width / source.Width, (double)_reducedLimit.Height / source.Height));
        var smaller = new Bitmap(Math.Max(1, (int)Math.Floor(source.Width * scale)),
            Math.Max(1, (int)Math.Floor(source.Height * scale)), PixelFormat.Format32bppArgb);
        try
        {
            using var graphics = Graphics.FromImage(smaller);
            graphics.InterpolationMode = InterpolationMode.HighQualityBilinear;
            graphics.DrawImage(source, new Rectangle(Point.Empty, smaller.Size));
            return smaller;
        }
        catch { smaller.Dispose(); throw; }
    }
}
