using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Security.Cryptography;

namespace ProjectMaelstrom.Utilities;

/// <summary>
/// Lightweight native C# drawing helper for rendering card front vector icons and resolving title fonts.
/// Preserves and restores Graphics state, disposes created GDI objects, and performs zero I/O during painting.
/// </summary>
internal static class W101CardArtwork
{
    private const int MaxArtworkEdge = 4096;
    private const int StoredArtworkEdge = 512;
    internal const string DefaultEmblem = "maelstrom";
    private static readonly Lazy<Bitmap> AppEmblem = new(() =>
    {
        using var resource = typeof(W101CardArtwork).Assembly.GetManifestResourceStream("Maelstrom.AppIcon.ico")
            ?? throw new InvalidOperationException("The Maelstrom app icon is missing.");
        using var icon = new Icon(resource, 256, 256);
        return icon.ToBitmap();
    });

    internal static bool IsArtworkId(string id) => id.Length == 64 && id.All(c => c is >= '0' and <= '9' or >= 'a' and <= 'f');

    internal static string SaveCustomIllustration(string dataRoot, string path)
    {
        using var source = new MemoryStream(GameExperiments.BoundedBytes(path, 8 * 1024 * 1024), writable: false);
        using var image = Image.FromStream(source);
        if (!image.RawFormat.Equals(ImageFormat.Png) && !image.RawFormat.Equals(ImageFormat.Jpeg))
            throw new InvalidDataException("Choose a PNG or JPEG image.");
        if (image.Width is < 1 or > MaxArtworkEdge || image.Height is < 1 or > MaxArtworkEdge)
            throw new InvalidDataException("Choose artwork no wider or taller than 4,096 pixels.");

        var scale = Math.Min(1d, StoredArtworkEdge / (double)Math.Max(image.Width, image.Height));
        using var bitmap = new Bitmap(Math.Max(1, (int)Math.Round(image.Width * scale)), Math.Max(1, (int)Math.Round(image.Height * scale)));
        using (var graphics = Graphics.FromImage(bitmap))
        {
            graphics.Clear(Color.FromArgb(11, 24, 43));
            graphics.InterpolationMode = InterpolationMode.HighQualityBicubic;
            graphics.DrawImage(image, 0, 0, bitmap.Width, bitmap.Height);
        }
        using var normalized = new MemoryStream();
        bitmap.Save(normalized, ImageFormat.Jpeg);
        var bytes = normalized.ToArray();
        var id = ArtworkDigest(bytes);

        var folder = Path.Combine(dataRoot, "card-art");
        Directory.CreateDirectory(folder);
        var staged = Path.Combine(folder, $"{Guid.NewGuid():N}.tmp");
        try
        {
            File.WriteAllBytes(staged, bytes);
            File.Move(staged, Path.Combine(folder, id + ".jpg"), overwrite: true);
        }
        finally { File.Delete(staged); }
        return id;
    }

    internal static Bitmap? LoadCardIllustration(string routineId, string? artworkId, string? dataRoot)
    {
        if (dataRoot is not null && artworkId is not null && IsArtworkId(artworkId))
        {
            try
            {
                var bytes = GameExperiments.BoundedBytes(Path.Combine(dataRoot, "card-art", artworkId + ".jpg"), 1024 * 1024);
                if (ArtworkDigest(bytes) == artworkId)
                {
                    using var source = new MemoryStream(bytes, writable: false);
                    using var image = Image.FromStream(source);
                    if (image.RawFormat.Equals(ImageFormat.Jpeg) && image.Width <= StoredArtworkEdge && image.Height <= StoredArtworkEdge)
                        return new Bitmap(image);
                }
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException or ArgumentException or InvalidDataException) { }
        }
        return LoadRoutineIllustration(routineId);
    }

    private static string ArtworkDigest(byte[] bytes) => Convert.ToHexString(SHA256.HashData(bytes)).ToLowerInvariant();

    internal static void DrawDefaultCardArtwork(Graphics graphics, RectangleF picture)
    {
        var size = Math.Min(picture.Width, picture.Height);
        if (size <= 0) return;
        var margin = (picture.Width - size) / 2;
        var square = new RectangleF(picture.X + margin, picture.Y + (picture.Height - size) / 2, size, size);
        var backdrop = Color.FromArgb(5, 5, 20);
        using var fill = new SolidBrush(backdrop);
        graphics.FillRectangle(fill, picture);

        var state = graphics.Save();
        try
        {
            graphics.SetClip(picture, CombineMode.Intersect);
            graphics.InterpolationMode = InterpolationMode.HighQualityBicubic;
            var emblem = AppEmblem.Value;
            lock (emblem)
            {
                if (margin >= 1)
                {
                    var sourceWidth = Math.Min(emblem.Width * .28f, emblem.Width * margin / size);
                    // Extend the blue edge texture without mirroring the pink spiral itself.
                    using var sides = new ImageAttributes();
                    sides.SetColorMatrix(new ColorMatrix { Matrix00 = 0, Matrix11 = 0 });
                    graphics.DrawImage(emblem,
                        [new PointF(square.Left, square.Top), new(picture.Left, square.Top), new(square.Left, square.Bottom)],
                        new RectangleF(0, 0, sourceWidth, emblem.Height), GraphicsUnit.Pixel, sides);
                    graphics.DrawImage(emblem,
                        [new PointF(picture.Right, square.Top), new(square.Right, square.Top), new(picture.Right, square.Bottom)],
                        new RectangleF(emblem.Width - sourceWidth, 0, sourceWidth, emblem.Height), GraphicsUnit.Pixel, sides);
                }
                graphics.DrawImage(emblem, square);
            }
            if (margin >= 1)
            {
                var left = new RectangleF(picture.Left, picture.Top, margin, picture.Height);
                var right = new RectangleF(square.Right, picture.Top, margin, picture.Height);
                var transparent = Color.FromArgb(0, backdrop);
                using var leftShade = new LinearGradientBrush(left, backdrop, transparent, 0f);
                using var rightShade = new LinearGradientBrush(right, transparent, backdrop, 0f);
                graphics.FillRectangle(leftShade, left);
                graphics.FillRectangle(rightShade, right);
            }
        }
        finally
        {
            graphics.Restore(state);
        }
    }

    internal static string DisplayTitle(JobCardSpec card) =>
        card is { RoutineId: "w101.inspect-current-wizard", Title: "Inspect Current Wizard" } ? "Inspection" : card.Title;

    internal static Bitmap? LoadRoutineIllustration(string routineId)
    {
        var illustration = routineId switch
        {
            "w101.inspect-current-wizard" => "InspectWizard",
            "w101.potions" => "Potions",
            "review.combat" => "CombatReview",
            "w101.pet.dance" => "PetDance",
            "w101.auto-idle" => "AutoIdle",
            _ => null
        };
        if (illustration is null) return null;
        using var resource = typeof(W101CardArtwork).Assembly.GetManifestResourceStream($"Maelstrom.SelectionHand.Art.{illustration}.jpg");
        if (resource is null) return null;
        using var image = Image.FromStream(resource);
        return new Bitmap(image);
    }

    internal static void DrawIllustration(Graphics graphics, RectangleF picture, Image illustration)
    {
        var state = graphics.Save();
        graphics.InterpolationMode = InterpolationMode.HighQualityBicubic;
        var scale = Math.Max(picture.Width / illustration.Width, picture.Height / illustration.Height);
        var width = picture.Width / scale;
        var height = picture.Height / scale;
        var crop = new RectangleF((illustration.Width - width) / 2, (illustration.Height - height) / 2, width, height);
        graphics.DrawImage(illustration, picture, crop, GraphicsUnit.Pixel);
        graphics.Restore(state);
    }

    internal static string RequirementSummary(JobCardSpec card, JobRoutineInfo? info)
    {
        static string Operator(string operation) => operation switch { "eq" => "=", "gte" => "≥", "lte" => "≤", _ => operation };
        var conditions = (card.Conditions ?? []).Select(condition => $"{condition.Fact} {Operator(condition.Operator)} {condition.Value}");
        var filters = (card.Filters ?? []).SelectMany(filter => new[]
        {
            filter.Include.Length == 0 ? null : $"{filter.Fact} = {Alternatives(filter.Include)}",
            filter.Exclude.Length == 0 ? null : $"{filter.Fact} ≠ {Alternatives(filter.Exclude)}"
        }).OfType<string>();
        var missing = info?.Options.Where(option => option.Required &&
            string.IsNullOrWhiteSpace(card.Settings?.GetValueOrDefault(option.Name))).Select(option => option.Label) ?? [];
        var items = conditions.Concat(filters).Concat(missing).ToArray();
        return items.Length == 0 ? string.Empty : $"Requires {string.Join(" · ", items)}";

        static string Alternatives(string[] values) => values.Length == 1 ? values[0] : $"({string.Join(" or ", values)})";
    }
    private static readonly string[] PreferredFontCandidates =
    [
        "Sherwood",
        "Palatino Linotype",
        "Georgia",
        "Garamond",
        "Bookman Old Style"
    ];

    private static string? _resolvedFontFamily;

    /// <summary>
    /// Resolves a readable game-style serif font family available on the current Windows host.
    /// Prefers historical fantasy serifs if present, falling back to standard Windows serifs.
    /// </summary>
    internal static string ResolveTitleFontFamily()
    {
        if (_resolvedFontFamily != null)
        {
            return _resolvedFontFamily;
        }

        try
        {
            var installedFamilies = FontFamily.Families;
            var installedNames = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (var fam in installedFamilies)
            {
                using (fam) installedNames.Add(fam.Name);
            }

            foreach (var candidate in PreferredFontCandidates)
            {
                if (installedNames.Contains(candidate))
                {
                    _resolvedFontFamily = candidate;
                    return candidate;
                }
            }
        }
        catch
        {
            // Ignore any font enumeration errors and fall back gracefully
        }

        _resolvedFontFamily = "Georgia";
        return _resolvedFontFamily;
    }

    /// <summary>
    /// Draws an icon scaled to fit within the specified bounds. The Maelstrom brand uses the embedded app icon.
    /// Preserves GraphicsContainer / GraphicsState so caller transformations and clip regions remain untouched.
    /// </summary>
    internal static void DrawIcon(Graphics graphics, RectangleF bounds, string iconId, Color ink)
    {
        ArgumentNullException.ThrowIfNull(graphics);

        if (bounds.Width <= 0f || bounds.Height <= 0f || !float.IsFinite(bounds.Width) || !float.IsFinite(bounds.Height) ||
            !float.IsFinite(bounds.X) || !float.IsFinite(bounds.Y))
        {
            return;
        }

        var state = graphics.Save();
        try
        {
            graphics.SmoothingMode = SmoothingMode.AntiAlias;
            graphics.SetClip(bounds, CombineMode.Intersect);
            string id = iconId?.Trim().ToLowerInvariant() ?? "default";

            if (id == DefaultEmblem)
            {
                var size = Math.Min(bounds.Width, bounds.Height);
                var square = new RectangleF(bounds.X + (bounds.Width - size) / 2, bounds.Y + (bounds.Height - size) / 2, size, size);
                var emblem = AppEmblem.Value;
                graphics.InterpolationMode = InterpolationMode.HighQualityBicubic;
                // The deck and overlay may render on different UI threads.
                lock (emblem) graphics.DrawImage(emblem, square);
                return;
            }

            // Fit a normalized 100x100 virtual canvas into bounds
            float scale = Math.Min(bounds.Width / 100f, bounds.Height / 100f);
            float offsetX = bounds.X + ((bounds.Width - (100f * scale)) / 2f);
            float offsetY = bounds.Y + ((bounds.Height - (100f * scale)) / 2f);

            graphics.TranslateTransform(offsetX, offsetY);
            graphics.ScaleTransform(scale, scale);

            using var brush = new SolidBrush(ink);
            using var pen = new Pen(ink, 4f) { LineJoin = LineJoin.Round, StartCap = LineCap.Round, EndCap = LineCap.Round };

            switch (id)
            {
                case "quest":
                    DrawQuestCompass(graphics, brush, pen);
                    break;
                case "paw":
                    DrawPetPaw(graphics, brush);
                    break;
                case "dance":
                    DrawDanceArrows(graphics, brush, pen);
                    break;
                case "cards":
                    DrawDeckCards(graphics, brush, pen);
                    break;
                case "potion":
                    DrawPotionFlask(graphics, brush, pen);
                    break;
                case "sword":
                    DrawSword(graphics, brush, pen);
                    break;
                case "skull":
                    DrawSkull(graphics, brush);
                    break;
                case "stones":
                    DrawSorceryStones(graphics, brush, pen);
                    break;
                case "shovel":
                    DrawGardeningShovel(graphics, brush, pen);
                    break;
                case "fire":
                    DrawFlame(graphics, brush);
                    break;
                case "train":
                    DrawTrainTrack(graphics, brush, pen);
                    break;
                case "idle":
                    DrawIdleHourglass(graphics, brush, pen);
                    break;
                case "replay":
                    DrawReplayArrow(graphics, brush, pen);
                    break;
                case "book":
                    DrawSpellbook(graphics, brush, pen);
                    break;
                case "shield":
                    DrawShield(graphics, brush, pen);
                    break;
                case "gear":
                    DrawGear(graphics, brush, pen);
                    break;
                default:
                    DrawDefaultStar(graphics, brush, pen);
                    break;
            }
        }
        finally
        {
            graphics.Restore(state);
        }
    }

    private static void DrawQuestCompass(Graphics g, Brush b, Pen p)
    {
        // 4-point golden quest navigation star
        PointF[] star =
        [
            new(50, 10), new(58, 42), new(90, 50), new(58, 58),
            new(50, 90), new(42, 58), new(10, 50), new(42, 42)
        ];
        g.FillPolygon(b, star);
        g.DrawEllipse(p, 40, 40, 20, 20);
    }

    private static void DrawPetPaw(Graphics g, Brush b)
    {
        // Main pad
        g.FillEllipse(b, 25, 45, 50, 40);
        // 4 toe pads
        g.FillEllipse(b, 15, 25, 16, 20);
        g.FillEllipse(b, 35, 12, 16, 22);
        g.FillEllipse(b, 55, 12, 16, 22);
        g.FillEllipse(b, 75, 25, 16, 20);
    }

    private static void DrawDanceArrows(Graphics g, Brush b, Pen p)
    {
        // Up & Right directional arrows (Dance minigame)
        PointF[] upArrow = [new(50, 15), new(70, 40), new(58, 40), new(58, 65), new(42, 65), new(42, 40), new(30, 40)];
        g.FillPolygon(b, upArrow);
        g.DrawArc(p, 25, 55, 50, 30, 30, 120);
    }

    private static void DrawDeckCards(Graphics g, Brush b, Pen p)
    {
        // Two overlapping playing/spell cards
        g.DrawRectangle(p, 15, 25, 45, 60);
        g.FillRectangle(b, 35, 15, 45, 60);
        using var cutBrush = new SolidBrush(Color.FromArgb(40, 255, 255, 255));
        g.FillEllipse(cutBrush, 48, 35, 20, 20);
    }

    private static void DrawPotionFlask(Graphics g, Brush b, Pen p)
    {
        // Flask stopper & neck
        g.FillRectangle(b, 42, 12, 16, 8);
        g.FillRectangle(b, 45, 20, 10, 15);
        // Round flask body
        g.FillEllipse(b, 22, 32, 56, 56);
        g.DrawEllipse(p, 22, 32, 56, 56);
    }

    private static void DrawSword(Graphics g, Brush b, Pen p)
    {
        // Blade
        PointF[] blade = [new(50, 10), new(56, 25), new(54, 65), new(46, 65), new(44, 25)];
        g.FillPolygon(b, blade);
        // Crossguard
        g.FillRectangle(b, 30, 65, 40, 8);
        // Hilt & Pommel
        g.FillRectangle(b, 47, 73, 6, 15);
        g.FillEllipse(b, 45, 87, 10, 10);
    }

    private static void DrawSkull(Graphics g, Brush b)
    {
        // Cranium
        g.FillEllipse(b, 25, 15, 50, 48);
        // Maxilla / teeth
        g.FillRectangle(b, 36, 52, 28, 25);
    }

    private static void DrawSorceryStones(Graphics g, Brush b, Pen p)
    {
        // Diamond gem
        PointF[] gem1 = [new(50, 15), new(80, 45), new(50, 85), new(20, 45)];
        g.FillPolygon(b, gem1);
        g.DrawPolygon(p, gem1);
    }

    private static void DrawGardeningShovel(Graphics g, Brush b, Pen p)
    {
        // Spade blade
        PointF[] blade = [new(35, 15), new(65, 15), new(65, 45), new(50, 65), new(35, 45)];
        g.FillPolygon(b, blade);
        // Shaft and handle
        g.DrawLine(p, 50, 65, 50, 88);
        g.DrawRectangle(p, 42, 88, 16, 8);
    }

    private static void DrawFlame(Graphics g, Brush b)
    {
        PointF[] flame =
        [
            new(50, 10), new(68, 38), new(80, 60), new(68, 85),
            new(50, 92), new(32, 85), new(20, 60), new(36, 45), new(42, 30)
        ];
        g.FillPolygon(b, flame);
    }

    private static void DrawTrainTrack(Graphics g, Brush b, Pen p)
    {
        // Two rails
        g.DrawLine(p, 30, 15, 30, 85);
        g.DrawLine(p, 70, 15, 70, 85);
        // Railroad ties
        g.FillRectangle(b, 20, 25, 60, 6);
        g.FillRectangle(b, 20, 45, 60, 6);
        g.FillRectangle(b, 20, 65, 60, 6);
    }

    private static void DrawIdleHourglass(Graphics g, Brush b, Pen p)
    {
        // Top and bottom plates
        g.FillRectangle(b, 25, 15, 50, 8);
        g.FillRectangle(b, 25, 77, 50, 8);
        // Glass curves
        PointF[] topBulb = [new(30, 23), new(70, 23), new(50, 50)];
        PointF[] botBulb = [new(50, 50), new(70, 77), new(30, 77)];
        g.FillPolygon(b, topBulb);
        g.FillPolygon(b, botBulb);
        g.DrawLine(p, 30, 23, 70, 77);
        g.DrawLine(p, 70, 23, 30, 77);
    }

    private static void DrawReplayArrow(Graphics g, Brush b, Pen p)
    {
        // Circular reload / replay arc
        g.DrawArc(p, 20, 20, 60, 60, 45, 270);
        // Arrow head
        PointF[] head = [new(68, 20), new(85, 35), new(65, 45)];
        g.FillPolygon(b, head);
    }

    private static void DrawDefaultStar(Graphics g, Brush b, Pen p)
    {
        PointF[] star =
        [
            new(50, 15), new(61, 38), new(85, 38), new(66, 53),
            new(73, 78), new(50, 63), new(27, 78), new(34, 53),
            new(15, 38), new(39, 38)
        ];
        g.FillPolygon(b, star);
    }

    private static void DrawSpellbook(Graphics g, Brush b, Pen p)
    {
        // Grimoire book cover
        g.FillRectangle(b, 20, 15, 60, 70);
        // Page layers
        using var pageBrush = new SolidBrush(Color.FromArgb(180, 240, 230, 200));
        g.FillRectangle(pageBrush, 24, 19, 52, 62);
        // Spine & ribbon
        g.DrawLine(p, 50, 15, 50, 85);
        PointF[] ribbon = [new(46, 75), new(54, 75), new(50, 92)];
        g.FillPolygon(b, ribbon);
    }

    private static void DrawShield(Graphics g, Brush b, Pen p)
    {
        PointF[] shield =
        [
            new(20, 20),
            new(80, 20),
            new(80, 50),
            new(50, 85),
            new(20, 50)
        ];
        g.FillPolygon(b, shield);
        g.DrawPolygon(p, shield);
    }

    private static void DrawGear(Graphics g, Brush b, Pen p)
    {
        const int teeth = 8;
        const float rootRadius = 34f;
        const float tipRadius = 46f;
        const float innerRadius = 14f;
        const float cx = 50f, cy = 50f;

        var points = new PointF[teeth * 4];
        int idx = 0;
        for (int i = 0; i < teeth; i++)
        {
            float angleStep = 360f / teeth;
            float baseAngle = i * angleStep;

            float a1 = (baseAngle - 10f) * (MathF.PI / 180f);
            points[idx++] = new PointF(cx + (rootRadius * MathF.Cos(a1)), cy + (rootRadius * MathF.Sin(a1)));

            float a2 = (baseAngle - 6f) * (MathF.PI / 180f);
            points[idx++] = new PointF(cx + (tipRadius * MathF.Cos(a2)), cy + (tipRadius * MathF.Sin(a2)));

            float a3 = (baseAngle + 6f) * (MathF.PI / 180f);
            points[idx++] = new PointF(cx + (tipRadius * MathF.Cos(a3)), cy + (tipRadius * MathF.Sin(a3)));

            float a4 = (baseAngle + 10f) * (MathF.PI / 180f);
            points[idx++] = new PointF(cx + (rootRadius * MathF.Cos(a4)), cy + (rootRadius * MathF.Sin(a4)));
        }

        g.FillPolygon(b, points);
        g.DrawPolygon(p, points);

        using var centerClear = new SolidBrush(Color.FromArgb(40, 20, 20));
        g.FillEllipse(centerClear, cx - innerRadius, cy - innerRadius, innerRadius * 2, innerRadius * 2);
        g.DrawEllipse(p, cx - innerRadius, cy - innerRadius, innerRadius * 2, innerRadius * 2);
    }

    private static GraphicsPath GetRoundedRect(RectangleF rect, float radius)
    {
        var path = new GraphicsPath();
        float diameter = radius * 2f;
        var arc = new RectangleF(rect.Location, new SizeF(diameter, diameter));

        path.AddArc(arc, 180, 90);
        arc.X = rect.Right - diameter;
        path.AddArc(arc, 270, 90);
        arc.Y = rect.Bottom - diameter;
        path.AddArc(arc, 0, 90);
        arc.X = rect.Left;
        path.AddArc(arc, 90, 90);
        path.CloseFigure();
        return path;
    }

    /// <summary>
    /// Renders a full Wizard101-styled spell card front matching the authentic game template:
    /// Rounded parchment frame, gold filigree borders, top-left pip/priority orb,
    /// top title banner, top-right settings gear medallion, center beveled art frame,
    /// lower mechanics parchment box, mini Studio 5000 ladder rung badge, and bottom deal ribbon.
    /// </summary>
    internal static void DrawW101CardFront(
        Graphics g,
        Rectangle bounds,
        string title,
        string collection,
        string iconId,
        int priority,
        string statusText,
        string descriptionText,
        string qualificationText,
        IReadOnlyList<JobCondition>? conditions,
        JobCardProgress? progress,
        int runs,
        int attemptLimit,
        bool inDeck,
        bool prototypeMode,
        bool gearHovered,
        Image? illustration = null,
        string? requirementsText = null)
    {
        ArgumentNullException.ThrowIfNull(g);
        if (bounds.Width <= 0 || bounds.Height <= 0) return;

        var state = g.Save();
        try
        {
            g.SmoothingMode = SmoothingMode.AntiAlias;

            using var darkBack = new SolidBrush(Color.FromArgb(42, 22, 36));
            g.FillRectangle(darkBack, bounds);

            var cardRect = new RectangleF(bounds.X + 4, bounds.Y + 4, bounds.Width - 8, bounds.Height - 8);
            using var cardPath = GetRoundedRect(cardRect, 14f);
            using var parchment = new LinearGradientBrush(cardRect, Color.FromArgb(248, 238, 208), Color.FromArgb(212, 178, 122), 115f);
            g.FillPath(parchment, cardPath);

            using var goldPen = new Pen(Color.FromArgb(225, 183, 91), 3f);
            g.DrawPath(goldPen, cardPath);

            var innerRect = cardRect;
            innerRect.Inflate(-5, -5);
            using var innerPath = GetRoundedRect(innerRect, 10f);
            using var innerPen = new Pen(Color.FromArgb(145, 105, 55), 1.5f);
            g.DrawPath(innerPen, innerPath);

            // Scheduler priority
            var pipRect = new RectangleF(bounds.X + 8, bounds.Y + 8, 38, 38);
            using var orbBrush = new LinearGradientBrush(pipRect, Color.FromArgb(255, 245, 170), Color.FromArgb(185, 120, 25), 45f);
            g.FillEllipse(orbBrush, pipRect);
            using var orbPen = new Pen(Color.FromArgb(235, 195, 105), 2.5f);
            g.DrawEllipse(orbPen, pipRect);

            using var sfCenter = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center };
            using var pipFont = new Font(ResolveTitleFontFamily(), 9f, FontStyle.Bold);
            using var pipBrush = new SolidBrush(Color.FromArgb(48, 24, 12));
            g.DrawString($"P{priority}", pipFont, pipBrush, pipRect, sfCenter);

            // Top-Right Settings Gear (Ladder Logic Access)
            var gearMedallion = new RectangleF(bounds.Right - 46, bounds.Y + 8, 38, 38);
            using var medalBrush = new SolidBrush(Color.FromArgb(52, 30, 24));
            g.FillEllipse(medalBrush, gearMedallion);
            using var medalPen = new Pen(gearHovered ? Color.FromArgb(255, 225, 90) : Color.FromArgb(190, 150, 75), gearHovered ? 3f : 2f);
            g.DrawEllipse(medalPen, gearMedallion);

            var gearIconRect = new RectangleF(gearMedallion.X + 6, gearMedallion.Y + 6, 26, 26);
            DrawIcon(g, gearIconRect, "gear", gearHovered ? Color.FromArgb(255, 235, 140) : Color.FromArgb(215, 175, 90));

            // Header Title Banner
            var titleRect = new RectangleF(bounds.X + 48, bounds.Y + 15, bounds.Width - 96, 24);
            using var ribbonBrush = new SolidBrush(Color.FromArgb(240, 225, 190));
            using var ribbonPen = new Pen(Color.FromArgb(170, 125, 65), 1.5f);
            g.FillRectangle(ribbonBrush, titleRect);
            g.DrawRectangle(ribbonPen, Rectangle.Round(titleRect));

            using var titleFont = new Font(ResolveTitleFontFamily(), 9f, FontStyle.Bold);
            using var inkBrush = new SolidBrush(Color.FromArgb(56, 32, 22));
            g.DrawString(title.ToUpperInvariant(), titleFont, inkBrush, titleRect, sfCenter);

            // Center Art Frame
            var artRect = new RectangleF(bounds.X + 16, bounds.Y + 48, bounds.Width - 32, 168);
            using var skyBrush = new LinearGradientBrush(artRect, Color.FromArgb(28, 24, 50), Color.FromArgb(14, 10, 26), 90f);
            g.FillRectangle(skyBrush, artRect);

            using var framePen = new Pen(Color.FromArgb(225, 183, 91), 3f);
            using var frameShadow = new Pen(Color.FromArgb(50, 28, 20), 1.5f);
            g.DrawRectangle(framePen, Rectangle.Round(artRect));
            var innerArt = artRect;
            innerArt.Inflate(-3, -3);
            if (illustration is not null) DrawIllustration(g, innerArt, illustration);
            else if (iconId == DefaultEmblem) DrawDefaultCardArtwork(g, innerArt);
            else
            {
                var emblemRect = new RectangleF(artRect.X + (artRect.Width - 76) / 2, artRect.Y + (artRect.Height - 76) / 2, 76, 76);
                DrawIcon(g, emblemRect, iconId, Color.FromArgb(245, 225, 160));
            }
            g.DrawRectangle(frameShadow, Rectangle.Round(innerArt));

            var colRibbon = new RectangleF(artRect.X, artRect.Bottom + 5, artRect.Width, 22);
            using var colBrush = new SolidBrush(Color.FromArgb(64, 25, 35));
            using var colPen = new Pen(Color.FromArgb(225, 183, 91), 1f);
            g.FillRectangle(colBrush, colRibbon);
            g.DrawRectangle(colPen, Rectangle.Round(colRibbon));
            using var colFont = new Font("Segoe UI", 8f, FontStyle.Bold);
            using var colTextBrush = new SolidBrush(Color.FromArgb(245, 230, 185));
            g.DrawString(collection.ToUpperInvariant(), colFont, colTextBrush, colRibbon, sfCenter);

            // Lower Mechanics Parchment Box
            var mechRect = new RectangleF(bounds.X + 16, bounds.Y + 249, bounds.Width - 32, bounds.Height - 305);
            using var mechBrush = new LinearGradientBrush(mechRect, Color.FromArgb(245, 235, 205), Color.FromArgb(225, 200, 155), 110f);
            using var mechPen = new Pen(Color.FromArgb(160, 120, 65), 1.5f);
            g.FillRectangle(mechBrush, mechRect);
            g.DrawRectangle(mechPen, Rectangle.Round(mechRect));

            var rules = requirementsText ?? (conditions is { Count: > 0 }
                ? $"Requires {string.Join(" · ", conditions.Select(condition => $"{condition.Fact} {condition.Operator} {condition.Value}"))}"
                : string.Empty);
            var descRect = new RectangleF(mechRect.X + 8, mechRect.Y + 8, mechRect.Width - 16, rules.Length == 0 ? 142 : 75);
            using var descFont = new Font("Segoe UI", 8.5f, FontStyle.Regular);
            using var bodyFormat = new StringFormat { Trimming = StringTrimming.EllipsisWord, FormatFlags = StringFormatFlags.LineLimit };
            g.DrawString(descriptionText, descFont, inkBrush, descRect, bodyFormat);

            if (rules.Length > 0)
            {
                var ruleRect = new RectangleF(descRect.X, descRect.Bottom + 5, descRect.Width, 59);
                g.DrawLine(mechPen, descRect.Left, descRect.Bottom + 1, descRect.Right, descRect.Bottom + 1);
                using var ruleFont = new Font("Segoe UI", 8.5f, FontStyle.Bold);
                g.DrawString(rules, ruleFont, inkBrush, ruleRect, bodyFormat);
            }

            var runsRect = new RectangleF(mechRect.X + 8, mechRect.Y + 163, mechRect.Width - 16, 18);
            using var runsFont = new Font("Segoe UI", 8.5f, FontStyle.Bold);
            int comp = progress?.Completed ?? 0;
            int att = progress?.Attempts ?? 0;
            g.DrawString($"{comp}/{runs} copies · {att}/{attemptLimit} attempts", runsFont, inkBrush, runsRect, sfCenter);

            // Status Ribbon
            var statusRect = new RectangleF(mechRect.X + 16, mechRect.Bottom - 28, mechRect.Width - 32, 22);
            Color statusBg = statusText switch
            {
                "PLAYING" => Color.FromArgb(35, 75, 40),
                "READY" => Color.FromArgb(40, 70, 95),
                "WAITING" => Color.FromArgb(85, 70, 30),
                _ => Color.FromArgb(70, 40, 50)
            };
            using var statusBrush = new SolidBrush(statusBg);
            using var statusPen = new Pen(Color.FromArgb(225, 183, 91), 1f);
            g.FillRectangle(statusBrush, statusRect);
            g.DrawRectangle(statusPen, Rectangle.Round(statusRect));
            using var statusFont = new Font("Segoe UI", 8f, FontStyle.Bold);
            g.DrawString(statusText, statusFont, colTextBrush, statusRect, sfCenter);

            // Bottom Deal Button
            var dealRect = new RectangleF(bounds.X + 16, bounds.Height - 48, bounds.Width - 32, 34);
            using var dealBrush = new SolidBrush(inDeck ? Color.FromArgb(32, 70, 38) : Color.FromArgb(58, 25, 71));
            using var dealPen = new Pen(Color.FromArgb(225, 183, 91), 2f);
            g.FillRectangle(dealBrush, dealRect);
            g.DrawRectangle(dealPen, Rectangle.Round(dealRect));
            string dealText = prototypeMode ? "PROTOTYPE · EDIT CARD" : inDeck ? "✓  IN ROUTINE DECK" : "+  DEAL THIS CARD";
            using var dealFont = new Font("Segoe UI", 9f, FontStyle.Bold);
            g.DrawString(dealText, dealFont, colTextBrush, dealRect, sfCenter);
        }
        finally
        {
            g.Restore(state);
        }
    }

    /// <summary>
    /// Renders a Rockwell Studio 5000 style Ladder Logic diagram on the card back or inspection panel.
    /// Features L1/L2 dual power rails, rung traces, XIC contacts, and OTE output coils.
    /// </summary>
    internal static void DrawLadderLogicDiagram(
        Graphics g,
        RectangleF bounds,
        IReadOnlyList<JobCondition>? conditions,
        string actionName,
        bool energized)
    {
        ArgumentNullException.ThrowIfNull(g);
        if (bounds.Width <= 0 || bounds.Height <= 0) return;

        var state = g.Save();
        try
        {
            g.SmoothingMode = SmoothingMode.AntiAlias;

            using var bgBrush = new SolidBrush(Color.FromArgb(24, 28, 36));
            g.FillRectangle(bgBrush, bounds);

            float railMargin = 14f;
            float leftRailX = bounds.Left + railMargin;
            float rightRailX = bounds.Right - railMargin;
            float topY = bounds.Top + 6f;
            float bottomY = bounds.Bottom - 6f;

            using var railPen = new Pen(Color.FromArgb(0, 180, 240), 2.5f);
            g.DrawLine(railPen, leftRailX, topY, leftRailX, bottomY);
            g.DrawLine(railPen, rightRailX, topY, rightRailX, bottomY);

            using var font = new Font("Consolas", 7.5f, FontStyle.Bold);
            using var labelBrush = new SolidBrush(Color.FromArgb(0, 180, 240));
            using var activeBrush = new SolidBrush(Color.FromArgb(0, 230, 118));
            using var idleBrush = new SolidBrush(Color.FromArgb(120, 144, 156));
            using var activePen = new Pen(Color.FromArgb(0, 230, 118), 1.5f);
            using var idlePen = new Pen(Color.FromArgb(84, 110, 122), 1.5f);
            var currentPen = energized ? activePen : idlePen;
            var currentBrush = energized ? activeBrush : idleBrush;

            g.DrawString("L1", font, labelBrush, leftRailX - 10f, topY);
            g.DrawString("L2", font, labelBrush, rightRailX + 2f, topY);

            // Rung 0000: Interlocks [XIC: Target] [XIC: Release] [XIO: /Takeover]
            float rung1Y = bounds.Top + 28f;
            g.DrawString("0000", font, idleBrush, leftRailX + 4f, rung1Y - 14f);
            g.DrawLine(currentPen, leftRailX, rung1Y, rightRailX, rung1Y);

            void DrawContact(float cx, float cy, string tag, bool inverted)
            {
                float halfW = 20f;
                g.FillRectangle(bgBrush, cx - halfW, cy - 8f, halfW * 2f, 16f);

                g.DrawLine(currentPen, cx - 6f, cy - 7f, cx - 6f, cy + 7f);
                g.DrawLine(currentPen, cx + 6f, cy - 7f, cx + 6f, cy + 7f);
                g.DrawLine(currentPen, cx - halfW, cy, cx - 6f, cy);
                g.DrawLine(currentPen, cx + 6f, cy, cx + halfW, cy);

                if (inverted) g.DrawLine(currentPen, cx - 5f, cy + 6f, cx + 5f, cy - 6f);

                using var sf = new StringFormat { Alignment = StringAlignment.Center };
                g.DrawString(tag, font, currentBrush, cx, cy - 14f, sf);
            }

            void DrawCoil(float cx, float cy, string tag)
            {
                float halfW = 22f;
                g.FillRectangle(bgBrush, cx - halfW, cy - 8f, halfW * 2f, 16f);
                g.DrawArc(currentPen, cx - 10f, cy - 7f, 6f, 14f, 90f, 180f);
                g.DrawArc(currentPen, cx + 4f, cy - 7f, 6f, 14f, 270f, 180f);
                g.DrawLine(currentPen, cx - halfW, cy, cx - 10f, cy);
                g.DrawLine(currentPen, cx + 10f, cy, cx + halfW, cy);

                using var sf = new StringFormat { Alignment = StringAlignment.Center };
                g.DrawString(tag, font, currentBrush, cx, cy - 14f, sf);
            }

            float spacing1 = (rightRailX - leftRailX) / 4f;
            DrawContact(leftRailX + (spacing1 * 1f), rung1Y, "Target", false);
            DrawContact(leftRailX + (spacing1 * 2f), rung1Y, "Release", false);
            DrawContact(leftRailX + (spacing1 * 3f), rung1Y, "/Takeover", true);

            // Rung 0001: Fact condition(s) and OTE Output Action
            float rung2Y = bounds.Top + 68f;
            g.DrawString("0001", font, idleBrush, leftRailX + 4f, rung2Y - 14f);
            g.DrawLine(currentPen, leftRailX, rung2Y, rightRailX, rung2Y);

            var firstCond = conditions?.FirstOrDefault();
            string condTag = firstCond != null ? $"{firstCond.Fact} {firstCond.Operator} {firstCond.Value}" : "StateReady";
            if (condTag.Length > 20) condTag = condTag[..18] + "..";

            float spacing2 = (rightRailX - leftRailX) / 3f;
            DrawContact(leftRailX + (spacing2 * 1f), rung2Y, condTag, false);

            string actionTag = !string.IsNullOrWhiteSpace(actionName) ? actionName : "EXEC";
            if (actionTag.Length > 12) actionTag = actionTag[..10] + "..";
            DrawCoil(leftRailX + (spacing2 * 2f), rung2Y, actionTag);
        }
        finally
        {
            g.Restore(state);
        }
    }
}
