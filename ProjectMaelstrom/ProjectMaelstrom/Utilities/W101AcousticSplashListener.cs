using System.Buffers.Binary;
using NAudio.Wave;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Live &amp; replayable acoustic bobber-splash listener backed by Rust Goertzel DSP
/// (<c>maelstrom_detect_fishing_splash_pcm_f32</c>) over WASAPI loopback or injected PCM buffers.
/// Feeds <see cref="W101FishingOperation"/> with sub-150 ms splash timestamps.
/// </summary>
internal sealed class W101AcousticSplashListener : IDisposable
{
    private readonly Func<IWaveIn>? _createLoopback;
    private readonly Func<double> _clock;
    private readonly object _sync = new();
    private readonly double _debounceMs;
    private IWaveIn? _loopback;
    private WaveFormat? _captureFormat;
    private volatile bool _running;
    private volatile bool _disposed;
    private double? _lastSplashTimestampMs;
    private double? _lastConsumedTimestampMs;
    private double _lastConfidence;
    private double _lastSnrRatio;

    internal W101AcousticSplashListener(Func<double>? clock = null, double debounceMs = 1000.0)
        : this(() => new WasapiLoopbackCapture(), clock, debounceMs)
    {
    }

    internal W101AcousticSplashListener(
        Func<IWaveIn>? createLoopback,
        Func<double>? clock = null,
        double debounceMs = 1000.0)
    {
        _createLoopback = createLoopback;
        _clock = clock ?? (() => Environment.TickCount64);
        _debounceMs = Math.Max(100.0, debounceMs);
    }

    internal bool IsRunning => _running;
    internal double LastConfidence => _lastConfidence;
    internal double LastSnrRatio => _lastSnrRatio;

    internal void Start()
    {
        if (_createLoopback is null)
            return;

        lock (_sync)
        {
            if (_running || _disposed)
                return;
            try
            {
                _loopback?.Dispose();
                _loopback = _createLoopback();
                _captureFormat = _loopback.WaveFormat;
                _loopback.DataAvailable += OnDataAvailable;
                _loopback.RecordingStopped += OnRecordingStopped;
                _running = true;
                _loopback.StartRecording();
            }
            catch
            {
                _running = false;
                try { _loopback?.Dispose(); } catch { }
                _loopback = null;
                _captureFormat = null;
            }
        }
    }

    internal void Stop()
    {
        lock (_sync)
        {
            if (!_running)
                return;
            _running = false;
            try { _loopback?.StopRecording(); } catch { }
        }
    }

    /// <summary>
    /// Evaluates mono float32 PCM samples through Rust <c>GoertzelFilter</c> / <c>AudioCueDetector</c>.
    /// </summary>
    internal bool FeedMonoFloatSamples(ReadOnlySpan<float> monoSamples, double sampleRateHz, double? nowMs = null)
    {
        if (monoSamples.Length < 64 || sampleRateHz <= 0.0)
            return false;

        double timestampMs = nowMs ?? _clock();
        lock (_sync)
        {
            if (_lastSplashTimestampMs.HasValue && timestampMs - _lastSplashTimestampMs.Value < _debounceMs)
                return false;
        }

        if (!MaelstromRustBridge.TryDetectFishingSplashPcm32(
                monoSamples.ToArray(),
                sampleRateHz,
                timestampMs,
                out double confidence,
                out double snrRatio))
        {
            return false;
        }

        lock (_sync)
        {
            _lastSplashTimestampMs = timestampMs;
            _lastConfidence = confidence;
            _lastSnrRatio = snrRatio;
        }
        return true;
    }

    /// <summary>
    /// Converts raw <see cref="WaveFormat"/> PCM bytes (32-bit IEEE float or 16-bit PCM, mono or multi-channel)
    /// to mono float32 and runs Rust Goertzel bobber splash detection.
    /// </summary>
    internal bool FeedWaveBytes(ReadOnlySpan<byte> buffer, WaveFormat format, double? nowMs = null)
    {
        ArgumentNullException.ThrowIfNull(format);
        if (buffer.IsEmpty || format.Channels <= 0 || format.SampleRate <= 0)
            return false;

        int channels = format.Channels;
        int bytesPerSample = format.BitsPerSample / 8;
        if (bytesPerSample <= 0)
            return false;

        int frameBytes = channels * bytesPerSample;
        int frameCount = buffer.Length / frameBytes;
        if (frameCount < 64)
            return false;

        var mono = new float[frameCount];
        if (format.Encoding == WaveFormatEncoding.IeeeFloat && format.BitsPerSample == 32)
        {
            for (int f = 0; f < frameCount; f++)
            {
                double sum = 0.0;
                int baseOff = f * frameBytes;
                for (int ch = 0; ch < channels; ch++)
                {
                    sum += BinaryPrimitives.ReadSingleLittleEndian(buffer.Slice(baseOff + ch * 4, 4));
                }
                mono[f] = (float)(sum / channels);
            }
        }
        else if (format.BitsPerSample == 16)
        {
            for (int f = 0; f < frameCount; f++)
            {
                double sum = 0.0;
                int baseOff = f * frameBytes;
                for (int ch = 0; ch < channels; ch++)
                {
                    short s = BinaryPrimitives.ReadInt16LittleEndian(buffer.Slice(baseOff + ch * 2, 2));
                    sum += s / 32768.0;
                }
                mono[f] = (float)(sum / channels);
            }
        }
        else
        {
            return false;
        }

        return FeedMonoFloatSamples(mono, format.SampleRate, nowMs);
    }

    /// <summary>
    /// Returns the newest unconsumed splash cue timestamp if observed within <paramref name="maxAgeMs"/>.
    /// </summary>
    internal double? ConsumeSplashIfRecent(double? nowMs = null, double maxAgeMs = 400.0)
    {
        double currentMs = nowMs ?? _clock();
        lock (_sync)
        {
            if (!_lastSplashTimestampMs.HasValue)
                return null;
            double ts = _lastSplashTimestampMs.Value;
            if (_lastConsumedTimestampMs == ts)
                return null;
            if (currentMs - ts < 0.0 || currentMs - ts > maxAgeMs)
                return null;
            _lastConsumedTimestampMs = ts;
            return ts;
        }
    }

    private void OnDataAvailable(object? sender, WaveInEventArgs e)
    {
        if (_disposed || !_running || _captureFormat is null || e.BytesRecorded <= 0)
            return;
        FeedWaveBytes(e.Buffer.AsSpan(0, e.BytesRecorded), _captureFormat);
    }

    private void OnRecordingStopped(object? sender, StoppedEventArgs e)
    {
        if (_disposed || !ReferenceEquals(sender, _loopback))
            return;
        _running = false;
    }

    public void Dispose()
    {
        _disposed = true;
        Stop();
        lock (_sync)
        {
            if (_loopback is not null)
            {
                _loopback.DataAvailable -= OnDataAvailable;
                _loopback.RecordingStopped -= OnRecordingStopped;
                try { _loopback.Dispose(); } catch { }
                _loopback = null;
            }
        }
    }
}
