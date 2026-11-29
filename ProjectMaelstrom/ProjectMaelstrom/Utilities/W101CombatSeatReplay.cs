using System.Globalization;

namespace ProjectMaelstrom.Utilities;

internal sealed record W101CombatVisualSeat(string SeatId, W101CombatControlRole Role, string Name,
    Point Anchor, int Health, int MaximumHealth);

internal sealed record W101CombatSeatBinding(string SubjectId, W101CombatControlRole Role, int SnapshotControlIndex,
    int Health, int MaximumHealth);

/// <summary>Pairs independently labeled HUD seats with a recorded planning tree.
/// A subject identifies a seat within the reviewed encounter. It grants no live
/// identity, click geometry or casting authority.</summary>
internal static class W101CombatSeatReplay
{
    internal static W101CombatSeatBinding[]? Bind(W101CombatUiContext tree, string encounterId, string wizardName,
        Rectangle imageClient, double imageMs, double treeMs, IReadOnlyList<W101CombatVisualSeat> visualSeats)
    {
        if (!Token(encounterId) || string.IsNullOrWhiteSpace(wizardName) || imageClient.Width <= 0 || imageClient.Height <= 0 ||
            !double.IsFinite(imageMs) || !double.IsFinite(treeMs) || imageMs < 0 || treeMs < 0 || Math.Abs(imageMs - treeMs) > 500 ||
            tree is not { SchemaVersion: 1, Qualification: "structural-unqualified", GeometrySpace: "raw-layout-unqualified",
                MetadataQualified: false, CastabilityKnown: false, PlanningVisible: true, HandVisible: true, Controls.Length: <= 64 } ||
            visualSeats.Count is < 2 or > 5 || visualSeats.Any(seat => seat is null) ||
            tree.Controls.Any(control => control is null) || visualSeats.Count(seat => seat.Role == W101CombatControlRole.Self) != 1)
            return null;

        var plans = tree.Controls.Where(control => control.Kind == "planning-container" && control.Visible == true).ToArray();
        var containers = tree.Controls.Where(control => control.Kind == "combatant-container" && control.Visible == true).ToArray();
        if (plans.Length != 1 || RectangleOf(plans[0]) is not { } canvas || containers.Length != visualSeats.Count ||
            tree.Controls.Select(control => control.Index).Distinct().Count() != tree.Controls.Length)
            return null;

        var placed = new Dictionary<int, RectangleF>();
        float scaleX = (float)imageClient.Width / canvas.Width;
        float scaleY = (float)imageClient.Height / canvas.Height;
        foreach (var container in containers)
        {
            if (RectangleOf(container) is not { } raw || !canvas.Contains(raw)) return null;
            placed.Add(container.Index, new(imageClient.X + (raw.X - canvas.X) * scaleX,
                imageClient.Y + (raw.Y - canvas.Y) * scaleY, raw.Width * scaleX, raw.Height * scaleY));
        }

        var subjects = new HashSet<string>(StringComparer.Ordinal);
        var used = new HashSet<int>();
        var bindings = new List<W101CombatSeatBinding>(visualSeats.Count);
        foreach (var seat in visualSeats)
        {
            if (!Token(seat.SeatId) || !subjects.Add(seat.SeatId) || !imageClient.Contains(seat.Anchor) ||
                seat.Role is not (W101CombatControlRole.Self or W101CombatControlRole.Enemy) ||
                string.IsNullOrWhiteSpace(seat.Name) ||
                (seat.Role == W101CombatControlRole.Self) != string.Equals(seat.Name, wizardName, StringComparison.OrdinalIgnoreCase))
                return null;

            var matching = placed.Where(pair => pair.Value.Contains(seat.Anchor)).Select(pair => pair.Key).ToArray();
            if (matching.Length != 1 || !used.Add(matching[0])) return null;
            int index = matching[0];
            var labels = tree.Controls.Where(control => control is { Kind: "combatant-label", Name: "Health", Visible: true } &&
                control.CombatantIndex == index).ToArray();
            if (labels.Length != 1 || !TryHealth(labels[0].DisplayedHealth, out int current, out int maximum) ||
                current != seat.Health || maximum != seat.MaximumHealth)
                return null;
            bindings.Add(new($"{encounterId}/{seat.SeatId}", seat.Role, index, current, maximum));
        }

        return bindings.ToArray();
    }

    private static Rectangle? RectangleOf(W101CombatUiControl control) => control.RawRectangle is [var left, var top, var right, var bottom] &&
        left is >= -65536 and <= 65536 && top is >= -65536 and <= 65536 && right <= 65536 && bottom <= 65536 &&
        right > left && bottom > top ? Rectangle.FromLTRB(left, top, right, bottom) : null;

    private static bool TryHealth(string? label, out int current, out int maximum)
    {
        current = maximum = 0;
        if (label is not { Length: > 0 and <= 32 }) return false;
        var halves = label.Split('/', StringSplitOptions.TrimEntries);
        return halves.Length == 2 && TryNumber(halves[0], out current) && TryNumber(halves[1], out maximum) &&
            maximum is > 0 and <= 10_000_000 && current <= maximum;
    }

    private static bool TryNumber(string value, out int number) =>
        int.TryParse(value, NumberStyles.AllowThousands, CultureInfo.InvariantCulture, out number) &&
        (value == number.ToString(CultureInfo.InvariantCulture) || value == number.ToString("N0", CultureInfo.InvariantCulture));

    private static bool Token(string? value) => value is { Length: > 0 and <= 64 } &&
        value.All(character => char.IsAsciiLetterOrDigit(character) || character is '-' or '_');
}
