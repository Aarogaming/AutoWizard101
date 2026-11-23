using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Security.Cryptography;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal sealed record W101CoachContext(string SnapshotId, string WizardId, string EncounterId, int Round, long ObservedMs);
internal sealed record W101CoachTarget(string Kind, string? SubjectId = null);
internal sealed record W101CoachSuggestion(W101CoachContext Context, string ActorSubjectId, string CardSubjectId,
    W101CoachTarget? Target = null);
internal sealed record W101CoachResult(int SchemaVersion, W101CoachSuggestion? Suggestion);
internal sealed record W101CoachCardRect(string SubjectId, bool Enabled, RectangleF ClientFraction);
internal sealed record W101CoachFrame(int SchemaVersion, W101CoachContext Context, long NowMs, string ActorSubjectId,
    bool Planning, bool CardSelected, int ClientWidth, int ClientHeight, string FrameSha256, W101CoachCardRect[] Cards);

/// <summary>Read-only highlight for a recommendation tied to one confirmed client frame.
/// The source layout coordinates from the UI-tree observer are not client fractions.</summary>
internal static class W101CombatShimmer
{
    private const int MaximumJsonBytes = 65536;
    private static readonly JsonSerializerOptions Json = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        RespectRequiredConstructorParameters = true
    };

    internal static RectangleF? Resolve(W101CoachResult result, W101CoachFrame frame)
    {
        if (result is not { SchemaVersion: 1, Suggestion: { Context: { } context } suggestion } ||
            frame is not { SchemaVersion: 1, Planning: true, CardSelected: false, Cards.Length: > 0 and <= 16 } ||
            context != frame.Context || context.Round < 1 || !Token(context.SnapshotId) || !Token(context.EncounterId) ||
            !Token(context.WizardId) || context.ObservedMs < 0 || frame.NowMs < context.ObservedMs ||
            frame.NowMs - context.ObservedMs > 1500 || !Token(frame.ActorSubjectId) ||
            suggestion.ActorSubjectId != frame.ActorSubjectId || !Token(suggestion.CardSubjectId) ||
            frame.ClientWidth is < 1 or > 8192 || frame.ClientHeight is < 1 or > 8192)
            return null;

        var matches = frame.Cards.Where(card => card?.SubjectId == suggestion.CardSubjectId).ToArray();
        if (matches is not [{ Enabled: true, ClientFraction: var bounds }] ||
            !float.IsFinite(bounds.Left) || !float.IsFinite(bounds.Top) || !float.IsFinite(bounds.Right) || !float.IsFinite(bounds.Bottom) ||
            bounds.Left < 0 || bounds.Top < 0 || bounds.Right > 1 || bounds.Bottom > 1 || bounds.Width <= 0 || bounds.Height <= 0)
            return null;

        return new RectangleF(bounds.X * frame.ClientWidth, bounds.Y * frame.ClientHeight,
            bounds.Width * frame.ClientWidth, bounds.Height * frame.ClientHeight);
    }

    internal static void Draw(Graphics graphics, RectangleF card, float sheen)
    {
        var width = Math.Clamp(card.Width / 24, 1.5f, 5);
        graphics.SmoothingMode = SmoothingMode.AntiAlias;
        using var halo = new Pen(Color.FromArgb(128, 218, 144, 25), width * 3) { LineJoin = LineJoin.Round };
        using var gradient = new LinearGradientBrush(card, Color.FromArgb(197, 118, 25), Color.FromArgb(255, 213, 98), 35);
        gradient.InterpolationColors = new ColorBlend
        {
            Colors = [Color.Goldenrod, Color.FromArgb(255, 251, 194), Color.FromArgb(235, 170, 51)],
            Positions = [0, Math.Clamp(sheen, .12f, .88f), 1]
        };
        using var edge = new Pen(gradient, width) { LineJoin = LineJoin.Round };
        graphics.DrawRectangle(halo, card.X, card.Y, card.Width, card.Height);
        graphics.DrawRectangle(edge, card.X, card.Y, card.Width, card.Height);
    }

    /// <summary>Render a previously reviewed frame without opening the game or sending input.</summary>
    internal static void Preview(string suggestionPath, string framePath, string imagePath, string outputPath)
    {
        var suggestion = Read<W101CoachResult>(suggestionPath);
        var frame = ReadFrame(framePath);
        using var image = File.OpenRead(imagePath);
        if (image.Length is <= 0 or > 64 * 1024 * 1024 || frame.FrameSha256 is not { Length: 64 } ||
            !Convert.ToHexString(SHA256.HashData(image)).Equals(frame.FrameSha256, StringComparison.OrdinalIgnoreCase))
            throw new InvalidDataException("The image differs from the reviewed client capture.");
        image.Position = 0;
        using var source = new Bitmap(image);
        if (source.Size != new Size(frame.ClientWidth, frame.ClientHeight))
            throw new InvalidDataException("The reviewed frame geometry differs from the image size.");
        using var preview = new Bitmap(source);
        if (Resolve(suggestion, frame) is { } bounds)
        {
            using var graphics = Graphics.FromImage(preview);
            Draw(graphics, bounds, .52f);
        }
        using var output = new FileStream(outputPath, FileMode.CreateNew, FileAccess.Write, FileShare.None);
        preview.Save(output, ImageFormat.Png);
    }

    private static W101CoachFrame ReadFrame(string path)
    {
        using var document = Read<JsonDocument>(path);
        var root = document.RootElement;
        var frame = root;
        if (root.TryGetProperty("frame", out var paired))
        {
            if (!root.TryGetProperty("state", out var state) || state.GetString() != "bound" || paired.ValueKind != JsonValueKind.Object)
                throw new InvalidDataException("The paired observation has no verified hand binding.");
            frame = paired;
        }
        return frame.Deserialize<W101CoachFrame>(Json) ?? throw new InvalidDataException("Missing combat coach frame.");
    }

    private static T Read<T>(string path) where T : class
    {
        using var source = File.OpenRead(path);
        if (source.Length is <= 0 or > MaximumJsonBytes) throw new InvalidDataException("Invalid combat coach file length.");
        var contents = new byte[(int)source.Length];
        source.ReadExactly(contents);
        return JsonSerializer.Deserialize<T>(contents, Json) ?? throw new InvalidDataException("Missing combat coach record.");
    }

    private static bool Token(string? value) => value is { Length: > 0 and <= 128 } &&
        !string.IsNullOrWhiteSpace(value) && !value.Any(char.IsControl);
}
