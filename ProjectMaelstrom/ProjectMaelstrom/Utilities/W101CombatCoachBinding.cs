using System.Security.Cryptography;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal sealed record W101CoachBoundCard(string SubjectId, int SlotFromRight, string TemplateName, bool Enabled);
internal sealed record W101CoachBindingReview(string State, W101CoachFrame? Frame, W101CoachBoundCard[] Cards);

/// <summary>Pairs one visual hand with one combat observation for advisory rendering.
/// The game can use the same template in several slots, so the bind uses its observed spell instance.</summary>
internal static class W101CombatCoachBinding
{
    private const int MaximumPairSkewMs = 150;
    private static readonly JsonSerializerOptions ReportJson = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        WriteIndented = true
    };

    private sealed record Tree(string Kind, bool Complete, long ObservedUtcTicks, long StatesObservedUtcTicks,
        W101CombatUiContext? CombatContext);

    internal static W101CoachBindingReview Bind(W101CombatUiContext? context, W101VisibleHand imageHand,
        Size imageSize, string wizardOwner, string snapshot, string imageHash, long observationMs, long imageMs)
    {
        static W101CoachBindingReview Withhold(string state) => new(state, null, []);
        if (observationMs < 0 || imageMs < 0 || Math.Abs(imageMs - observationMs) > MaximumPairSkewMs)
            return Withhold("frame-observation-skew");
        if (context is not { PlanningVisible: true, HandVisible: true, Controls.Length: > 0 and <= 64,
                DuelCandidates: { Status: "matched", Phase: "planning", Round: > 0, DuelId: { } duelId } duel,
                FieldCandidates: { } fields } || context.Controls.Any(control => control is null) ||
            !W101CombatRuntime.ValidCandidates(context))
            return Withhold("planning-duel-unconfirmed");
        if (fields.Participants.Count(participant => participant.OwnerId == wizardOwner &&
                participant is { IsPlayer: true, Health: > 0, HealthHidden: false }) != 1 ||
            !duel.ParticipantOwnerIds.Contains(wizardOwner, StringComparer.Ordinal))
            return Withhold("wizard-owner-unconfirmed");
        if (imageHand.State != "aligned" || imageHand.ExpectedCards is < 3 or > 12 ||
            imageHand.Cards.Length != imageHand.ExpectedCards ||
            imageSize.Width is < 1 or > 8192 || imageSize.Height is < 1 or > 8192)
            return Withhold("full-visual-hand-unconfirmed");
        if (context.Controls.Where(control => control.Kind == "hand-container").ToArray() is not [{ Visible: true } hand])
            return Withhold("hand-container-ambiguous");

        var row = context.Controls.Where(control => control.Parent == hand.Index &&
            control.Kind == "hand-descendant" && control.Visible == true &&
            control.Name.Length is >= 5 and <= 6 && control.Name.StartsWith("Card", StringComparison.Ordinal) &&
            control.Name.AsSpan(4).IndexOfAnyExceptInRange('0', '9') < 0).ToArray();
        var decodedControls = fields.Cards.Select(card => card.ControlIndex).ToHashSet();
        var withheldControls = fields.Rejected.Where(card => card.Kind == "card").Select(card => card.ControlIndex).ToHashSet();
        if (row.Length != imageHand.ExpectedCards || decodedControls.Count == 0 ||
            !row.Select(control => control.Index).ToHashSet().SetEquals(decodedControls.Concat(withheldControls)) ||
            row.Select(control => control.Index).Distinct().Count() != row.Length ||
            row.Select(control => control.Name).Distinct().Count() != row.Length ||
            row.Any(control => !TryRectangle(control.RawRectangle, out _)))
            return Withhold("full-observed-hand-unconfirmed");
        if (fields.Cards.Any(card => card.SpellId == 0 || card.CheckedCandidate != false) ||
            fields.Cards.Select(card => card.SpellId).Distinct().Count() != decodedControls.Count)
            return Withhold("spell-instance-or-selection-unconfirmed");

        var raw = row.Select(control =>
        {
            TryRectangle(control.RawRectangle, out var bounds);
            return (Control: control, Bounds: bounds);
        }).OrderByDescending(entry => CenterX(entry.Bounds)).ToArray();
        var pixels = imageHand.Cards.OrderBy(card => card.SlotFromRight).ToArray();
        var imageBounds = new Rectangle(Point.Empty, imageSize);
        if (pixels.Where((card, index) => card.SlotFromRight != index + 1 || card.Bounds.Width <= 0 ||
                card.Bounds.Height <= 0 || !imageBounds.Contains(card.Bounds)).Any() ||
            !SameRow(raw.Select(entry => entry.Bounds).ToArray(), pixels.Select(card => card.Bounds).ToArray()))
            return Withhold("card-row-geometry-disagrees");

        var cards = new List<W101CoachBoundCard>(row.Length);
        var geometry = new List<W101CoachCardRect>(row.Length);
        for (var i = 0; i < raw.Length; i++)
        {
            var control = raw[i].Control;
            var candidate = fields.Cards.SingleOrDefault(card => card.ControlIndex == control.Index);
            if (candidate is null) continue; // Observed and ordered slot, with no usable spell identity.
            var subject = FormattableString.Invariant($"spell:{candidate.SpellId}");
            var enabled = control.Enabled == true && candidate.CastableCandidate && !candidate.GrayedCandidate;
            var bounds = pixels[i].Bounds;
            cards.Add(new(subject, pixels[i].SlotFromRight, candidate.TemplateName, enabled));
            geometry.Add(new(subject, enabled, new RectangleF(
                (float)bounds.X / imageSize.Width, (float)bounds.Y / imageSize.Height,
                (float)bounds.Width / imageSize.Width, (float)bounds.Height / imageSize.Height)));
        }
        var binding = new W101CoachFrame(1, new(snapshot, wizardOwner, duelId, duel.Round!.Value, observationMs),
            Math.Max(observationMs, imageMs), wizardOwner, true, false, imageSize.Width, imageSize.Height,
            imageHash, geometry.ToArray());
        return new("bound", binding, cards.ToArray());
    }

    internal static bool Review(string treePath, string imagePath, string owner, long imageUtcTicks, string output)
    {
        var treeBytes = GameExperiments.BoundedBytes(treePath, 2_000_000);
        var tree = JsonSerializer.Deserialize<Tree>(treeBytes, WizwalkerOperation.Json);
        using var encoded = File.OpenRead(imagePath);
        if (encoded.Length is <= 0 or > 64 * 1024 * 1024)
            throw new InvalidDataException("Invalid paired combat image size.");
        var imageDigest = SHA256.HashData(encoded);
        var snapshot = Convert.ToHexString(SHA256.HashData(SHA256.HashData(treeBytes).Concat(imageDigest).ToArray()));
        encoded.Position = 0;
        using var image = new Bitmap(encoded);
        if (image.Width is < 1 or > 8192 || image.Height is < 1 or > 8192)
            throw new InvalidDataException("Invalid paired combat image dimensions.");
        W101CoachBindingReview review;
        if (tree is not { Kind: "tree", Complete: true, ObservedUtcTicks: > 0, StatesObservedUtcTicks: > 0 } ||
            tree.StatesObservedUtcTicks > tree.ObservedUtcTicks || imageUtcTicks <= 0 || imageUtcTicks > DateTime.MaxValue.Ticks ||
            tree.ObservedUtcTicks > DateTime.MaxValue.Ticks)
            review = new("incomplete-recorded-tree", null, []);
        else
            review = Bind(tree.CombatContext, W101CombatHandPlacement.Read(image), image.Size, owner, snapshot,
                Convert.ToHexString(imageDigest), tree.ObservedUtcTicks / TimeSpan.TicksPerMillisecond,
                imageUtcTicks / TimeSpan.TicksPerMillisecond);
        using var report = new FileStream(output, FileMode.CreateNew, FileAccess.Write, FileShare.None);
        JsonSerializer.Serialize(report, review, ReportJson);
        return review.Frame is not null;
    }

    private static bool TryRectangle(int[]? coords, out Rectangle result)
    {
        result = Rectangle.Empty;
        if (coords is not [var l, var t, var r, var b] || coords.Any(c => c is < -65536 or > 65536) ||
            l >= r || t >= b) return false;
        result = Rectangle.FromLTRB(l, t, r, b);
        return true;
    }

    private static bool SameRow(Rectangle[] raw, Rectangle[] pixels)
    {
        var span = CenterX(raw[0]) - CenterX(raw[^1]);
        var pixelSpan = CenterX(pixels[0]) - CenterX(pixels[^1]);
        if (span <= 0 || pixelSpan <= 0) return false;
        var scale = pixelSpan / span;
        var pitch = pixelSpan / (raw.Length - 1);
        for (var i = 0; i < raw.Length; i++)
        {
            var expected = CenterX(pixels[0]) + (CenterX(raw[i]) - CenterX(raw[0])) * scale;
            if (Math.Abs(expected - CenterX(pixels[i])) > pitch * .15 ||
                Math.Abs(raw[i].Top - raw[0].Top) > raw[0].Height * .12 ||
                pixels[i].Height / (raw[i].Height * scale) is < .72 or > 1.32 ||
                pixels[i].Width / (raw[i].Width * scale) is < .72 or > 1.32 ||
                Math.Abs(pixels[i].Top - pixels[0].Top) > pixels[0].Height * .20 ||
                i > 0 && CenterX(raw[i - 1]) - CenterX(raw[i]) <= 0)
                return false;
        }
        return true;
    }

    private static double CenterX(Rectangle rectangle) => rectangle.Left + rectangle.Width / 2d;
}
