using System.Drawing.Imaging;
using System.Net.Http.Json;
using System.Text.Json;

namespace ProjectMaelstrom.Vision;

internal sealed record VlmGroundingResponse(
    string Model,
    string ResponseText,
    PointF? NormalizedPoint,
    string? Label,
    double DurationMs);

/// <summary>
/// Tier 3 local VLM client (Ollama) for zero-shot desktop-use and MMORPG UI grounding
/// (e.g. <c>qwen2.5vl:3b</c>, <c>qwen2.5vl:7b</c>, or <c>ui-tars</c>) when Tier 1/2
/// anchors and OCR do not already know the screen layout.
/// </summary>
internal sealed class MaelstromVisionVlm
{
    internal const string DefaultEndpoint = "http://127.0.0.1:11434/api/generate";
    internal string Model { get; }
    internal string Endpoint { get; }

    internal MaelstromVisionVlm(string model = "qwen2.5vl:3b", string endpoint = DefaultEndpoint)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(model);
        ArgumentException.ThrowIfNullOrWhiteSpace(endpoint);
        Model = model;
        Endpoint = endpoint;
    }

    internal async Task<VlmGroundingResponse> QueryFrameAsync(
        Bitmap frame,
        string prompt,
        Rectangle? roi = null,
        CancellationToken token = default)
    {
        ArgumentNullException.ThrowIfNull(frame);
        ArgumentException.ThrowIfNullOrWhiteSpace(prompt);

        var sw = System.Diagnostics.Stopwatch.StartNew();
        var region = roi is { } r
            ? Rectangle.Intersect(r, new Rectangle(0, 0, frame.Width, frame.Height))
            : new Rectangle(0, 0, frame.Width, frame.Height);

        using var cropped = region.Size != frame.Size && region.Width >= 2 && region.Height >= 2
            ? frame.Clone(region, frame.PixelFormat)
            : null;
        using var encoded = new MemoryStream();
        (cropped ?? frame).Save(encoded, ImageFormat.Png);

        using var handler = new HttpClientHandler { UseProxy = false, AllowAutoRedirect = false };
        using var client = new HttpClient(handler) { Timeout = TimeSpan.FromSeconds(45) };
        using var response = await client.PostAsJsonAsync(Endpoint, new
        {
            model = Model,
            prompt,
            images = new[] { Convert.ToBase64String(encoded.ToArray()) },
            stream = false,
            options = new { temperature = 0, num_predict = 128 }
        }, token).ConfigureAwait(false);

        response.EnsureSuccessStatusCode();
        using var json = await JsonDocument.ParseAsync(await response.Content.ReadAsStreamAsync(token).ConfigureAwait(false), cancellationToken: token).ConfigureAwait(false);
        string raw = json.RootElement.TryGetProperty("response", out var resp) ? resp.GetString() ?? string.Empty : string.Empty;

        var parsedPoint = TryParseNormalizedPoint(raw);
        return new VlmGroundingResponse(
            Model: Model,
            ResponseText: raw.Trim(),
            NormalizedPoint: parsedPoint,
            Label: null,
            DurationMs: Math.Round(sw.Elapsed.TotalMilliseconds, 3));
    }

    /// <summary>
    /// Parses a normalized <c>{"x": 0.5, "y": 0.5}</c> or <c>(0.5, 0.5)</c> coordinate from VLM output.
    /// </summary>
    internal static PointF? TryParseNormalizedPoint(string? text)
    {
        if (string.IsNullOrWhiteSpace(text)) return null;
        try
        {
            var start = text.IndexOf('{');
            var end = text.LastIndexOf('}');
            if (start >= 0 && end > start)
            {
                using var doc = JsonDocument.Parse(text[start..(end + 1)]);
                if (doc.RootElement.TryGetProperty("x", out var xEl) &&
                    doc.RootElement.TryGetProperty("y", out var yEl) &&
                    xEl.TryGetSingle(out var x) &&
                    yEl.TryGetSingle(out var y) &&
                    x is >= 0f and <= 1f && y is >= 0f and <= 1f)
                {
                    return new PointF(x, y);
                }
            }
        }
        catch (JsonException) { }
        return null;
    }
}
