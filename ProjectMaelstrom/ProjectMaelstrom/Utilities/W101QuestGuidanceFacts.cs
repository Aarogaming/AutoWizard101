using System.Text.Json;
using Emgu.CV;
using Emgu.CV.CvEnum;
using Emgu.CV.Structure;
using Emgu.CV.Util;
using ProjectMaelstrom.Data;

namespace ProjectMaelstrom.Utilities;

internal static class W101QuestGuidanceFacts
{
    internal const string Distance = "quest.guide_arrow_distance";
    internal const string ScreenAngle = "quest.guide_arrow_screen_rad";

    // Keep the observed location, nearby prompt and quest destination independently addressable.
    internal static void AddContext(W101UiTreeResult reading, Dictionary<string, JsonElement> facts)
    {
        if (reading.Status != "observed" || reading.Loading != false || !reading.CleanupConfirmed || !reading.HookRestored)
            return;
        if (W101LiveProgressionBindings.ExtractZoneName(reading) is { } area)
            facts["area"] = JsonSerializer.SerializeToElement(area);
        if (reading.CombatContext?.HandVisible is bool hand)
            facts["combat.hand_visible"] = JsonSerializer.SerializeToElement(hand);
        if (reading.CombatContext?.PlanningVisible is bool planning)
            facts["combat.planning_visible"] = JsonSerializer.SerializeToElement(planning);
        if (reading.StableStates.GetValueOrDefault("interactionPrompt") == true &&
            reading.States.GetValueOrDefault("interactionPrompt") == true &&
            reading.StableInteractionTitle is { Length: > 0 } title && title == reading.InteractionTitle)
            facts["ui.interactionTitle"] = JsonSerializer.SerializeToElement(title);
        if (reading.StableQuestContext?.ObjectiveText is not { Length: > 0 } objective) return;
        facts["quest.objective"] = JsonSerializer.SerializeToElement(objective);
        var intent = W101QuestIntent.Parse(objective);
        if (!intent.IsRecognized) return;
        facts["quest.action"] = JsonSerializer.SerializeToElement(intent.Action.ToString());
        facts["quest.area"] = JsonSerializer.SerializeToElement(intent.Area);
        facts["quest.target"] = JsonSerializer.SerializeToElement(intent.Target);
    }

    internal static int? Publish(W101UiTreeResult reading, Dictionary<string, JsonElement> facts)
    {
        if (reading.Status != "observed" || !reading.CleanupConfirmed || !reading.HookRestored ||
            reading.Loading != false || reading.StatesObservedUtcTicks <= 0 ||
            reading.QuestGuideObservedUtcTicks != reading.StatesObservedUtcTicks ||
            string.IsNullOrWhiteSpace(reading.StableQuestContext?.ObjectiveText) ||
            reading.StableQuestContext.ObjectiveText != reading.QuestContext?.ObjectiveText)
            return null;

        var visual = reading.QuestArrowVisual;
        if (visual is not null && visual.ObservedUtcTicks >= reading.StatesObservedUtcTicks &&
            visual.ObservedUtcTicks - reading.StatesObservedUtcTicks <= TimeSpan.TicksPerSecond * 2 &&
            double.IsFinite(visual.ScreenRadians) && Math.Abs(visual.ScreenRadians) <= Math.PI)
            facts[ScreenAngle] = JsonSerializer.SerializeToElement(visual.ScreenRadians);
        else visual = null;
        var distance = reading.QuestGuideDistance ?? visual?.OcrDistance;
        if (distance is not (>= 0 and <= 999999)) return null;
        facts[Distance] = JsonSerializer.SerializeToElement(distance.Value);
        facts["quest.guide_arrow_distance_source"] = JsonSerializer.SerializeToElement(
            reading.QuestGuideDistance.HasValue ? "ui-tree" : "ocr");
        return distance;
    }

    // Other signals can refresh a borrow without refreshing its quest facts.
    internal static bool Fresh(DataBorrow borrow, long now)
    {
        if (borrow.Loading || borrow.LatestFactsEpoch != borrow.TransitionEpoch || borrow.LatestFacts is not { } facts) return false;
        var age = now - facts.ObservedUtc.Ticks;
        return age >= 0 && age <= TimeSpan.FromMilliseconds(borrow.MaxStalenessMs).Ticks;
    }
}

/// <summary>Relative screen direction, clockwise from up. Kept separate from a world bearing.</summary>
internal sealed record W101QuestArrowVisual(long ObservedUtcTicks, double ScreenRadians, int? OcrDistance)
{
    internal static async Task<W101QuestArrowVisual?> ReadAsync(Bitmap frame, long ticks, bool needDistance, CancellationToken token)
    {
        var area = Rectangle.FromLTRB((int)(frame.Width * .455), (int)(frame.Height * .86),
            (int)(frame.Width * .545), (int)(frame.Height * .935));
        if (area.Width < 10 || area.Height < 10) return null;
        using var crop = frame.Clone(area, frame.PixelFormat);
        using var bgr = crop.ToImage<Bgr, byte>();
        using var hsv = bgr.Convert<Hsv, byte>();
        using var mask = hsv.InRange(new Hsv(20, 125, 65), new Hsv(40, 255, 255));
        using var contours = new VectorOfVectorOfPoint();
        CvInvoke.FindContours(mask, contours, null, RetrType.External, ChainApproxMethod.ChainApproxSimple);
        double? angle = null;
        Rectangle arrow = default;
        for (int i = 0; i < contours.Size; i++)
        {
            using var contour = contours[i];
            var fraction = CvInvoke.ContourArea(contour) / (area.Width * area.Height);
            if (fraction is <= .07 or >= .45) continue;
            using var poly = new VectorOfPoint();
            CvInvoke.ApproxPolyDP(contour, poly, .023 * CvInvoke.ArcLength(contour, true), true);
            if (poly.Size != 7) continue;
            var points = poly.ToArray();
            var turns = new int[7];
            for (int j = 0; j < 7; j++)
            {
                var a = points[(j + 6) % 7];
                var b = points[j];
                var c = points[(j + 1) % 7];
                turns[j] = Math.Sign((b.X - a.X) * (c.Y - b.Y) - (b.Y - a.Y) * (c.X - b.X));
            }
            int orientation = Math.Sign(turns.Sum());
            if (orientation == 0 || turns.Count(t => t == -orientation) != 2) continue;
            for (int j = 0; j < 7; j++)
            {
                if (turns[j] != -orientation || turns[(j + 4) % 7] != -orientation) continue;
                if (angle.HasValue) return null;
                var tip = points[(j + 2) % 7];
                var other = points[(j + 4) % 7];
                angle = Math.Atan2(2 * tip.X - points[j].X - other.X, points[j].Y + other.Y - 2 * tip.Y);
                arrow = CvInvoke.BoundingRectangle(contour);
            }
        }
        if (angle is null) return null;
        int? distance = null;
        if (needDistance)
        {
            var words = await MaelstromVision.ReadTextRegionAsync(crop, arrow, 3, token).ConfigureAwait(false);
            if (words.Count == 1 && words[0].Text.Length is > 0 and <= 6 &&
                words[0].Text.All(char.IsAsciiDigit) && int.TryParse(words[0].Text, out var parsed)) distance = parsed;
        }
        return new(ticks, angle.Value, distance);
    }
}
