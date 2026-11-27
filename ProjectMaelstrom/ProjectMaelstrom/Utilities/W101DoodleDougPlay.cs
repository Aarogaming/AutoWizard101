using System.Drawing.Imaging;
using System.Runtime.InteropServices;

namespace ProjectMaelstrom.Utilities;

internal enum DoodleCell { Dirt, Tunnel, Gem, Rock, Doug, Enemy }

/// <summary>Native Doodle Doug play on the calibrated 15×10 dig grid. Doug digs by moving, collects every
/// gem, avoids enemies (touching one costs a heart) and never digs directly under a boulder.</summary>
internal static class W101DoodleDougPlay
{
    internal const string ReportName = "doodle-doug-play.json";
    internal const int Columns = 15;
    internal const int Rows = 10;
    internal const double FreshMs = 160;
    internal const double MaximumDurationMs = 10 * 60 * 1000;

    // Grid in normalized window coordinates, measured on the 2026-11-26 board capture (1280×690 evidence,
    // same layout at 2544×1372): first dirt cell top-left and one cell's size.
    internal const double LeftN = 445.5 / 1280, TopN = 238.0 / 690, CellWN = 26.0 / 1280, CellHN = 26.0 / 690;

    internal sealed record Board(DoodleCell[,] Cells, Point? Doug, IReadOnlyList<Point> Enemies, IReadOnlyList<Point> Gems, double DirtFraction);
    internal sealed record Step(string Key, int HoldMs, bool Bomb = false);

    /// <summary>Positive board evidence: the sky strip directly above the dig grid. Measured 95-100% sky-blue on
    /// board frames (even with a miner on it) and 0-1.4% on the instructions/High Scores scroll, sigil and selector.</summary>
    internal static Rectangle SkyStripBounds(Size capture) => Rectangle.Round(RectangleF.FromLTRB(
        (float)(LeftN * capture.Width), (float)(214.0 / 690 * capture.Height),
        (float)((LeftN + CellWN * Columns) * capture.Width), (float)(234.0 / 690 * capture.Height)));
    internal const double BoardSkyMinimum = 0.6;

    internal static double SkyStripFraction(byte[] bgra, int width, int height, int stride)
    {
        int sky = 0, n = 0;
        for (var y = 0; y < height; y += 2)
        for (var x = 0; x < width; x += 2)
        {
            var i = y * stride + x * 4;
            byte b = bgra[i], g = bgra[i + 1], r = bgra[i + 2];
            n++;
            if (b > 170 && b > r + 30 && g > r) sky++;
        }
        return n == 0 ? 0 : sky / (double)n;
    }

    internal static Rectangle GridBounds(Size capture) => Rectangle.Round(RectangleF.FromLTRB(
        (float)(LeftN * capture.Width), (float)(TopN * capture.Height),
        (float)((LeftN + CellWN * Columns) * capture.Width), (float)((TopN + CellHN * Rows) * capture.Height)));

    // Gem cells measure 31–37% of pixels with this red (2026-11-26 capture); stricter red caught only ~12%.
    internal static bool IsGemRed(byte r, byte g, byte b) => r > 150 && r - g > 70 && r - b > 60;
    internal static bool IsSkin(byte r, byte g, byte b) => r > 200 && g > 150 && g < 215 && b > 100 && b < 175 && r - b > 50;
    internal static bool IsTunnel(byte r, byte g, byte b) => r < 90 && g < 70 && b < 60 && r >= b;
    internal static bool IsRock(byte r, byte g, byte b) => r is > 70 and < 150 && g is > 40 and < 100 && b is > 20 and < 75 && r - b > 35 && r - g > 15;
    internal static bool IsDirt(byte r, byte g, byte b) => r > 150 && g is > 100 and < 180 && b is > 50 and < 130 && r - b > 60;
    // Helmet yellow measures g 188-224, b 16-64; bright top-row dirt reaches g ~173 with b ~80.
    internal static bool IsHelmet(byte r, byte g, byte b) => r > 200 && g > 185 && b < 70;
    internal static bool IsDragon(byte r, byte g, byte b) => g > 120 && g > r + 25 && g > b + 25;
    // Saturated snake blue; the pale sky strip at the top of the grid (high green) must not match.
    internal static bool IsSnake(byte r, byte g, byte b) => b > 140 && r < 110 && b > g + 60;

    /// <summary>Classifies each grid cell from the grid crop (BGRA). Doug is the red cell with skin;
    /// gems are red without skin; enemies are helmet yellow, dragon green or snake blue.</summary>
    internal static Board Read(byte[] bgra, int width, int height, int stride)
    {
        var cells = new DoodleCell[Columns, Rows];
        Point? doug = null;
        var dougScore = 0;
        var enemies = new List<Point>();
        var gems = new List<Point>();
        var dirtCells = 0;
        double skinPixels = 0, skinX = 0, skinY = 0;
        var cw = width / (double)Columns;
        var ch = height / (double)Rows;
        for (var cy = 0; cy < Rows; cy++)
        for (var cx = 0; cx < Columns; cx++)
        {
            int red = 0, skin = 0, tunnel = 0, rock = 0, dirt = 0, enemy = 0, n = 0;
            var x0 = (int)(cx * cw + cw * 0.15);
            var x1 = (int)((cx + 1) * cw - cw * 0.15);
            var y0 = (int)(cy * ch + ch * 0.15);
            var y1 = (int)((cy + 1) * ch - ch * 0.15);
            for (var y = y0; y < y1; y += 2)
            for (var x = x0; x < x1; x += 2)
            {
                var i = y * stride + x * 4;
                byte b = bgra[i], g = bgra[i + 1], r = bgra[i + 2];
                n++;
                if (IsGemRed(r, g, b)) red++;
                else if (IsSkin(r, g, b)) skin++;
                else if (IsHelmet(r, g, b) || IsDragon(r, g, b) || IsSnake(r, g, b)) enemy++;
                else if (IsTunnel(r, g, b)) tunnel++;
                else if (IsRock(r, g, b)) rock++;
                else if (IsDirt(r, g, b)) dirt++;
            }
            if (n == 0) continue;
            DoodleCell kind;
            // Live 2544×1372 measurements: Doug 26% skin / 6% red; miner 17% helmet; gem 53% red;
            // boulder 35% rock + 47% dark shadow (so rock wins over tunnel at a lower share).
            if (skin > n * 0.15) kind = DoodleCell.Doug;
            else if (enemy > n * 0.05) kind = DoodleCell.Enemy;
            else if (red > n * 0.25) kind = DoodleCell.Gem;
            else if (rock > n * 0.20) kind = DoodleCell.Rock;
            else if (tunnel > n * 0.35) kind = DoodleCell.Tunnel;
            else kind = DoodleCell.Dirt;
            if (kind == DoodleCell.Doug)
            {
                var score = red + skin;
                if (score > dougScore) { dougScore = score; doug = new(cx, cy); }
                kind = DoodleCell.Tunnel;
            }
            if (kind == DoodleCell.Enemy) enemies.Add(new(cx, cy));
            if (kind == DoodleCell.Gem) gems.Add(new(cx, cy));
            skinPixels += skin;
            skinX += skin * (cx + 0.5);
            skinY += skin * (cy + 0.5);
            if (dirt > n * 0.5) dirtCells++;
            cells[cx, cy] = kind;
        }
        // While Doug walks he straddles two cells and neither passes the per-cell share, so locate him from
        // the centre of all skin pixels on the grid (only Doug has skin; at least ~half a cell's worth).
        if (doug is null && skinPixels >= 30)
        {
            var mx = Math.Clamp((int)(skinX / skinPixels), 0, Columns - 1);
            var my = Math.Clamp((int)(skinY / skinPixels), 0, Rows - 1);
            doug = new(mx, my);
            if (cells[mx, my] is DoodleCell.Dirt or DoodleCell.Gem) cells[mx, my] = DoodleCell.Tunnel;
        }
        if (doug is { } d) cells[d.X, d.Y] = DoodleCell.Doug;
        return new(cells, doug, enemies, gems, dirtCells / (double)(Columns * Rows));
    }

    private static readonly (int Dx, int Dy, string Key)[] Moves = [(0, -1, "UP"), (1, 0, "RIGHT"), (0, 1, "DOWN"), (-1, 0, "LEFT")];

    // Owner rule: ALWAYS be running away. Generous distances, and never stand near our own bomb.
    internal const int SafeTunnelSteps = 8;   // gem routes must stay at least this many enemy-steps away
    internal const int FleeTunnelSteps = 7;   // closer than this through the tunnels: flee first
    internal const int BombRadius = 2;        // cells around a dropped bomb treated as its blast
    internal const double BombFuseMs = 3500;  // how long that blast area stays off limits

    // Bomb budget. The live HUD showed 6 bombs (2026-11-26) and the instructions give 6; whether they refill per
    // life was not recorded, so the budget refills only on positive evidence of a new level and every SPACE
    // sent counts as spent (it can under-count bombs left, never over-spend them).
    internal const int BombsPerLevel = 6;
    internal const double LevelStableMs = 1000;   // the gem count must hold (within ±1) this long to count
    internal const int LevelGemRise = 3;          // a stable rise of this many gems means a new level

    /// <summary>Per-round memory: the last bomb dropped (so Doug never stands in his own blast) and the
    /// bomb budget for the current level.</summary>
    internal sealed class Memory
    {
        private readonly Queue<(double T, int Gems)> _gems = new();
        private int? _stableGems;

        internal double LastBombMs = double.NegativeInfinity;
        internal Point? BombCell;
        internal int BombsLeft = BombsPerLevel;
        internal int Refills;

        /// <summary>Feed the gem count of each positively seen board. Gems only fall within a level, so a
        /// count that rises by LevelGemRise and then holds for LevelStableMs is a new level: refill bombs.
        /// One-frame misreads (logged 10→16, 0→68 spikes) never hold, so they never refill.</summary>
        internal void ObserveGems(double now, int gems)
        {
            _gems.Enqueue((now, gems));
            while (_gems.Count > 0 && now - _gems.Peek().T > LevelStableMs) _gems.Dequeue();
            if (_gems.Count < 3 || now - _gems.Peek().T < LevelStableMs * 0.8) return;
            int low = int.MaxValue, high = int.MinValue;
            foreach (var (_, g) in _gems) { low = Math.Min(low, g); high = Math.Max(high, g); }
            if (high - low > 1) return;
            if (_stableGems is { } before && low >= before + LevelGemRise)
            {
                BombsLeft = BombsPerLevel;
                Refills++;
            }
            _stableGems = low;
        }
        internal bool BombLive(double now) => BombCell is not null && now - LastBombMs < BombFuseMs;
        internal bool InBlast(int x, int y, double now) =>
            BombLive(now) && Math.Abs(x - BombCell!.Value.X) + Math.Abs(y - BombCell.Value.Y) <= BombRadius;
    }
    internal const int BombTunnelSteps = 3;   // an enemy this close along the tunnel: drop a bomb in its path

    /// <summary>Enemy steps to every cell. Enemies travel only through dug tunnels (and Doug's own cell),
    /// so this is their real route to Doug, not a straight line. Unreachable cells stay at int.MaxValue.</summary>
    internal static int[,] EnemySteps(Board board)
    {
        var steps = new int[Columns, Rows];
        for (var x = 0; x < Columns; x++) for (var y = 0; y < Rows; y++) steps[x, y] = int.MaxValue;
        var queue = new Queue<Point>();
        foreach (var enemy in board.Enemies)
        {
            steps[enemy.X, enemy.Y] = 0;
            queue.Enqueue(enemy);
        }
        bool Walkable(int x, int y) => board.Cells[x, y] is DoodleCell.Tunnel or DoodleCell.Doug or DoodleCell.Gem or DoodleCell.Enemy;
        while (queue.Count > 0)
        {
            var at = queue.Dequeue();
            foreach (var (dx, dy, _) in Moves)
            {
                int nx = at.X + dx, ny = at.Y + dy;
                if (nx < 0 || ny < 0 || nx >= Columns || ny >= Rows || !Walkable(nx, ny) || steps[nx, ny] <= steps[at.X, at.Y] + 1) continue;
                steps[nx, ny] = steps[at.X, at.Y] + 1;
                queue.Enqueue(new(nx, ny));
            }
        }
        return steps;
    }

    /// <summary>Owner strategy: ALWAYS be running away. Enemies path through the dug tunnels, so distance is
    /// measured along those tunnels. Never stand in our own bomb's blast. Priorities: leave a live blast area;
    /// trap an enemy coming down the tunnel (only with a safe exit); flee while any enemy route is short
    /// (digging fresh dirt lengthens it); collect a gem only along a route far from every enemy route and
    /// any live blast; otherwise keep the distance growing. Never dig directly under a boulder.</summary>
    internal static Step? Choose(Board board, double now, Memory memory, ModuleVisualFrame? frame = null)
    {
        if (board.Doug is not { } doug) return null;
        var enemySteps = EnemySteps(board);
        var here = enemySteps[doug.X, doug.Y];
        bool Inside(int x, int y) => x >= 0 && y >= 0 && x < Columns && y < Rows;
        bool Diggable(int x, int y) => Inside(x, y) && board.Cells[x, y] is not (DoodleCell.Rock or DoodleCell.Enemy) &&
            !(y > 0 && board.Cells[x, y - 1] == DoodleCell.Rock);
        bool Open(int x, int y) => Diggable(x, y) && !memory.InBlast(x, y, now);
        int StepsAt(int x, int y) => board.Cells[x, y] == DoodleCell.Dirt
            ? (here == int.MaxValue ? int.MaxValue : here + 1) : enemySteps[x, y];
        int BlastDistance(int x, int y) => memory.BombCell is { } b && memory.BombLive(now)
            ? Math.Abs(x - b.X) + Math.Abs(y - b.Y) : int.MaxValue;

        // 1. Leave our own blast area first: move to the neighbour farthest from the bomb (not toward enemies).
        if (memory.InBlast(doug.X, doug.Y, now))
        {
            var escape = Moves.Where(m => Diggable(doug.X + m.Dx, doug.Y + m.Dy))
                .Select(m => (m.Key, Blast: BlastDistance(doug.X + m.Dx, doug.Y + m.Dy), Steps: StepsAt(doug.X + m.Dx, doug.Y + m.Dy)))
                .Where(c => c.Blast > BlastDistance(doug.X, doug.Y))
                .OrderByDescending(c => c.Steps >= here).ThenByDescending(c => c.Blast).FirstOrDefault();
            if (escape.Key is not null) return new(escape.Key, 70);
        }

        // 2. Trap an enemy coming along the tunnel, but only when there is a way out away from it.
        var exits = Moves.Count(m => Open(doug.X + m.Dx, doug.Y + m.Dy) && StepsAt(doug.X + m.Dx, doug.Y + m.Dy) >= here);
        if (here <= BombTunnelSteps && exits > 0 && !memory.BombLive(now) && memory.BombsLeft > 0)
        {
            memory.LastBombMs = now;
            memory.BombCell = doug;
            memory.BombsLeft--;
            return new("SPACE", 40, Bomb: true);
        }

        // 3. Always be running away: while any enemy route is short, take the neighbour farthest along it,
        //    preferring fresh dirt (it extends their route), never toward them, never into a live blast.
        if (here < FleeTunnelSteps)
        {
            var best = Moves.Where(m => Open(doug.X + m.Dx, doug.Y + m.Dy))
                .Select(m => (m.Key, Steps: StepsAt(doug.X + m.Dx, doug.Y + m.Dy),
                    Dirt: board.Cells[doug.X + m.Dx, doug.Y + m.Dy] == DoodleCell.Dirt))
                .Where(c => c.Steps >= here)
                .OrderByDescending(c => c.Dirt).ThenByDescending(c => c.Steps).FirstOrDefault();
            if (best.Key is not null) return new(best.Key, 70);
        }

        // 4. Gems: the existing DoodleDougMaze planner routes through time windows of enemy reach (from the
        //    current enemy cells), with boulder-fall and live-blast cells blocked. Without a frame (unit use),
        //    fall back to the local breadth-first search below.
        if (frame is not null && MazeGemStep(board, doug, frame, now, memory) is { } planned) return planned;
        // 4b. Fallback: shortest route whose every cell stays far from every enemy route and any live blast.
        bool Safe(int x, int y) => Open(x, y) && enemySteps[x, y] >= SafeTunnelSteps &&
            !board.Enemies.Any(e => Math.Abs(e.X - x) + Math.Abs(e.Y - y) <= 3);
        var first = new Dictionary<Point, string>();
        var queue = new Queue<Point>();
        var seen = new HashSet<Point> { doug };
        queue.Enqueue(doug);
        while (queue.Count > 0)
        {
            var at = queue.Dequeue();
            if (at != doug && board.Cells[at.X, at.Y] == DoodleCell.Gem) return new(first[at], 70);
            foreach (var (dx, dy, key) in Moves)
            {
                var next = new Point(at.X + dx, at.Y + dy);
                if (!seen.Add(next) || !Safe(next.X, next.Y)) continue;
                first[next] = at == doug ? key : first[at];
                queue.Enqueue(next);
            }
        }

        // 5. No safe gem: keep growing the distance from the nearest enemy while any is on the board.
        if (board.Enemies.Count > 0)
        {
            var away = Moves.Where(m => Open(doug.X + m.Dx, doug.Y + m.Dy))
                .Select(m => (m.Key, Steps: StepsAt(doug.X + m.Dx, doug.Y + m.Dy),
                    Far: board.Enemies.Min(e => Math.Abs(e.X - doug.X - m.Dx) + Math.Abs(e.Y - doug.Y - m.Dy))))
                .Where(c => c.Steps >= here)
                .OrderByDescending(c => c.Far).FirstOrDefault();
            var current = board.Enemies.Min(e => Math.Abs(e.X - doug.X) + Math.Abs(e.Y - doug.Y));
            if (away.Key is not null && away.Far > current) return new(away.Key, 70);
        }
        return null;
    }

    internal const double CellTimeMs = 350;      // one Doug step budget (traversal upper bound)
    internal const double EnemyCellTimeMs = 300; // assumed fastest enemy step (conservative reach)
    internal const int PlanWindows = 10;

    /// <summary>Gem step from DoodleDougMaze: maps the board (boulders are walls, dirt/tunnels open), bounds
    /// enemy reach per window from their current cells, blocks boulder-fall and live-blast cells, and plans.</summary>
    internal static Step? MazeGemStep(Board board, Point doug, ModuleVisualFrame frame, double now, Memory memory)
    {
        var cells = new DoodleDougCell[Rows][];
        for (var y = 0; y < Rows; y++)
        {
            cells[y] = new DoodleDougCell[Columns];
            for (var x = 0; x < Columns; x++)
                cells[y][x] = board.Cells[x, y] switch { DoodleCell.Rock => DoodleDougCell.Wall, DoodleCell.Gem => DoodleDougCell.Gem, _ => DoodleDougCell.Open };
        }
        var maze = new DoodleDougMazeFrame(frame, cells, doug);
        var blocked = new HashSet<Point>();
        for (var x = 0; x < Columns; x++)
            for (var y = 1; y < Rows; y++)
                if (board.Cells[x, y - 1] == DoodleCell.Rock) blocked.Add(new(x, y));      // digging here drops the boulder
        for (var x = 0; x < Columns; x++)
            for (var y = 0; y < Rows; y++)
                if (memory.InBlast(x, y, now)) blocked.Add(new(x, y));
        blocked.Remove(doug);
        var enemies = board.Enemies.Select((e, i) => (Key: "e" + i, e)).ToDictionary(p => p.Key, p => p.e);
        // Windows run from the frame time; the first must still leave a full step after now (planner contract).
        var ends = Enumerable.Range(1, PlanWindows).Select(i => Math.Max(now, frame.CapturedMs) + i * CellTimeMs).ToArray();
        var hazards = DoodleDougMaze.BoundHazardsFromCurrentEnemies(maze, new(frame, enemies), blocked, ends,
            new(EnemyCellTimeMs, ends[^1]));
        if (hazards is null) return null;
        var step = DoodleDougMaze.Plan(maze, hazards, now, CellTimeMs);
        if (step is null || step.Next == step.From) return null;
        return (step.Next.X - doug.X, step.Next.Y - doug.Y) switch
        {
            (0, -1) => new("UP", 70), (1, 0) => new("RIGHT", 70), (0, 1) => new("DOWN", 70), (-1, 0) => new("LEFT", 70), _ => null
        };
    }

    internal static async Task<FairgroundsPlayResult> RunAsync(FairgroundsPlayContext context, CancellationToken token)
    {
        var (owner, target, geometry, after, tag) = (context.Owner, context.Window, context.Geometry, context.AfterPlayMs, context.InputTag);
        var gate = new FairgroundsInputGate(context, "doodle-doug-gameplay");
        var path = Path.Combine(owner.Directory, ReportName);
        var origin = FrameTimeline.TimestampMs();
        var samples = new List<object>();
        var receipts = new List<object>();
        var reason = "grid-unavailable";
        int frames = 0, dougFrames = 0, moves = 0, bombs = 0, snapshots = 0;
        var natural = false;
        double lastStamp = after, lastDougMs = after, noBoardSince = double.NaN, lastSnapshotMs = double.NegativeInfinity;
        var grid = GridBounds(geometry);
        var skyStrip = SkyStripBounds(geometry);
        double boardSeenMs = double.NaN, boardLostSince = double.NaN;
        var memory = new Memory();
        var timing = new LoopTiming();
        var binding = new RoutineBinding(owner.Request.Target, $"capture-{geometry.Width}x{geometry.Height}", owner.Request.Id);
        using var endProbe = new FairgroundsEndProbe();

        try
        {
            if (!gate.Owned() || grid.Width < 100) return new(0, false);
            var clientSize = GameWindows.ClientSize(target);
            var pulse = new DodgeInputPulse(new WindowsDodgeKeySink(tag, watchSpace: true), gate.Owned);
            await using var capture = new WorkspaceCapture(target);
            if (capture.Size != geometry) return new(0, false);
            using var subscription = capture.Views.Subscribe(CaptureView.Real, 60);
            capture.Start();
            reason = "gameplay-window-ended";
            while (FrameTimeline.TimestampMs() - origin < MaximumDurationMs)
            {
                token.ThrowIfCancellationRequested();
                var epoch = gate.Epoch;
                var (owned, stop) = await gate.EnsureOwnedAsync(null, token).ConfigureAwait(false);
                if (!owned) { reason = stop!; break; }
                if (gate.Epoch != epoch) { lastStamp = FrameTimeline.TimestampMs(); lastDougMs = lastStamp; noBoardSince = double.NaN; continue; }
                Board? board = null;
                var panelShown = false;
                var skyShare = 0.0;
                var frameHash = new string('0', 64);
                double stamp = 0;
                using var readTime = CancellationTokenSource.CreateLinkedTokenSource(token);
                readTime.CancelAfter(500);
                try
                {
                    if (!await subscription.ReadAsync(frame =>
                    {
                        stamp = frame.Stamp.CapturedMs;
                        if (stamp <= lastStamp || FrameTimeline.TimestampMs() - stamp is < 0 or > FreshMs) return ValueTask.CompletedTask;
                        lastStamp = stamp;
                        using var crop = frame.Copy(CaptureView.Real, grid);
                        if (crop is null || Pixels(crop) is not { } px) return ValueTask.CompletedTask;
                        board = Read(px.Data, crop.Width, crop.Height, px.Stride);
                        frameHash = Convert.ToHexString(System.Security.Cryptography.SHA256.HashData(px.Data)).ToLowerInvariant();
                        // Framework end check on the full frame: shared PLAY! + close X means a panel replaced the board.
                        panelShown = endProbe.PanelShown(frame, stamp);
                        using (var strip = frame.Copy(CaptureView.Real, skyStrip))
                            if (strip is not null && Pixels(strip) is { } sp) skyShare = SkyStripFraction(sp.Data, strip.Width, strip.Height, sp.Stride);
                        if (stamp - lastSnapshotMs >= 10000 && snapshots < 90)
                        {
                            lastSnapshotMs = stamp;
                            crop.Save(Path.Combine(owner.Directory, $"doodle-doug-grid-{++snapshots:D3}.png"), ImageFormat.Png);
                        }
                        return ValueTask.CompletedTask;
                    }, readTime.Token).ConfigureAwait(false))
                    {
                        reason = "capture-ended";
                        break;
                    }
                }
                catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
                if (board is null) continue;
                var readDone = FrameTimeline.TimestampMs();
                frames++;
                if (board.Doug is not null) { dougFrames++; lastDougMs = stamp; }

                // A panel (High Scores, instructions) replaced the board: the round is over. Never send a key to it;
                // hand back so the wrapper claims rewards, presses PLAY! or closes to Idle.
                if (panelShown) { natural = true; reason = "end-panel-templates"; break; }
                // Positive board evidence is required for any input: the sky strip above the grid is visible and no
                // shared panel buttons are on screen. Anything else is not the game, so nothing is sent to it.
                var boardVisible = skyShare >= BoardSkyMinimum && !panelShown;
                if (boardVisible) { boardSeenMs = stamp; boardLostSince = double.NaN; }
                else if (double.IsNaN(boardLostSince)) boardLostSince = stamp;
                if (double.IsNaN(boardSeenMs) && stamp - after > 10000) { reason = "board-never-seen"; break; }
                if (!double.IsNaN(boardSeenMs) && !double.IsNaN(boardLostSince) && stamp - boardLostSince > 3000)
                { natural = true; reason = "board-gone"; break; }
                // Fallback: the grid is covered by something else
                var covered = board.Doug is null && board.DirtFraction < 0.15;
                if (covered) { if (double.IsNaN(noBoardSince)) noBoardSince = stamp; }
                else noBoardSince = double.NaN;
                if (!double.IsNaN(noBoardSince) && stamp - noBoardSince > 2000) { natural = true; reason = "game-over-panel"; break; }

                var planFrame = new ModuleVisualFrame(frameHash, stamp, geometry, binding, "selected-window-capture");
                if (!covered && boardVisible) memory.ObserveGems(stamp, board.Gems.Count);
                var step = covered || !boardVisible ? null : Choose(board, FrameTimeline.TimestampMs(), memory, planFrame);
                var decided = FrameTimeline.TimestampMs();
                if (samples.Count < 6000)
                    samples.Add(new { t = Math.Round(stamp - origin), d = board.Doug, g = board.Gems.Count, e = board.Enemies.Count,
                        dirt = Math.Round(board.DirtFraction, 2), sky = Math.Round(skyShare, 2), b = memory.BombsLeft, a = step?.Key });
                if (step is null) { timing.Record(stamp, readDone, decided); continue; }
                var result = await pulse.RunAsync(target, clientSize, step.Key, step.HoldMs, stamp, token,
                    maximumCaptureAgeMs: FreshMs + 60, allowJump: true).ConfigureAwait(false);
                timing.Record(stamp, readDone, decided, result.Status is "dispatched" ? FrameTimeline.TimestampMs() : null);
                if (receipts.Count < 6000) receipts.Add(new { t = Math.Round(stamp - origin), step.Key, result.Status, result.Reason });
                if (result.Status is "dispatched") { if (step.Bomb) bombs++; else moves++; }
                else if (result.Status is "release-failed" or "release-retried" || result.Reason is "escape")
                {
                    reason = "control-interrupted:" + (result.Reason ?? result.Status);
                    break;
                }
            }
        }
        catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
        catch (InvalidOperationException) when (!gate.Owned()) { reason = "control-interrupted"; }
        finally
        {
            GameExperiments.WriteAtomic(path, new { reason, natural, grid, frames, dougFrames, moves, bombs,
                bombsLeft = memory.BombsLeft, levelRefills = memory.Refills,
                pauses = gate.Pauses, pausedMs = Math.Round(gate.PausedMs),
                durationMs = Math.Round(FrameTimeline.TimestampMs() - origin), timing = timing.Summary(), receipts, samples });
        }
        return new(frames, natural);
    }

    private sealed record PixelData(byte[] Data, int Stride);

    private static PixelData? Pixels(Bitmap bitmap)
    {
        var data = bitmap.LockBits(new(Point.Empty, bitmap.Size), ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
        try
        {
            var bytes = new byte[data.Stride * bitmap.Height];
            Marshal.Copy(data.Scan0, bytes, 0, bytes.Length);
            return new(bytes, data.Stride);
        }
        finally { bitmap.UnlockBits(data); }
    }
}
