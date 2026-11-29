using System.Security.Cryptography;
using System.Text.Json;
using System.Text.Json.Serialization;
using Emgu.CV;
using Emgu.CV.Structure;

namespace ProjectMaelstrom.Utilities;

internal sealed record W101CoachBoundCard(string SubjectId, int SlotFromRight, string TemplateName, bool Enabled,
    [property: JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] double? ArtworkSimilarity = null);
internal sealed record W101CoachHandInstance(string SubjectId, bool Enabled);
internal sealed record W101CoachHandObservation(W101CoachContext Context, W101CoachHandInstance[] Instances);
internal sealed record W101CoachBindingReview(string State, W101CoachFrame? Frame, W101CoachBoundCard[] Cards,
    W101CoachHandObservation? Hand = null, W101CombatSelectionPrompt? SelectionPrompt = null);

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
        Size imageSize, string wizardOwner, string snapshot, string imageHash, long observationMs, long imageMs,
        bool allowPartial = false, bool allowHover = false, bool recordedReview = false)
    {
        static W101CoachBindingReview Withhold(string state) => new(state, null, []);
        if (observationMs < 0 || imageMs < 0 || Math.Abs(imageMs - observationMs) > MaximumPairSkewMs)
            return Withhold("frame-observation-skew");
        if (context is not { PlanningVisible: true, HandVisible: true, Controls.Length: > 0 and <= 64,
                DuelCandidates: { Status: "matched", Phase: "planning", Round: > 0, DuelId: { } duelId } duel,
                FieldCandidates: { } fields } || context.Controls.Any(control => control is null) ||
            !(recordedReview ? W101CombatRuntime.ValidReviewCandidates(context) : W101CombatRuntime.ValidCandidates(context)))
            return Withhold("planning-duel-unconfirmed");
        if (fields.Participants.Count(participant => participant.OwnerId == wizardOwner &&
                participant is { IsPlayer: true, Health: > 0, HealthHidden: false }) != 1 ||
            !duel.ParticipantOwnerIds.Contains(wizardOwner, StringComparer.Ordinal))
            return Withhold("wizard-owner-unconfirmed");
        var hasHover = imageHand.HoverPreview.HasValue;
        if (hasHover && (!allowHover || !imageHand.HoverSlotFromRight.HasValue) ||
            imageHand.State != "aligned" || imageHand.ExpectedCards is < 3 or > 12 ||
            imageHand.Cards.Length < 3 || imageHand.Cards.Length > imageHand.ExpectedCards ||
            !allowPartial && !hasHover && imageHand.Cards.Length != imageHand.ExpectedCards ||
            imageSize.Width is < 1 or > 8192 || imageSize.Height is < 1 or > 8192)
            return Withhold("full-visual-hand-unconfirmed");
        var row = ReadHandRow(context);
        if (row is null) return Withhold("hand-container-ambiguous");
        var decodedControls = fields.Cards.Select(card => card.ControlIndex).ToHashSet();
        var withheldControls = fields.Rejected.Where(card => card.Kind == "card").Select(card => card.ControlIndex).ToHashSet();
        if (row.Length != imageHand.ExpectedCards || decodedControls.Count == 0 ||
            !row.Select(control => control.Index).ToHashSet().SetEquals(decodedControls.Concat(withheldControls)) ||
            row.Select(control => control.Index).Distinct().Count() != row.Length ||
            row.Select(control => control.Name).Distinct().Count() != row.Length ||
            row.Any(control => !TryRectangle(control.RawRectangle, out _)))
            return Withhold("full-observed-hand-unconfirmed");
        if (!W101CombatSelectionPrompt.CanChoose(context) || fields.Cards.Any(card => card.SpellId == 0) ||
            fields.Cards.Select(card => card.SpellId).Distinct().Count() != decodedControls.Count)
            return Withhold("spell-instance-or-selection-unconfirmed");

        var raw = row.Select(control =>
        {
            TryRectangle(control.RawRectangle, out var bounds);
            return (Control: control, Bounds: bounds);
        }).OrderByDescending(entry => CenterX(entry.Bounds)).ToArray();
        var pixelCards = imageHand.Cards.AsEnumerable();
        if (imageHand.HoverPreview is { } hover && imageHand.HoverSlotFromRight is { } hoverSlot)
            pixelCards = pixelCards.Append(new(hoverSlot, hover));
        var pixels = pixelCards.OrderBy(card => card.SlotFromRight).ToArray();
        var imageBounds = new Rectangle(Point.Empty, imageSize);
        var hoverIndex = Array.FindIndex(pixels, card => card.SlotFromRight == imageHand.HoverSlotFromRight);
        if (hasHover && (hoverIndex < 0 || !MatchesExpandedControl(raw.Select(entry => entry.Bounds).ToArray(),
                pixels[hoverIndex].SlotFromRight)))
            return Withhold("expanded-card-unconfirmed");
        if (pixels.Select(card => card.SlotFromRight).Distinct().Count() != pixels.Length ||
            pixels.Any(card => card.SlotFromRight < 1 || card.SlotFromRight > row.Length || card.Bounds.Width <= 0 ||
                card.Bounds.Height <= 0 || !imageBounds.Contains(card.Bounds)) ||
            !SameRow(pixels.Select(card => raw[card.SlotFromRight - 1].Bounds).ToArray(),
                pixels.Select(card => card.Bounds).ToArray(), pixels[^1].SlotFromRight - pixels[0].SlotFromRight, hoverIndex,
                hasHover ? (double)imageSize.Width / W101CombatHandAnchors.ReferenceWidth : 0))
            return Withhold("card-row-geometry-disagrees");

        var cards = new List<W101CoachBoundCard>(row.Length);
        var geometry = new List<W101CoachCardRect>(row.Length);
        foreach (var pixel in pixels)
        {
            var control = raw[pixel.SlotFromRight - 1].Control;
            var candidate = fields.Cards.SingleOrDefault(card => card.ControlIndex == control.Index);
            if (candidate is null) continue; // Observed and ordered slot, with no usable spell identity.
            var subject = FormattableString.Invariant($"spell:{candidate.SpellId}");
            var enabled = control.Enabled == true && candidate.CastableCandidate && !candidate.GrayedCandidate;
            var bounds = pixel.Bounds;
            cards.Add(new(subject, pixel.SlotFromRight, candidate.TemplateName, enabled));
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
        {
            var hand = W101CombatHandPlacement.Read(image, readPrompt: true);
            var scene = tree.CombatContext;
            if (scene is not null)
                scene = scene with { ScreenPrompt = W101CombatSelectionPrompt.Pair(hand.SelectionMode, scene, owner,
                    tree.StatesObservedUtcTicks, imageUtcTicks) };
            W101CoachBindingReview BindImage(W101VisibleHand measured, bool partial = false) =>
                Bind(scene, measured, image.Size, owner, snapshot, Convert.ToHexString(imageDigest),
                    tree.ObservedUtcTicks / TimeSpan.TicksPerMillisecond, imageUtcTicks / TimeSpan.TicksPerMillisecond,
                    allowPartial: partial, allowHover: partial, recordedReview: true);
            review = BindImage(hand);
            if (review.State is "full-visual-hand-unconfirmed" or "full-observed-hand-unconfirmed" or "card-row-geometry-disagrees" &&
                scene is { } context && ReadHandRow(context) is { Length: >= 3 and <= 12 } row)
            {
                var expansive = W101CombatHandPlacement.Read(image, advisory: true, observedCount: row.Length);
                // Review can mark a visible subset when the complete backend row and its
                // spacing agree. Resolve still needs the recommended instance's own pixels.
                if (expansive.State == "aligned")
                {
                    review = BindImage(expansive, partial: true);
                    if (review.State == "bound" && scene?.ScreenPrompt is { Mode: W101CombatSelectionPrompt.Choose } &&
                        review.Cards.Length == row.Length - 1 && W101CombatHandPlacement.FindInteriorGap(image, expansive) is { } gap)
                    {
                        var complete = BindImage(expansive with { Cards = [.. expansive.Cards, gap] });
                        if (complete.State == "bound" && complete.Cards.Length == row.Length)
                            review = ConfirmSlotArtwork(image, gap, complete) ?? review;
                    }
                }
            }
            if (review.Frame is { } frame)
                review = review with { Frame = frame with { SourceUtcTicks = tree.ObservedUtcTicks } };
            if (review.State is "bound" or "full-visual-hand-unconfirmed" or "card-row-geometry-disagrees" or
                "expanded-card-unconfirmed" && scene is { } planning)
                review = review with { Hand = ReadInstances(planning, new(snapshot, owner,
                    planning.DuelCandidates!.DuelId!, planning.DuelCandidates.Round!.Value,
                    tree.ObservedUtcTicks / TimeSpan.TicksPerMillisecond)) };
            review = review with { SelectionPrompt = scene?.ScreenPrompt };
        }
        using var report = new FileStream(output, FileMode.CreateNew, FileAccess.Write, FileShare.None);
        JsonSerializer.Serialize(report, review, ReportJson);
        return review.Frame is not null;
    }

    internal static W101CoachBindingReview? ConfirmSlotArtwork(Bitmap image, W101VisibleHandCard slot, W101CoachBindingReview complete)
    {
        var pack = Path.Combine(AppContext.BaseDirectory, "Resources", "Templates", "CombatHandArt");
        if (!Directory.Exists(pack)) return null;
        using var color = image.ToImage<Bgr, byte>();
        var matches = MaelstromVision.ReadHandArtwork(color.Mat, pack, slot.Bounds);
        var card = complete.Cards.Single(c => c.SlotFromRight == slot.SlotFromRight);
        if (matches is not [var match] || !StringComparer.OrdinalIgnoreCase.Equals(match.VisualName, card.TemplateName))
            return null;
        return complete with
        {
            Cards = complete.Cards.Select(c => c == card ? c with { ArtworkSimilarity = match.Similarity } : c).ToArray()
        };
    }

    private static W101CombatUiControl[]? ReadHandRow(W101CombatUiContext context)
    {
        if (context.Controls.Where(control => control.Kind == "hand-container").ToArray() is not [{ Visible: true } hand])
            return null;
        return context.Controls.Where(control => control.Parent == hand.Index && control.Kind == "hand-descendant" &&
            control.Visible == true && control.Name.Length is >= 5 and <= 6 && control.Name.StartsWith("Card", StringComparison.Ordinal) &&
            control.Name.AsSpan(4).IndexOfAnyExceptInRange('0', '9') < 0).ToArray();
    }

    private static W101CoachHandObservation? ReadInstances(W101CombatUiContext context, W101CoachContext identity)
    {
        if (ReadHandRow(context) is not { Length: >= 3 and <= 12 } row ||
            context.FieldCandidates is not { } fields || fields.Cards.Length != row.Length ||
            !W101CombatSelectionPrompt.CanChoose(context) || fields.Cards.Any(card => card.SpellId == 0) ||
            fields.Cards.Select(card => card.SpellId).Distinct().Count() != row.Length ||
            !fields.Cards.Select(card => card.ControlIndex).ToHashSet().SetEquals(row.Select(control => control.Index)))
            return null;
        var ordered = new List<(double Center, W101CoachHandInstance Instance)>(row.Length);
        foreach (var slot in row)
        {
            if (!TryRectangle(slot.RawRectangle, out var rectangle)) return null;
            var card = fields.Cards.Single(candidate => candidate.ControlIndex == slot.Index);
            ordered.Add((CenterX(rectangle), new(FormattableString.Invariant($"spell:{card.SpellId}"),
                slot.Enabled == true && card.CastableCandidate && !card.GrayedCandidate)));
        }
        return ordered.Select(entry => entry.Center).Distinct().Count() == row.Length
            ? new(identity, ordered.OrderByDescending(entry => entry.Center).Select(entry => entry.Instance).ToArray())
            : null;
    }

    private static bool MatchesExpandedControl(Rectangle[] raw, int slot)
    {
        var width = raw.Select(card => card.Width).Order().ElementAt(raw.Length / 2);
        var height = raw.Select(card => card.Height).Order().ElementAt(raw.Length / 2);
        return raw.Select((card, index) => (card, index)).Where(entry => entry.card.Width >= width * 1.5 &&
            entry.card.Height >= height * 1.5).Select(entry => entry.index + 1).ToArray() is [var found] && found == slot;
    }

    private static bool TryRectangle(int[]? coords, out Rectangle result)
    {
        result = Rectangle.Empty;
        if (coords is not [var l, var t, var r, var b] || coords.Any(c => c is < -65536 or > 65536) ||
            l >= r || t >= b) return false;
        result = Rectangle.FromLTRB(l, t, r, b);
        return true;
    }

    private static bool SameRow(Rectangle[] raw, Rectangle[] pixels, int slotSpan, int hoverIndex, double samplingColumnWidth)
    {
        var span = CenterX(raw[0]) - CenterX(raw[^1]);
        var pixelSpan = CenterX(pixels[0]) - CenterX(pixels[^1]);
        if (span <= 0 || pixelSpan <= 0 || slotSpan <= 0) return false;
        var scale = pixelSpan / span;
        var pitch = pixelSpan / slotSpan;
        var anchor = hoverIndex == 0 ? 1 : 0;
        for (var i = 0; i < raw.Length; i++)
        {
            var expected = CenterX(pixels[0]) + (CenterX(raw[i]) - CenterX(raw[0])) * scale;
            var verticalMatches = hoverIndex < 0
                ? Math.Abs(raw[i].Top - raw[0].Top) <= raw[0].Height * .12 &&
                  Math.Abs(pixels[i].Top - pixels[0].Top) <= pixels[0].Height * .20
                : Math.Abs(pixels[i].Top - pixels[anchor].Top - (raw[i].Top - raw[anchor].Top) * scale) <= pixels[anchor].Height * .24;
            // Advisory hover edges are measured on the normalized image and projected
            // back to the source. Allow one normalized column for that quantization.
            if (Math.Abs(expected - CenterX(pixels[i])) > pitch * .15 + samplingColumnWidth ||
                !verticalMatches ||
                pixels[i].Height / (raw[i].Height * scale) is < .72 or > 1.32 ||
                pixels[i].Width / (raw[i].Width * scale) is < .72 or > 1.32 ||
                i > 0 && CenterX(raw[i - 1]) - CenterX(raw[i]) <= 0)
                return false;
        }
        return true;
    }

    private static double CenterX(Rectangle rectangle) => rectangle.Left + rectangle.Width / 2d;
}
