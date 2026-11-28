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
    bool Planning, bool CardSelected, int ClientWidth, int ClientHeight, string FrameSha256, W101CoachCardRect[] Cards,
    long? SourceUtcTicks = null);

/// <summary>Translate one Rust forecast only when its original observation matches the trusted consumer.</summary>
internal static class W101CombatPrediction
{
    internal static W101CoachResult? Decode(JsonElement forecast, W101CoachContext expected, long sourceUtcTicks)
    {
        if (expected.Round < 1 || string.IsNullOrWhiteSpace(expected.SnapshotId) ||
            expected.ObservedMs != sourceUtcTicks / TimeSpan.TicksPerMillisecond)
            return null;
        var play = DecodeObservedPlay(forecast, expected.WizardId, expected.EncounterId, expected.Round, sourceUtcTicks);
        return play is { } bound
            ? new(1, new(expected, expected.WizardId, FormattableString.Invariant($"spell:{bound.Instance}"), bound.Target))
            : null;
    }

    // An unnumbered saved hand can bind a proposal without producing a numbered turn or coach frame.
    internal static (uint Instance, W101CoachTarget Target)? DecodeObservedPlay(JsonElement forecast,
        string wizard, string encounter, int? round, long sourceUtcTicks)
    {
        static JsonElement Field(JsonElement value, string name) =>
            value.ValueKind == JsonValueKind.Object && value.TryGetProperty(name, out var field) ? field : default;
        static string? Text(JsonElement value, string name) =>
            Field(value, name) is { ValueKind: JsonValueKind.String } field ? field.GetString() : null;
        static long Number(JsonElement value, string name) =>
            Field(value, name) is { ValueKind: JsonValueKind.Number } field && field.TryGetInt64(out var number) ? number : -1;
        bool MatchesRound(JsonElement source) => round.HasValue
            ? Number(source, "round") == round.Value : Field(source, "round").ValueKind == JsonValueKind.Null;

        var basis = Field(forecast, "basis");
        var coach = Field(forecast, "coach");
        var context = Field(coach, "context");
        var proposal = Field(forecast, "proposal");
        var target = Field(proposal, "target");
        var instance = Number(proposal, "instanceId");
        if (Text(forecast, "support") != "base-model-advisory" || sourceUtcTicks <= 0 || round is <= 0 ||
            string.IsNullOrWhiteSpace(wizard) || string.IsNullOrWhiteSpace(encounter) ||
            Text(basis, "observedUtcTicks") != sourceUtcTicks.ToString(System.Globalization.CultureInfo.InvariantCulture) ||
            Text(basis, "duelId") != encounter || Text(basis, "wizard") != wizard || !MatchesRound(basis) ||
            Text(context, "snapshot_id") != FormattableString.Invariant($"{encounter}-{sourceUtcTicks}") ||
            Text(context, "encounter_id") != encounter || Text(context, "wizard_id") != wizard ||
            Number(context, "observed_ms") != sourceUtcTicks / TimeSpan.TicksPerMillisecond || !MatchesRound(context) ||
            Text(coach, "actorSubjectId") != wizard || instance is <= 0 or > uint.MaxValue ||
            Text(coach, "cardSubjectId") != FormattableString.Invariant($"spell:{instance}"))
            return null;
        var subject = Text(target, "subject");
        W101CoachTarget? destination = Text(target, "kind") switch
        {
            "self" when subject == wizard => new("caster", subject),
            "enemy" when !string.IsNullOrWhiteSpace(subject) && subject != wizard => new("enemy", subject),
            "all-enemies" when subject == null && Field(target, "subjects") is { ValueKind: JsonValueKind.Array } enemies &&
                enemies.GetArrayLength() is > 0 and <= 4 && enemies.EnumerateArray().All(e =>
                    e.ValueKind == JsonValueKind.String && !string.IsNullOrWhiteSpace(e.GetString()) && e.GetString() != wizard)
                && enemies.EnumerateArray().Select(e => e.GetString()).Distinct().Count() == enemies.GetArrayLength() => new("all_enemies"),
            _ => null
        };
        return destination == null ? null : ((uint)instance, destination);
    }
}

/// <summary>Read-only arrow for a recommendation tied to one confirmed client frame.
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

    internal static Rectangle ArrowBounds(RectangleF card, Size client)
    {
        var width = Math.Clamp((int)MathF.Round(client.Height * .036f), 14, 56);
        var height = (int)MathF.Round(width * .55f);
        var gap = Math.Max(3, width / 12);
        var center = (int)MathF.Round(card.X + card.Width / 2);
        var arrow = new Rectangle(center - width / 2, (int)MathF.Floor(card.Top) - gap - height, width, height);
        return new Rectangle(Point.Empty, client).Contains(arrow) ? arrow : Rectangle.Empty;
    }

    internal static void Draw(Graphics graphics, Rectangle arrow)
    {
        if (arrow.IsEmpty) return;
        PointF PointAt(float x, float y) => new(arrow.Left + x * arrow.Width, arrow.Top + y * arrow.Height);
        PointF[] points = [PointAt(.33f, .08f), PointAt(.67f, .08f), PointAt(.67f, .46f), PointAt(.90f, .46f),
            PointAt(.50f, .91f), PointAt(.10f, .46f), PointAt(.33f, .46f)];
        using var gold = new LinearGradientBrush(arrow, Color.FromArgb(255, 245, 179), Color.FromArgb(164, 86, 28),
            LinearGradientMode.Vertical)
        {
            InterpolationColors = new ColorBlend
            {
                Colors = [Color.FromArgb(255, 245, 179), Color.FromArgb(241, 185, 72), Color.FromArgb(191, 114, 31),
                    Color.FromArgb(255, 222, 113), Color.FromArgb(164, 86, 28)],
                Positions = [0, .31f, .54f, .82f, 1]
            }
        };
        using var outline = new Pen(Color.FromArgb(61, 31, 20), Math.Max(1, arrow.Height / 12f)) { LineJoin = LineJoin.Round };
        graphics.FillPolygon(gold, points);
        graphics.DrawPolygon(outline, points);
        if (arrow.Height >= 18)
        {
            PointF[] gem = [PointAt(.50f, .13f), PointAt(.57f, .28f), PointAt(.50f, .43f), PointAt(.43f, .28f)];
            using var amethyst = new SolidBrush(Color.FromArgb(119, 57, 148));
            using var facet = new SolidBrush(Color.FromArgb(224, 174, 245));
            graphics.FillPolygon(amethyst, gem);
            graphics.FillPolygon(facet, [gem[0], PointAt(.50f, .28f), gem[3]]);
        }
    }

    /// <summary>Render a previously reviewed frame without opening the game or sending input.</summary>
    internal static void Preview(string suggestionPath, string framePath, string imagePath, string outputPath)
    {
        var frame = ReadFrame(framePath);
        using var advice = Read<JsonDocument>(suggestionPath);
        var suggestion = advice.RootElement.TryGetProperty("support", out _)
            ? W101CombatPrediction.Decode(advice.RootElement, frame.Context, frame.SourceUtcTicks ?? 0)
            : advice.RootElement.Deserialize<W101CoachResult>(Json);
        using var image = File.OpenRead(imagePath);
        if (image.Length is <= 0 or > 64 * 1024 * 1024 || frame.FrameSha256 is not { Length: 64 } ||
            !Convert.ToHexString(SHA256.HashData(image)).Equals(frame.FrameSha256, StringComparison.OrdinalIgnoreCase))
            throw new InvalidDataException("The image differs from the reviewed client capture.");
        image.Position = 0;
        using var source = new Bitmap(image);
        if (source.Size != new Size(frame.ClientWidth, frame.ClientHeight))
            throw new InvalidDataException("The reviewed frame geometry differs from the image size.");
        using var preview = new Bitmap(source);
        if (suggestion != null && Resolve(suggestion, frame) is { } bounds)
        {
            using var graphics = Graphics.FromImage(preview);
            Draw(graphics, ArrowBounds(bounds, preview.Size));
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
