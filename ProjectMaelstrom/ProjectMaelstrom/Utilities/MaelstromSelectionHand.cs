using System.Diagnostics;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Drawing.Text;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal readonly record struct SelectionHandCard(string Id, float Expansion);
internal readonly record struct SelectionHandSlot(string Id, RectangleF Bounds);

internal static class SelectionHandLayout
{
    internal static RectangleF Face => new(0, 0, 224, 368);
    internal static RectangleF Gear => new(Face.Width - 30, 6, 24, 24);

    internal static SelectionHandSlot[] Place(RectangleF lane, IReadOnlyList<SelectionHandCard> hand,
        SizeF resting, SizeF expanded, float gap)
    {
        if (hand.Count == 0 || lane.Width <= 0 || lane.Height <= 0) return [];
        var sizes = hand.Select(card =>
        {
            var amount = Math.Clamp(card.Expansion, 0, 1);
            return new SizeF(resting.Width + (expanded.Width - resting.Width) * amount,
                resting.Height + (expanded.Height - resting.Height) * amount);
        }).ToArray();
        var width = sizes.Sum(size => size.Width) + (hand.Count - 1) * gap;
        var scale = Math.Min(1, Math.Min(lane.Width / width, lane.Height / sizes.Max(size => size.Height)));
        var x = lane.Left + (lane.Width - width * scale) / 2;
        var slots = new SelectionHandSlot[hand.Count];
        for (int i = 0; i < hand.Count; i++)
        {
            var size = new SizeF(sizes[i].Width * scale, sizes[i].Height * scale);
            slots[i] = new(hand[i].Id, new(x, lane.Top + (lane.Height - size.Height) / 2, size.Width, size.Height));
            x += size.Width + gap * scale;
        }
        return slots;
    }

    internal static int HoverIndex(RectangleF lane, IReadOnlyList<SelectionHandSlot> restingSlots, PointF pointer,
        int current)
    {
        if (!lane.Contains(pointer) || restingSlots.Count == 0 || pointer.X < restingSlots[0].Bounds.Left ||
            pointer.X >= restingSlots[^1].Bounds.Right) return -1;
        for (int i = 0; i < restingSlots.Count - 1; i++)
        {
            var left = restingSlots[i].Bounds;
            var boundary = (left.Right + restingSlots[i + 1].Bounds.Left) / 2;
            var margin = Math.Clamp(left.Width * .035f, 2, 5);
            if (Math.Abs(pointer.X - boundary) <= margin && (current == i || current == i + 1)) return current;
            if (pointer.X < boundary) return i;
        }
        return restingSlots.Count - 1;
    }

    internal static RectangleF SettingsBounds(RectangleF card)
    {
        if (card.Width < 66 || card.Height < 94) return RectangleF.Empty;
        var gear = Gear;
        var x = card.Width / Face.Width;
        var y = card.Height / Face.Height;
        return new(card.Left + gear.Left * x, card.Top + gear.Top * y, gear.Width * x, gear.Height * y);
    }
}

/// <summary>Transfers expansion from the current sizes, using elapsed time instead of timer tick counts.</summary>
internal sealed class SelectionHandMotion(int count)
{
    private const double DurationMs = 145;
    private readonly float[] _sizes = new float[count];
    private readonly float[] _start = new float[count];
    private double _elapsedMs = DurationMs;

    internal int Focus { get; private set; } = -1;
    internal float this[int index] => _sizes[index];
    internal bool Moving => _elapsedMs < DurationMs;

    internal void Retarget(int focus)
    {
        if (focus < -1 || focus >= _sizes.Length) throw new ArgumentOutOfRangeException(nameof(focus));
        if (focus == Focus) return;
        _sizes.CopyTo(_start, 0);
        Focus = focus;
        _elapsedMs = 0;
    }

    internal void Advance(double elapsedMs)
    {
        if (!Moving || !double.IsFinite(elapsedMs) || elapsedMs <= 0) return;
        _elapsedMs = Math.Min(DurationMs, _elapsedMs + elapsedMs);
        var t = (float)(_elapsedMs / DurationMs);
        var ease = t * t * (3 - 2 * t);
        for (int i = 0; i < _sizes.Length; i++)
            _sizes[i] = _start[i] + ((i == Focus ? 1 : 0) - _start[i]) * ease;
    }
}

/// <summary>Card hand shared by the standalone preview and the native Spellbook.</summary>
internal sealed class MaelstromSelectionHand : UserControl
{
    private static readonly Color Background = Color.FromArgb(7, 16, 32);
    private static readonly Color Gold = Color.FromArgb(225, 183, 91);
    private static readonly Color Parchment = Color.FromArgb(243, 225, 177);
    private static readonly SizeF Expanded = SelectionHandLayout.Face.Size;
    private static readonly SizeF Resting = new(152, 152 * Expanded.Height / Expanded.Width);
    private readonly JobCardSpec[] _cards;
    private readonly JobRoutineInfo?[] _info;
    private readonly string[] _requirements;
    private readonly string _dataRoot;
    private readonly string _gameId;
    private readonly Action<JobCardSpec>? _openSettings;
    private readonly Action<JobCardSpec>? _activateCard;
    private readonly Dictionary<(string RoutineId, string? ArtworkId), Bitmap?> _art;
    private readonly SelectionHandCard[] _resting;
    private readonly SelectionHandMotion _motion;
    private readonly Font _titleFont = new(W101CardArtwork.ResolveTitleFontFamily(), 18, FontStyle.Bold);
    private readonly Font _cardFont = new("Georgia", 9, FontStyle.Bold);
    private readonly Font _compactCardFont = new("Segoe UI", 8, FontStyle.Bold);
    private readonly Font _rulesFont = new("Segoe UI", 8.5f, FontStyle.Regular);
    private readonly System.Windows.Forms.Timer _animation = new() { Interval = 16 };
    private readonly Bitmap? _galaxy = LoadImage("Maelstrom.SelectionHand.Galaxy.jpg");
    private Bitmap? _background;
    private long _lastTick = Stopwatch.GetTimestamp();
    private int _selected = -1;

    internal MaelstromSelectionHand(JobCardSpec[] cards, string gameId, string dataRoot,
        IReadOnlyList<JobRoutineInfo> routines, Action<JobCardSpec>? openSettings = null, Action<JobCardSpec>? activateCard = null)
    {
        _cards = cards;
        _dataRoot = dataRoot;
        _gameId = gameId;
        _openSettings = openSettings;
        _activateCard = activateCard;
        var catalog = routines.ToDictionary(info => info.Id, StringComparer.Ordinal);
        _info = cards.Select(card => catalog.GetValueOrDefault(card.RoutineId)).ToArray();
        _requirements = cards.Select((card, index) => W101CardArtwork.RequirementSummary(card, _info[index])).ToArray();
        _art = cards.Select(card => (card.RoutineId, card.ArtworkId)).Distinct()
            .ToDictionary(key => key, key => W101CardArtwork.LoadCardIllustration(key.RoutineId, key.ArtworkId, dataRoot));
        _resting = cards.Select(card => new SelectionHandCard(card.Id, 0)).ToArray();
        _motion = new(cards.Length);
        ClientSize = new(1020, 508);
        AccessibleName = "Routine hand";
        Font = SystemFonts.MessageBoxFont!;
        SetStyle(ControlStyles.SupportsTransparentBackColor, true);
        BackColor = _openSettings is null ? Background : Color.Transparent;
        TabStop = true;
        DoubleBuffered = true;
        ResizeRedraw = true;
        _animation.Tick += (_, _) =>
        {
            AdvanceClock();
            Invalidate();
            if (!_motion.Moving) _animation.Stop();
        };
    }

    internal static void Preview(string deckPath, string? imagePath, bool sweep = false)
    {
        var deck = JsonSerializer.Deserialize<JobDeckDocument>(GameExperiments.BoundedBytes(deckPath, 65536), JobDeckRules.Json);
        if (deck is not { Cards.Length: > 0 and <= 64 }) throw new InvalidDataException("Choose a saved Maelstrom deck.");
        var cards = deck.Cards.Where(card => card is { InDeck: true }).ToArray();
        if (cards.Length == 0 || cards.Any(card => string.IsNullOrWhiteSpace(card.Id) || string.IsNullOrWhiteSpace(card.Title)) ||
            cards.Select(card => card.Id).Distinct(StringComparer.Ordinal).Count() != cards.Length)
            throw new InvalidDataException("Deal cards with unique IDs into the deck before previewing it.");
        using var hand = new MaelstromSelectionHand(cards, deck.GameId, Path.GetDirectoryName(Path.GetFullPath(deckPath))!,
            JobDeckRoutines.Create().Select(routine => routine.Info).ToArray());
        if (sweep && imagePath is { } folder)
        {
            hand.RenderSweep(folder);
            return;
        }
        if (imagePath is null)
        {
            using var window = new Form { Text = "Maelstrom · Choose a routine", ClientSize = hand.ClientSize, MinimumSize = new(520, 442) };
            hand.Dock = DockStyle.Fill;
            window.Controls.Add(hand);
            window.ActiveControl = hand;
            Application.Run(window);
            return;
        }
        hand._motion.Retarget(cards.Length / 2);
        hand._motion.Advance(200);
        hand.SavePreview(imagePath);
    }

    private RectangleF Lane => _openSettings is null
        ? new(30, 68, ClientSize.Width - 60, ClientSize.Height - 109)
        : new(12, 12, ClientSize.Width - 24, ClientSize.Height - 24);
    private SelectionHandSlot[] RestingSlots() => SelectionHandLayout.Place(Lane, _resting, Resting, Expanded, 12);
    private SelectionHandSlot[] Slots() => SelectionHandLayout.Place(Lane,
        _cards.Select((card, index) => new SelectionHandCard(card.Id, _motion[index])).ToArray(), Resting, Expanded, 12);

    private int Hover(PointF point)
    {
        var resting = RestingSlots();
        var candidate = SelectionHandLayout.HoverIndex(Lane, resting, point, _motion.Focus);
        if (candidate >= 0 || _motion.Focus < 0) return candidate;
        return Slots()[_motion.Focus].Bounds.Contains(point) ? _motion.Focus : -1;
    }

    private void AdvanceClock()
    {
        var tick = Stopwatch.GetTimestamp();
        _motion.Advance(Stopwatch.GetElapsedTime(_lastTick, tick).TotalMilliseconds);
        _lastTick = tick;
    }

    private void Retarget(int target)
    {
        if (_motion.Focus == target) return;
        AdvanceClock();
        _motion.Retarget(target);
        _animation.Start();
    }

    protected override void OnMouseMove(MouseEventArgs e)
    {
        base.OnMouseMove(e);
        Retarget(Hover(e.Location));
    }

    protected override void OnMouseLeave(EventArgs e)
    {
        base.OnMouseLeave(e);
        Retarget(-1);
    }

    protected override void OnMouseClick(MouseEventArgs e)
    {
        base.OnMouseClick(e);
        if (e.Button != MouseButtons.Left) return;
        var slots = Slots();
        var index = Array.FindIndex(slots, slot => slot.Bounds.Contains(e.Location));
        if (index >= 0 && _info[index] is not null && SelectionHandLayout.SettingsBounds(slots[index].Bounds).Contains(e.Location))
        {
            OpenSettings(index);
            return;
        }
        _selected = index;
        Invalidate();
        if (index >= 0) _activateCard?.Invoke(_cards[index]);
    }

    protected override bool ProcessCmdKey(ref Message message, Keys keyData)
    {
        if (keyData is Keys.Left or Keys.Right)
        {
            Retarget(_motion.Focus < 0 ? (keyData == Keys.Right ? 0 : _cards.Length - 1)
                : Math.Clamp(_motion.Focus + (keyData == Keys.Right ? 1 : -1), 0, _cards.Length - 1));
            return true;
        }
        if (keyData == Keys.F2 && (_motion.Focus >= 0 || _selected >= 0))
        {
            OpenSettings(_motion.Focus >= 0 ? _motion.Focus : _selected);
            return true;
        }
        if (keyData != Keys.Enter || _motion.Focus < 0) return base.ProcessCmdKey(ref message, keyData);
        _selected = _motion.Focus;
        Invalidate();
        return true;
    }

    private void OpenSettings(int index)
    {
        if (_info[index] is null) return;
        if (_openSettings is not null)
        {
            _openSettings(_cards[index]);
            return;
        }
        try
        {
            using var editor = new CardPrototypeForm(_dataRoot, _gameId, initialCard: _cards[index]);
            editor.ShowDialog(this);
        }
        catch (InvalidDataException error)
        {
            MessageBox.Show(this, error.Message, "Card settings", MessageBoxButtons.OK, MessageBoxIcon.Information);
        }
    }

    protected override void OnPaint(PaintEventArgs e)
    {
        base.OnPaint(e);
        PaintHand(e.Graphics);
    }

    private void PaintHand(Graphics graphics)
    {
        graphics.SmoothingMode = SmoothingMode.AntiAlias;
        graphics.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;
        if (ClientSize.Width <= 0 || ClientSize.Height <= 0) return;
        if (_openSettings is null)
        {
            if (_background is null || _background.Size != ClientSize)
            {
                _background?.Dispose();
                _background = CreateBackground(ClientSize);
            }
            graphics.DrawImageUnscaled(_background, 0, 0);
            W101CardArtwork.DrawIcon(graphics, new(31, 16, 25, 25), "maelstrom", Gold);
            TextRenderer.DrawText(graphics, "Choose a routine", _titleFont, new Rectangle(68, 11, ClientSize.Width - 98, 35),
                Parchment, TextFormatFlags.VerticalCenter | TextFormatFlags.EndEllipsis);
            using var divider = new Pen(Color.FromArgb(103, 225, 183, 91));
            graphics.DrawLine(divider, 30, 53, ClientSize.Width - 30, 53);
            TextRenderer.DrawText(graphics, "Enter to select · F2 for settings", Font,
                new Rectangle(30, ClientSize.Height - 36, ClientSize.Width - 60, 24),
                Parchment, TextFormatFlags.VerticalCenter | TextFormatFlags.EndEllipsis);
        }
        var slots = Slots();
        for (int i = 0; i < slots.Length; i++)
            PaintCard(graphics, slots[i].Bounds, i);
    }

    private void PaintCard(Graphics graphics, RectangleF slot, int index)
    {
        var bounds = SelectionHandLayout.Face;
        var state = graphics.Save();
        try
        {
            // Draw one face in card coordinates so hover also scales the glyphs and keeps the same artwork crop.
            graphics.TranslateTransform(slot.Left, slot.Top);
            graphics.ScaleTransform(slot.Width / bounds.Width, slot.Height / bounds.Height);
            var amount = _motion[index];
            var frameInk = _selected == index ? Color.FromArgb(255, 231, 159) : Color.FromArgb(174 + (int)(80 * amount), Gold);
            var shadowBounds = bounds;
            shadowBounds.Offset(0, 4);
            using var shadow = new SolidBrush(Color.FromArgb(135, 4, 9, 19));
            using var shadowPath = Rounded(shadowBounds, 9);
            graphics.FillPath(shadow, shadowPath);
            using var face = Rounded(bounds, 9);
            using var fill = new LinearGradientBrush(bounds, Color.FromArgb(29, 51, 76), Color.FromArgb(11, 24, 43), 90f);
            graphics.FillPath(fill, face);
            using var border = new Pen(frameInk, _selected == index ? 3 : 1.2f + amount * 1.4f);
            graphics.DrawPath(border, face);
            if (slot.Width >= 44 && slot.Height >= 62)
                PaintCardContents(graphics, bounds, _cards[index], _info[index], _requirements[index],
                    !SelectionHandLayout.SettingsBounds(slot).IsEmpty);
        }
        finally
        {
            graphics.Restore(state);
        }
    }

    private void PaintCardContents(Graphics graphics, RectangleF bounds, JobCardSpec card, JobRoutineInfo? info, string requirements, bool showGear)
    {
        var inner = RectangleF.Inflate(bounds, -11, -11);
        const float titleHeight = 35;
        const float footerHeight = 22;
        const float sectionGap = 3;
        var title = new RectangleF(inner.Left, inner.Top, inner.Width, titleHeight);
        var frame = new RectangleF(inner.Left, title.Bottom + sectionGap, inner.Width, inner.Height * .37f);
        var footer = new RectangleF(inner.Left, frame.Bottom + sectionGap, inner.Width, footerHeight);

        using var brass = new Pen(Gold, 1.2f);
        using var liner = new Pen(Color.FromArgb(144, 177, 166, 126));
        using var paper = new LinearGradientBrush(title, Color.FromArgb(246, 232, 199), Color.FromArgb(218, 191, 139), 90f);
        graphics.FillRectangle(paper, title);
        graphics.DrawRectangle(brass, title.X, title.Y, title.Width, title.Height);
        var titleBounds = Rectangle.Round(RectangleF.Inflate(title, -4, 0));
        if (showGear && info is not null)
        {
            var gear = SelectionHandLayout.Gear;
            titleBounds.Width = Math.Max(1, (int)gear.Left - titleBounds.X - 2);
            using var button = new SolidBrush(Color.FromArgb(19, 37, 58));
            graphics.FillEllipse(button, gear);
            graphics.DrawEllipse(brass, gear);
            W101CardArtwork.DrawIcon(graphics, RectangleF.Inflate(gear, -2, -2), "gear", Parchment);
        }
        PaintCardTitle(graphics, W101CardArtwork.DisplayTitle(card), titleBounds, Rectangle.Round(RectangleF.Inflate(title, -4, 0)));

        var picture = RectangleF.Inflate(frame, -3, -3);
        using var artWell = new SolidBrush(Color.FromArgb(5, 14, 24));
        graphics.FillRectangle(artWell, frame);
        if (_art.GetValueOrDefault((card.RoutineId, card.ArtworkId)) is { } illustration)
        {
            W101CardArtwork.DrawIllustration(graphics, picture, illustration);
        }
        else
        {
            W101CardArtwork.DrawDefaultCardArtwork(graphics, picture);
        }
        graphics.DrawRectangle(brass, frame.X, frame.Y, frame.Width, frame.Height);
        graphics.DrawRectangle(liner, picture.X, picture.Y, picture.Width, picture.Height);

        using var footerFill = new SolidBrush(Color.FromArgb(17, 34, 53));
        graphics.FillRectangle(footerFill, footer);
        graphics.DrawLine(liner, footer.Left, footer.Top, footer.Right, footer.Top);
        using var captionInk = new SolidBrush(Parchment);
        using var captionFormat = new StringFormat
        {
            Alignment = StringAlignment.Center,
            LineAlignment = StringAlignment.Center,
            Trimming = StringTrimming.EllipsisWord,
            FormatFlags = StringFormatFlags.NoWrap
        };
        var caption = CardType(info);
        if (_activateCard is not null && card.InDeck) caption += $" · ×{card.Runs} dealt";
        graphics.DrawString(caption, Font, captionInk, RectangleF.Inflate(footer, -3, 0), captionFormat);

        var rules = new RectangleF(inner.Left, footer.Bottom + sectionGap, inner.Width, inner.Bottom - footer.Bottom - sectionGap);
        PaintRules(graphics, rules, info?.Description ?? "This routine has no local catalog description.", requirements);
    }

    private void PaintRules(Graphics graphics, RectangleF bounds, string description, string requirements)
    {
        using var format = new StringFormat { Trimming = StringTrimming.EllipsisWord, FormatFlags = StringFormatFlags.LineLimit };
        using var background = new SolidBrush(Color.FromArgb(238, 226, 193));
        using var border = new Pen(Color.FromArgb(177, 149, 93));
        using var ink = new SolidBrush(Color.FromArgb(20, 35, 49));
        graphics.FillRectangle(background, bounds);
        graphics.DrawRectangle(border, bounds.X, bounds.Y, bounds.Width, bounds.Height);

        var text = RectangleF.Inflate(bounds, -5, -4);
        var rulesHeight = requirements.Length == 0 ? 0 : Math.Min(text.Height / 2,
            graphics.MeasureString(requirements, _compactCardFont, (int)text.Width, format).Height + 5);
        var effect = RectangleF.FromLTRB(text.Left, text.Top, text.Right, text.Bottom - rulesHeight);
        graphics.DrawString(description, _rulesFont, ink, effect, format);
        if (rulesHeight == 0) return;

        graphics.DrawLine(border, text.Left, effect.Bottom, text.Right, effect.Bottom);
        var condition = RectangleF.FromLTRB(text.Left, effect.Bottom + 3, text.Right, text.Bottom);
        using var requirementInk = new SolidBrush(Color.FromArgb(82, 55, 28));
        graphics.DrawString(requirements, _compactCardFont, requirementInk, condition, format);
    }

    private void PaintCardTitle(Graphics graphics, string name, Rectangle besideGear, Rectangle title)
    {
        using var format = new StringFormat
        {
            Alignment = StringAlignment.Center,
            LineAlignment = StringAlignment.Center,
            Trimming = StringTrimming.EllipsisWord,
            FormatFlags = StringFormatFlags.NoWrap
        };
        using var ink = new SolidBrush(Color.FromArgb(23, 37, 54));
        if (graphics.MeasureString(name, _cardFont).Width <= besideGear.Width)
        {
            graphics.DrawString(name, _cardFont, ink, besideGear, format);
            return;
        }

        var split = name.LastIndexOf(' ');
        while (split > 0 && graphics.MeasureString(name[..split], _compactCardFont).Width > besideGear.Width)
            split = name.LastIndexOf(' ', split - 1);
        if (split <= 0 || besideGear.Height < _compactCardFont.Height * 2 ||
            graphics.MeasureString(name, _compactCardFont).Width <= besideGear.Width)
        {
            graphics.DrawString(name, _compactCardFont, ink, besideGear, format);
            return;
        }

        besideGear.Height /= 2;
        var lower = Rectangle.FromLTRB(title.Left, besideGear.Bottom, title.Right, title.Bottom);
        graphics.DrawString(name[..split], _compactCardFont, ink, besideGear, format);
        graphics.DrawString(name[(split + 1)..], _compactCardFont, ink, lower, format);
    }

    internal static string CardType(JobRoutineInfo? info) => info?.Collection is { } collection
        ? collection.StartsWith("W101 ", StringComparison.Ordinal) ? collection[5..] : collection
        : "Custom routine";

    private static Bitmap? LoadImage(string name)
    {
        using var resource = typeof(MaelstromSelectionHand).Assembly.GetManifestResourceStream(name);
        if (resource is null) return null;
        using var image = Image.FromStream(resource);
        return new Bitmap(image);
    }

    private Bitmap CreateBackground(Size size)
    {
        var image = new Bitmap(size.Width, size.Height);
        using var graphics = Graphics.FromImage(image);
        graphics.Clear(Background);
        if (_galaxy is { } galaxy)
        {
            graphics.InterpolationMode = InterpolationMode.HighQualityBicubic;
            var scale = Math.Max((float)size.Width / galaxy.Width, (float)size.Height / galaxy.Height);
            var width = galaxy.Width * scale;
            var height = galaxy.Height * scale;
            graphics.DrawImage(galaxy, new RectangleF((size.Width - width) / 2, (size.Height - height) / 2, width, height));
        }
        var bounds = new Rectangle(Point.Empty, size);
        using var shade = new LinearGradientBrush(bounds, Color.FromArgb(58, Background), Color.FromArgb(118, Background), 90f)
        {
            InterpolationColors = new ColorBlend
            {
                Colors = [Color.FromArgb(58, Background), Color.FromArgb(12, Background), Color.FromArgb(118, Background)],
                Positions = [0, .58f, 1]
            }
        };
        graphics.FillRectangle(shade, bounds);
        return image;
    }

    private static GraphicsPath Rounded(RectangleF bounds, float radius)
    {
        var diameter = Math.Min(radius * 2, Math.Min(bounds.Width, bounds.Height));
        var path = new GraphicsPath();
        path.AddArc(bounds.Left, bounds.Top, diameter, diameter, 180, 90);
        path.AddArc(bounds.Right - diameter, bounds.Top, diameter, diameter, 270, 90);
        path.AddArc(bounds.Right - diameter, bounds.Bottom - diameter, diameter, diameter, 0, 90);
        path.AddArc(bounds.Left, bounds.Bottom - diameter, diameter, diameter, 90, 90);
        path.CloseFigure();
        return path;
    }

    private void SavePreview(string path, PointF? cursor = null)
    {
        using var image = new Bitmap(ClientSize.Width, ClientSize.Height);
        using var graphics = Graphics.FromImage(image);
        PaintHand(graphics);
        if (cursor is { } point)
        {
            using var trace = new SolidBrush(Color.FromArgb(255, 243, 199));
            using var outline = new Pen(Color.FromArgb(50, 33, 40), 1.5f);
            var dot = new RectangleF(point.X - 4, point.Y - 4, 8, 8);
            graphics.FillEllipse(trace, dot);
            graphics.DrawEllipse(outline, dot);
        }
        using var destination = new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.None);
        image.Save(destination, ImageFormat.Png);
    }

    private void RenderSweep(string folder)
    {
        if (Directory.Exists(folder) || File.Exists(folder)) throw new IOException("Choose a new sweep folder.");
        Directory.CreateDirectory(folder);
        var resting = RestingSlots();
        var left = resting[0].Bounds.Left + 12;
        var right = resting[^1].Bounds.Right - 12;
        var y = Lane.Top + Lane.Height / 2;
        var notes = new List<object>(84);
        for (int frame = 0; frame < 84; frame++)
        {
            var fraction = frame < 36 ? Math.Clamp((frame - 4) / 27f, 0, 1) : Math.Clamp((67 - frame) / 27f, 0, 1);
            PointF? cursor = frame < 73 ? new(left + (right - left) * fraction, y) : null;
            _motion.Retarget(cursor is { } point ? Hover(point) : -1);
            _motion.Advance(1000d / 60);
            notes.Add(new { frame, focus = _motion.Focus, sizes = _cards.Select((_, index) => _motion[index]).ToArray() });
            SavePreview(Path.Combine(folder, $"frame-{frame:000}.png"), cursor);
        }
        GameExperiments.WriteNew(Path.Combine(folder, "sweep.json"), new { framesPerSecond = 60, frames = notes, inputsSent = 0 });
    }

    protected override void Dispose(bool disposing)
    {
        if (disposing && !IsDisposed)
        {
            _animation.Dispose();
            _titleFont.Dispose();
            _cardFont.Dispose();
            _compactCardFont.Dispose();
            _rulesFont.Dispose();
            _background?.Dispose();
            _galaxy?.Dispose();
            foreach (var art in _art.Values) art?.Dispose();
        }
        base.Dispose(disposing);
    }
}
