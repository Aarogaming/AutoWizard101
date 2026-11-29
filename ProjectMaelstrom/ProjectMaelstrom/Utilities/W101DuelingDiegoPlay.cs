using System.Collections.Concurrent;
using System.Drawing.Imaging;
using System.Security.Cryptography;

namespace ProjectMaelstrom.Utilities;

/// <summary>Plays Diego inside the Fairgrounds visit's existing input scope.</summary>
internal static class W101DuelingDiegoPlay
{
    internal const string ReportName = "diego-native-game.json";
    internal const string ResultImage = "diego-native-result.bmp";
    private const int PlayerFront = 131;
    private const double FreshMs = 160;
    private const int MaximumDurationMs = 12 * 60 * 1000;
    internal sealed record Move(string Key, int HoldMs, bool Jump = false);
    internal sealed record Result(int Frames, bool NaturalResult);
    private sealed record ForwardReceipt(double DownMs, double UpMs);
    private sealed record ActionReceipt(double CaptureMs, double BorrowedMs, double RecognizedMs,
        Move Move, W101DuelingDiegoSprites.Detection? Threat, DodgePulseResult Input);
    private sealed record SwingFrame(double CaptureMs, string Label, Bitmap Image);
    private sealed record CaptainRead(double CaptureMs, int X, bool Lift, bool Spark, bool AllowStrike, bool Confirmed, bool Grounded);
    private sealed record ArrowRead(double CaptureMs, int X, int Y, bool ClosingThreat, bool Grounded,
        bool FromOutline, bool CloseShot);
    private sealed record ShieldRead(double CaptureMs, int X, string Pose, bool InReach, bool AllowStrike);
    private sealed record HeartRead(double CaptureMs, int Count);
    private sealed record BarrelRead(double CaptureMs, int FrontX, int? NextX, bool Airborne, bool HoldingForLanding);
    private sealed record ArcherRead(double CaptureMs, int X, bool HoldingRange);

    internal static bool WithinLead(W101DuelingDiegoSprites.Detection threat, W101DuelingDiegoSprites.Detection? prior,
        double intervalMs)
    {
        if (threat.Label == "Captain") return threat.Bounds.Left <= 202;
        if (threat.Label == "DeckArcher") return threat.Bounds.Left is >= PlayerFront + 10 and <= 188;
        var x = threat.Bounds.Left;
        var bat = threat.Label == "Bat";
        if (bat && x < 137) return false;
        var limit = PlayerFront + (threat.Label == "Barrel" ? 59 : bat ? 29 : 46);
        if (x <= limit) return true;
        if (threat.Label == "Barrel" || prior is null || threat.Label != prior.Label || intervalMs is < 18 or > 260)
            return false;
        var closing = Math.Clamp((prior.Bounds.Left - x) / intervalMs, 0, bat ? .32 : .25);
        return x - closing * (bat ? 435 : 115) <= limit;
    }

    // Other opponents still use a minimum time between attempts.
    internal static int AttackRecoveryMs(string label) => label switch { "Captain" => 0, "Bat" => 550, _ => 950 };

    internal sealed class CaptainContact
    {
        private double? _started;
        private double? _last;
        private int? _lastX;
        private double? _lastLift;
        private double? _priorLift;
        private double? _lastDown;
        private double? _flashAt;
        private double? _lastBackstep;
        private int? _impactX;
        private int _recoilSamples;
        private int _backsteps;
        private double _liftInterval = 1200;
        private bool _lifting;
        private bool _armed = true;
        private bool _hitSinceDown;
        internal int FlashSignals { get; private set; }
        internal int HitSignals { get; private set; }

        // The captured player pressed before the lifted pose was displayed.
        // Require sustained contact while guarding and then one stroke per approach.
        internal bool Observe(W101DuelingDiegoSprites.Detection? captain, double stamp, bool hitSpark = false)
        {
            var adjacent = _last is { } last && stamp - last is > 0 and <= 160;
            var priorX = adjacent ? _lastX : null;
            if (!adjacent) _started = null;
            _last = stamp;
            _lastX = captain?.Label == "Captain" ? captain.Bounds.Left : null;
            ObserveImpact(captain, stamp, hitSpark, adjacent);
            if (captain is { Label: "Captain", LiftingSword: true })
            {
                if (!_lifting)
                {
                    if (_priorLift is { } priorLift && stamp - priorLift is >= 1050 and <= 1400)
                        _liftInterval = stamp - priorLift;
                    _lastLift = _priorLift = stamp;
                }
                _lifting = true;
            }
            else if (captain is { Label: "Captain" }) _lifting = false;

            if (captain is not { Label: "Captain", LiftingSword: false } || captain.Bounds.Left > 181)
            {
                _started = null;
                if (captain is { Label: "Captain" } && captain.Bounds.Left >= (_backsteps > 0 ? 185 : 196))
                {
                    _armed = true;
                    _lastLift = null;
                }
                return false;
            }
            _started ??= stamp;
            if (stamp - _started.Value < 34) return false;
            // At the edge of reach the captain has to be closing. A receding
            // guard can move out of reach before the strike animation lands.
            if (captain.Bounds.Left > 175 && !(priorX is { } x && x - captain.Bounds.Left >= 2))
                return false;
            // Leave time for one fresh frame and key dispatch before the expected lift.
            bool IsCurrent(double? at) => at.HasValue && stamp - at.Value <= 130;
            var fromHit = _hitSinceDown && _lastDown is { } previousDown ? previousDown + _liftInterval - 45 : (double?)null;
            var fromLift = _lastLift is { } lift ? lift + _liftInterval - 165 : (double?)null;
            var predicted = IsCurrent(fromHit) ? fromHit : IsCurrent(fromLift) ? fromLift : null;
            if (predicted.HasValue) return stamp - predicted.Value >= -20;
            return _armed && (_lastDown is null || stamp - _lastDown.Value >= 900) &&
                stamp - _started.Value <= 200;
        }

        internal void MarkSent(double downMs)
        {
            _armed = false;
            _started = null;
            _hitSinceDown = false;
            _lastDown = downMs;
            _flashAt = _lastBackstep = null;
            _impactX = null;
            _recoilSamples = _backsteps = 0;
            if (_lastLift < downMs) _lastLift = null;
        }

        internal bool NeedsBackstep(W101DuelingDiegoSprites.Detection? captain, double stamp) =>
            captain is { Label: "Captain" } && captain.Bounds.Left <= 184 &&
            !_hitSinceDown && !_armed && _backsteps < 2 &&
            _impactX is { } impact && captain.Bounds.Left >= impact - 6 &&
            _flashAt is { } flash && stamp - flash is >= 280 and <= 1200 &&
            (_lastBackstep is null || stamp - _lastBackstep.Value >= 225);

        internal void MarkBackstep(double downMs)
        {
            _lastBackstep = downMs;
            _backsteps++;
        }

        internal void DiscardContact()
        {
            _started = _last = _lastLift = _priorLift = _lastDown = null;
            _lastX = null;
            _flashAt = _lastBackstep = null;
            _impactX = null;
            _recoilSamples = _backsteps = 0;
            _lifting = false;
            _armed = true;
            _hitSinceDown = false;
            _liftInterval = 1200;
        }

        private void ObserveImpact(W101DuelingDiegoSprites.Detection? captain, double stamp, bool spark, bool adjacent)
        {
            if (_hitSinceDown || captain?.Label != "Captain" || _lastDown is not { } down) return;
            var x = captain.Bounds.Left;
            var age = stamp - down;
            if (_flashAt is null && age is >= 180 and <= 530)
            {
                if (spark && age >= 220)
                {
                    _flashAt = stamp;
                    FlashSignals++;
                }
                else
                    _impactX = Math.Min(_impactX ?? x, x);
            }
            // A flash can also occur on a guarded contact. Look for sustained
            // outward motion before using it to time the next strike.
            var recoiling = _flashAt is { } flash && stamp - flash is >= 30 and <= 280 &&
                _impactX is { } impact && x - impact >= 11;
            _recoilSamples = recoiling ? (adjacent ? _recoilSamples : 0) + 1 : 0;
            if (_recoilSamples < 2) return;
            _hitSinceDown = true;
            HitSignals++;
        }
    }

    internal sealed class BatApproach
    {
        private W101DuelingDiegoSprites.Detection? _previous;
        private double _lastMs;
        private int? _struckX;

        internal W101DuelingDiegoSprites.Detection? Observe(W101DuelingDiegoSprites.Detection? bat, double stamp)
        {
            if (bat is null) return null;
            var prior = _previous;
            var gap = stamp - _lastMs;
            _previous = bat;
            _lastMs = stamp;
            // A wing-pose miss or height ambiguity alone does not create a new opponent.
            if (_struckX is { } strikeX && (bat.Bounds.Left > strikeX + 44 ||
                gap > 650 && bat.Bounds.Left >= 210))
                _struckX = null;
            if (prior is null || gap is <= 0 or > 185 ||
                bat.Bounds.Left - prior.Bounds.Left > 44 || BatStab(prior.Bounds) != BatStab(bat.Bounds))
                return null;
            return _struckX is null && WithinLead(bat, prior, gap) ? bat : null;
        }

        internal void MarkSent(int x) => _struckX = x;

        internal void Clear() { _previous = null; _struckX = null; }
    }

    internal sealed class DeckArrowApproach
    {
        private Rectangle? _previous;
        private double _lastMs;
        internal bool CloseShot { get; private set; }

        internal bool Observe(W101DuelingDiegoSprites.Detection? arrow, double stamp,
            W101DuelingDiegoSprites.Detection? archer = null)
        {
            CloseShot = false;
            if (arrow?.Label != "Arrow") return false;
            var current = arrow.Bounds;
            var prior = _previous;
            var gap = stamp - _lastMs;
            _previous = current;
            _lastMs = stamp;
            if (prior is not { } previous || gap > FreshMs)
            {
                // A freshly fired arrow can begin too close to wait for
                // another sample. Require the full outline and the archer.
                CloseShot = arrow.FromArrowOutline && current.Left is >= 155 and <= 205 &&
                    archer?.Label == "DeckArcher" && archer.Bounds.Left - current.Left is >= 8 and <= 95;
                return CloseShot;
            }
            if (gap < 18 || current.Left < PlayerFront + 4 ||
                Math.Abs(current.Top - previous.Top) > 3)
                return false;
            var closing = (previous.Left - current.Left) / gap;
            return closing is >= .10 and <= 1.05 && current.Left - closing * 310 <= PlayerFront + 15;
        }

        internal void Clear() => _previous = null;
    }

    internal sealed class ShieldContact
    {
        private W101DuelingDiegoSprites.Detection? _previous;
        private double _lastMs;
        private double _poseSince;

        internal static bool InReach(int x) => x <= PlayerFront + 39;

        internal static bool BelongsToRecentGuard(W101DuelingDiegoSprites.Detection? opponent,
            double age, int lastGuardX) =>
            opponent?.Label == "Enemy" && age is >= 0 and <= 450 &&
            Math.Abs(opponent.Bounds.Left - lastGuardX) <= 58;

        // The normal cadence remains in force for repeated swipes at one pose.
        // A fresh opposite opening can arrive after the prior swing has resolved.
        internal static bool OffersEarlyCounter(string? previousGuard, string? guard, double elapsedMs) =>
            elapsedMs >= 600 && (previousGuard == "ShieldHigh" && guard == "ShieldLow" ||
                previousGuard == "ShieldLow" && guard == "ShieldHigh");

        internal bool Observe(W101DuelingDiegoSprites.Detection? guard, double stamp)
        {
            if (guard?.Label is not ("ShieldHigh" or "ShieldLow"))
            {
                Clear();
                return false;
            }
            var prior = _previous;
            var gap = stamp - _lastMs;
            _previous = guard;
            _lastMs = stamp;
            if (prior is null || prior.Label != guard.Label || gap is <= 0 or > FreshMs ||
                Math.Abs(guard.Bounds.Left - prior.Bounds.Left) > 24)
            {
                _poseSince = stamp;
                return false;
            }

            // A lunging prediction used to launch out of reach and land after
            // the guard had moved. Wait for an observed opening in close range.
            return InReach(guard.Bounds.Left) && stamp - _poseSince >= 90 &&
                guard.Bounds.Left - prior.Bounds.Left <= 3;
        }

        internal void Clear() => _previous = null;
    }

    internal sealed class GobblerHits
    {
        private Rectangle? _body;
        private double _lastBodyMs;
        private double? _swingMs;
        private int _hits;

        internal void MarkSwing(double stamp) => _swingMs = stamp;

        internal bool Observe(Rectangle? body, double stamp, bool spark)
        {
            if (_body is { } prior && (stamp - _lastBodyMs > 300 ||
                body is { } current && Math.Abs(prior.Left - current.Left) > 55))
                Clear();
            if (body is null) return false;
            _body = body;
            _lastBodyMs = stamp;
            if (spark && _swingMs is { } swing && stamp - swing is >= 45 and <= 500)
            {
                _hits++;
                _swingMs = null;
            }
            return _hits >= 3;
        }

        internal void Clear() { _body = null; _swingMs = null; _hits = 0; }
    }

    internal static Move? Choose(W101DuelingDiegoSprites.Detection? threat, bool confirmed, bool grounded,
        bool awaitingLanding, int attacks)
    {
        if (threat is null) return new("RIGHT", 185);
        if (threat.Label is "Barrel" or "Arrow")
            return awaitingLanding ? new("RIGHT", 135) : confirmed && grounded ? new("SPACE", 135, Jump: true) : null;
        if (!confirmed || !grounded || awaitingLanding) return null;
        var key = threat.Label switch
        {
            "Captain" => "S",
            "ShieldHigh" => "D",
            "ShieldLow" => "A",
            "Bat" => BatStab(threat.Bounds),
            "DeckArcher" => "D",
            _ => (attacks % 4) switch { 2 => "A", 3 => "D", _ => "S" }
        };
        var holdMs = threat.Label switch { "Captain" => 129, "Bat" when key == "A" => 126, "Bat" => 147, _ => 143 };
        return new(key, holdMs);
    }

    internal static string BatStab(Rectangle body) => (body.Top + body.Height / 2) switch
    {
        <= 169 => "A",
        <= 200 => "S",
        _ => "D"
    };

    internal static async Task<Result> RunAsync(OperationContext owner, GameWindow target, Size geometry, double after,
        Func<bool> ready, nuint tag, W101DuelingDiegoSprites sprites,
        Func<string, CancellationToken, Task<bool>> resume, CancellationToken token)
    {
        var origin = FrameTimeline.TimestampMs();
        var poseFrames = 0;
        var missingFrames = 0;
        var jumpsVerified = 0;
        var attacks = 0;
        var snapshots = 0;
        var reason = "calibrated-layout-unavailable";
        var receipts = new Queue<ActionReceipt>();
        var swingFrames = new List<SwingFrame>();
        var captainReads = new List<CaptainRead>();
        var arrowReads = new List<ArrowRead>();
        var shieldReads = new List<ShieldRead>();
        var heartReads = new List<HeartRead>();
        var barrelReads = new List<BarrelRead>();
        var archerReads = new List<ArcherRead>();
        var forwardReceipts = new ConcurrentQueue<ForwardReceipt>();
        var landingSamples = new List<DiegoPoseRead>();
        var ocr = new PetDanceMenuOcr();
        var binding = new RoutineBinding(owner.Request.Target, $"capture-{geometry.Width}x{geometry.Height}", owner.Request.Id);
        DiegoPoseRead? previous = null, jumpCue = null;
        ModuleVisualRecognition? priorPanel = null, resultPanel = null;
        W101DuelingDiegoSprites.Detection? lastThreat = null, sentThreat = null;
        Move? sentMove = null;
        Task<DodgePulseResult>? pending = null;
        double lastStamp = after, nextVision = after, nextPanel = after, nextAttack = after, nextSnapshot = after;
        double sentMs = 0, borrowedMs = 0, recognizedMs = 0, jumpDown = 0, lastThreatStamp = 0;
        double lastAttackDown = double.PositiveInfinity;
        string? lastAttackLabel = null;
        double captainSeen = double.NegativeInfinity;
        double lastShieldMs = double.NegativeInfinity;
        int lastShieldX = 0;
        int? lastBarrelX = null;
        var clearedFirstBarrel = false;
        var holdingForSpacedBarrel = false;
        var jumpOverBarrel = false;
        var airborneSeen = false;
        var landingGroundSamples = 0;
        var captainContact = new CaptainContact();
        var batApproach = new BatApproach();
        var arrowApproach = new DeckArrowApproach();
        var shieldContact = new ShieldContact();
        var gobblerHits = new GobblerHits();
        int? previousHearts = null;
        double lastHeartMs = 0;
        DodgeForwardHold? forward = null;
        Task? forwardWatch = null;
        using var watchdog = CancellationTokenSource.CreateLinkedTokenSource(token);
        double? missingSince = null;
        int? finalScore = null;
        double nextSwingFrame = double.PositiveInfinity, endSwingFrames = 0;
        string? swingLabel = null;

        bool CanRecordSwing(string label) => swingFrames.Count(frame => frame.Label == label) < 24;

        bool Owned() => owner.Request.WritesGame && !owner.Request.DelegatedInput &&
            owner.Input is { CanDispatch: true } && ReferenceEquals(owner.Input, GameInputLease.Current) && ready();

        try
        {
            if (DuelingDiegoPosePixels.LocateNativeMarker(geometry) is not { } bounds || !Owned()) return new(0, false);
            var pixels = new byte[bounds.Width * bounds.Height * 4];
            var clientSize = GameWindows.ClientSize(target);
            var keys = new WindowsDodgeKeySink(tag, watchSpace: true);
            var pulse = new DodgeInputPulse(keys, Owned);
            forward = new(keys, Owned, target, clientSize,
                reason => owner.Input?.RequireRecovery(reason), (down, up) => forwardReceipts.Enqueue(new(down, up)));
            forwardWatch = WatchForwardAsync(forward, watchdog.Token);
            await using var capture = new WorkspaceCapture(target);
            if (capture.Size != geometry) return new(0, false);
            using var subscription = capture.Views.Subscribe(CaptureView.Real, 60);
            capture.Start();
            reason = "gameplay-window-ended";
            while (resultPanel is null && FrameTimeline.TimestampMs() - origin < MaximumDurationMs)
            {
                token.ThrowIfCancellationRequested();
                if (!Owned())
                {
                    forward.Apply(false, 0, FrameTimeline.TimestampMs());
                    await CompleteInput().ConfigureAwait(false);
                    if (owner.Input?.RecoveryRequired == true || !GameWindows.IsCurrent(target) ||
                        !await resume("diego-gameplay", token).ConfigureAwait(false))
                    {
                        reason = "control-interrupted";
                        break;
                    }
                    previous = jumpCue = null;
                    priorPanel = null;
                    lastThreat = null;
                    landingSamples.Clear();
                    lastBarrelX = null;
                    clearedFirstBarrel = false;
                    holdingForSpacedBarrel = false;
                    jumpOverBarrel = false;
                    captainContact.DiscardContact();
                    lastShieldMs = double.NegativeInfinity;
                    batApproach.Clear();
                    arrowApproach.Clear();
                    shieldContact.Clear();
                    lastAttackLabel = null;
                    gobblerHits.Clear();
                    previousHearts = null;
                    swingLabel = null;
                    lastStamp = FrameTimeline.TimestampMs();
                    missingSince = null;
                    continue;
                }
                if (pending is { IsCompleted: true }) await CompleteInput().ConfigureAwait(false);
                using var readTime = CancellationTokenSource.CreateLinkedTokenSource(token);
                readTime.CancelAfter(500);
                try
                {
                    if (!await subscription.ReadAsync(Observe, readTime.Token).ConfigureAwait(false))
                    {
                        reason = "capture-ended";
                        break;
                    }
                }
                catch (OperationCanceledException) when (!token.IsCancellationRequested) { }
            }

            async ValueTask Observe(CaptureFrameViews frame)
            {
                var stamp = frame.Stamp.CapturedMs;
                var borrowed = FrameTimeline.TimestampMs();
                if (stamp <= lastStamp || !Owned() || borrowed - stamp is < 0 or > FreshMs) return;
                lastStamp = stamp;
                var pose = W101DuelingDiegoJump.ReadPose(frame, bounds, pixels, geometry, binding);
                var grounded = pose is not null && W101DuelingDiegoJump.Grounded(previous, pose);
                previous = pose;
                if (pose?.MarkerY is null)
                {
                    missingFrames++;
                    await CheckUnavailableBoard(frame).ConfigureAwait(false);
                    return;
                }
                poseFrames++;
                if (jumpCue is not null)
                {
                    landingSamples.Add(pose);
                    if (pose.MarkerY <= W101DuelingDiegoJump.Calibration.GroundY - 10)
                        airborneSeen = true;
                    landingGroundSamples = grounded ? landingGroundSamples + 1 : 0;
                    if (jumpDown > jumpCue.Frame.CapturedMs &&
                        landingSamples.Count > 4 && grounded &&
                        VerifyLandingAfterDispatch(jumpCue.Frame, jumpDown, landingSamples, FrameTimeline.TimestampMs()) is not null)
                    {
                        jumpsVerified++;
                        jumpCue = null;
                    }
                    else if (jumpDown > 0 && landingGroundSamples >= 3 &&
                        (airborneSeen && stamp - jumpDown >= 300 || stamp - jumpDown >= 1850))
                        jumpCue = null;
                }
                if (stamp < nextVision) return;
                nextVision = stamp + 50;
                if (frame.Size(CaptureView.Real) != geometry)
                    throw new W101CaptureLayoutChangedException();
                using var nativeArena = frame.Copy(CaptureView.Real, W101DuelingDiegoSprites.NativeViewport);
                if (nativeArena is null) return;
                using var viewport = W101DuelingDiegoSprites.ReduceArena(nativeArena);
                if (!W101DuelingDiegoSprites.IsArena(viewport))
                {
                    await CheckUnavailableBoard(frame, outsideArena: true).ConfigureAwait(false);
                    return;
                }
                var hearts = W101DuelingDiegoSprites.ReadArenaHearts(viewport);
                if (hearts is { } count && count == previousHearts && stamp - lastHeartMs is > 0 and <= FreshMs &&
                    heartReads.Count < 150 && (heartReads.Count == 0 || heartReads[^1].Count != count))
                    heartReads.Add(new(stamp, count));
                previousHearts = hearts;
                lastHeartMs = stamp;
                missingSince = null;
                priorPanel = null;
                // Far-away subjects do not affect the next forward, jump, or attack decision.
                var detections = sprites.Read(viewport, right: 345);
                var observed = detections.FirstOrDefault(sprite => sprite.Label is not ("Bat" or "Arrow") &&
                    sprite.Bounds.Right >= PlayerFront - 20);
                var bat = batApproach.Observe(detections.FirstOrDefault(sprite =>
                    sprite.Label == "Bat" && sprite.Bounds.Right >= PlayerFront - 20), stamp);
                var arrow = detections.FirstOrDefault(sprite => sprite.Label == "Arrow" && sprite.Bounds.Left >= PlayerFront + 4);
                var archer = arrow is null ? null :
                    detections.FirstOrDefault(sprite => sprite.Label == "DeckArcher") ?? sprites.ReadArcherBehind(arrow);
                var arrowDue = arrowApproach.Observe(arrow, stamp, archer);
                if (arrow is not null && arrowReads.Count < 220)
                    arrowReads.Add(new(stamp, arrow.Bounds.Left, arrow.Bounds.Top, arrowDue, grounded,
                        arrow.FromArrowOutline, arrowApproach.CloseShot));
                var recognized = FrameTimeline.TimestampMs();
                if (observed?.Label == "Captain") captainSeen = stamp;
                else if (observed?.Label == "Enemy" && stamp - captainSeen <= 2300)
                    observed = observed with { Label = "Captain" };
                var guard = observed?.Label is "ShieldHigh" or "ShieldLow" ? observed : null;
                var shieldStrike = shieldContact.Observe(guard, stamp);
                if (guard is not null)
                {
                    lastShieldMs = stamp;
                    lastShieldX = guard.Bounds.Left;
                    if (shieldReads.Count < 320)
                        shieldReads.Add(new(stamp, lastShieldX, guard.Label, ShieldContact.InReach(lastShieldX), shieldStrike));
                }
                var shieldObscured = ShieldContact.BelongsToRecentGuard(observed, stamp - lastShieldMs, lastShieldX);
                var gap = stamp - lastThreatStamp;
                var confirmed = observed is null || lastThreat is not null && observed.Label == lastThreat.Label &&
                    gap is > 0 and <= 260 && Math.Abs(observed.Bounds.Left - lastThreat.Bounds.Left) <= 35;
                var threat = observed is not null && WithinLead(observed, lastThreat, gap) ? observed : null;
                var batSelected = !arrowDue && bat is not null && threat?.Label is not ("Barrel" or "Captain");
                if (arrowDue) threat = arrow;
                else if (batSelected) threat = bat;
                var gobbler = observed?.Label == "Enemy" ? observed.Bounds : (Rectangle?)null;
                var gobblerDefeated = gobblerHits.Observe(gobbler, stamp,
                    gobbler is { } body && W101DuelingDiegoSprites.HasHitSpark(viewport, body));
                var captainSpark = observed?.Label == "Captain" && W101DuelingDiegoSprites.HasHitSpark(viewport, observed.Bounds);
                var captainStrike = captainContact.Observe(observed, stamp, captainSpark);
                if (observed?.Label == "Captain" && captainReads.Count < 320)
                    captainReads.Add(new(stamp, observed.Bounds.Left, observed.LiftingSword, captainSpark,
                        captainStrike, confirmed, grounded));
                if (lastThreat?.Label != observed?.Label) attacks = 0;
                lastThreat = observed;
                lastThreatStamp = stamp;
                var barrel = detections.FirstOrDefault(sprite => sprite.Label == "Barrel" && sprite.Bounds.Right >= 111);
                var followingBarrel = barrel is null ? null : detections.FirstOrDefault(sprite =>
                    sprite.Label == "Barrel" && sprite.Bounds.Left > barrel.Bounds.Left);
                if (jumpCue is not null && jumpOverBarrel)
                {
                    if (!clearedFirstBarrel && airborneSeen && barrel is not null && followingBarrel is not null &&
                        ShouldHoldForSpacedBarrel(barrel.Bounds, followingBarrel.Bounds))
                        holdingForSpacedBarrel = true;
                    if (barrel is null || lastBarrelX.HasValue && barrel.Bounds.Left - lastBarrelX.Value > 38)
                        clearedFirstBarrel = true;
                    if (barrel is not null) lastBarrelX = barrel.Bounds.Left;
                }
                var pauseBetweenBarrels = jumpCue is not null && jumpOverBarrel &&
                    (holdingForSpacedBarrel || PauseBetweenBarrels(true, clearedFirstBarrel, barrel?.Bounds.Left));
                if (barrel is not null && barrelReads.Count < 360)
                    barrelReads.Add(new(stamp, barrel.Bounds.Left, followingBarrel?.Bounds.Left,
                        jumpCue is not null && airborneSeen, pauseBetweenBarrels));
                var waitForStab = (guard is not null || shieldObscured) && observed is not null &&
                    ShieldContact.InReach(observed.Bounds.Left);
                var holdArcherRange = confirmed && observed?.Label == "DeckArcher" &&
                    observed.Bounds.Left is >= PlayerFront + 10 and <= 185;
                if (observed?.Label == "DeckArcher" && archerReads.Count < 220)
                    archerReads.Add(new(stamp, observed.Bounds.Left, holdArcherRange));
                var canBackstep = pending is null && !arrowDue && !captainStrike && confirmed && grounded && jumpCue is null &&
                    captainContact.NeedsBackstep(threat, stamp);
                var backing = pending is not null && sentMove?.Key == "LEFT";
                forward.Apply(!pauseBetweenBarrels && !waitForStab && !holdArcherRange && !canBackstep && !backing,
                    stamp + FreshMs, recognized);
                if (swingLabel is not null && stamp >= nextSwingFrame && stamp <= endSwingFrames && CanRecordSwing(swingLabel))
                {
                    swingFrames.Add(new(stamp, swingLabel, (Bitmap)viewport.Clone()));
                    nextSwingFrame += 105;
                }
                if (stamp >= nextSnapshot && snapshots < 90)
                {
                    nextSnapshot = stamp + 1250;
                    viewport.Save(Path.Combine(owner.Directory, $"diego-arena-{++snapshots:000}.png"), ImageFormat.Png);
                }
                if (threat?.Label == "Captain" && !captainStrike && !canBackstep ||
                    threat?.Label is ("ShieldHigh" or "ShieldLow") && !shieldStrike ||
                    threat?.Label == "Enemy" && (gobblerDefeated || shieldObscured)) return;
                var move = canBackstep ? new Move("LEFT", 180) :
                    Choose(threat, confirmed || batSelected || arrowDue, grounded, jumpCue is not null, attacks);
                var earlyCounter = shieldStrike && ShieldContact.OffersEarlyCounter(lastAttackLabel, threat?.Label,
                    stamp - lastAttackDown);
                if (pending is not null || move is null || move.Key == "RIGHT" ||
                    !move.Jump && !batSelected && !canBackstep && !earlyCounter && stamp < nextAttack || !Owned()) return;
                if (move.Jump)
                {
                    jumpCue = pose;
                    jumpDown = 0;
                    jumpOverBarrel = threat?.Label == "Barrel";
                    clearedFirstBarrel = false;
                    holdingForSpacedBarrel = false;
                    airborneSeen = false;
                    landingGroundSamples = 0;
                    lastBarrelX = jumpOverBarrel ? threat!.Bounds.Left : null;
                    landingSamples.Clear();
                }
                (sentMove, sentThreat, sentMs, borrowedMs, recognizedMs) = (move, threat, stamp, borrowed, recognized);
                pending = pulse.RunAsync(target, clientSize, move.Key, move.HoldMs, stamp, token,
                    maximumCaptureAgeMs: FreshMs, allowJump: move.Jump, ownsForward: canBackstep ? null : () => forward.IsHeld);
                var swingTarget = threat?.Label switch
                {
                    "ShieldHigh" or "ShieldLow" => "Shield",
                    "Arrow" or "DeckArcher" => "DeckThreat",
                    "Bat" or "Captain" => threat.Label,
                    _ => null
                };
                if (swingTarget is not null && CanRecordSwing(swingTarget))
                {
                    swingFrames.Add(new(stamp, swingTarget, (Bitmap)viewport.Clone()));
                    swingLabel = swingTarget;
                    nextSwingFrame = stamp + 105;
                    endSwingFrames = stamp + 500;
                }
            }

            async Task CheckUnavailableBoard(CaptureFrameViews frame, bool outsideArena = false)
            {
                var stamp = frame.Stamp.CapturedMs;
                previousHearts = null;
                if (outsideArena) forward.Apply(false, 0, FrameTimeline.TimestampMs());
                missingSince ??= stamp;
                lastThreat = null;
                if (pending is null && stamp >= nextPanel && stamp - missingSince >= 140)
                {
                    nextPanel = stamp + 650;
                    await ReadResult(frame).ConfigureAwait(false);
                }
            }

            async Task ReadResult(CaptureFrameViews frame)
            {
                using var image = frame.Copy(CaptureView.Real);
                if (image is null) return;
                using var encoded = new MemoryStream();
                image.Save(encoded, ImageFormat.Bmp);
                var hash = Convert.ToHexString(SHA256.HashData(encoded.GetBuffer().AsSpan(0, checked((int)encoded.Length))));
                var evidence = new ModuleVisualFrame(hash, frame.Stamp.CapturedMs, geometry, binding, "local-windows-ocr");
                var seen = await W101DuelingDiegoPanels.ReadAsync(image, evidence, ocr, token, expectRewards: true,
                    resultOnly: true, readNumericScore: false).ConfigureAwait(false);
                if (W101DuelingDiegoPanels.ResultConfirmed(priorPanel, seen) && Owned())
                {
                    if (seen!.Scene == W101FairgroundsGame.DuelingDiego.Rewards)
                        finalScore = await W101DuelingDiegoPanels.ReadRewardScoreAsync(image, ocr, token).ConfigureAwait(false);
                    image.Save(Path.Combine(owner.Directory, ResultImage), ImageFormat.Bmp);
                    resultPanel = seen;
                    reason = "verified-natural-result";
                }
                priorPanel = seen;
            }
        }
        finally
        {
            await watchdog.CancelAsync().ConfigureAwait(false);
            try
            {
                if (forwardWatch is not null) await forwardWatch.ConfigureAwait(false);
            }
            finally
            {
                forward?.Apply(false, 0, FrameTimeline.TimestampMs());
                await CompleteInput().ConfigureAwait(false);
            }
            var swingEvidence = new List<object>();
            string? swingEvidenceError = null;
            try
            {
                foreach (var frame in swingFrames)
                {
                    var fileName = $"diego-swing-{swingEvidence.Count:000}.jpg";
                    frame.Image.Save(Path.Combine(owner.Directory, fileName), ImageFormat.Jpeg);
                    swingEvidence.Add(new { frame.CaptureMs, frame.Label, file = fileName });
                }
            }
            catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or System.Runtime.InteropServices.ExternalException)
            {
                swingEvidenceError = ex.GetType().Name;
            }
            finally
            {
                foreach (var frame in swingFrames) frame.Image.Dispose();
            }
            GameExperiments.WriteAtomic(Path.Combine(owner.Directory, ReportName), new
            {
                reason, poseFrames, missingFrames, jumpsVerified, finalScore, resultPanel, snapshots,
                captainFlashSignals = captainContact.FlashSignals, captainHitSignals = captainContact.HitSignals,
                actions = receipts.ToArray(), forwardHolds = forwardReceipts.ToArray(), swingEvidence, swingEvidenceError,
                captainReads, arrowReads, shieldReads, heartReads, barrelReads, archerReads
            });
        }
        return new(poseFrames, resultPanel is not null);

        async Task CompleteInput()
        {
            if (pending is null || sentMove is null) return;
            var result = await pending.ConfigureAwait(false);
            if (receipts.Count == 3000) receipts.Dequeue();
            receipts.Enqueue(new(sentMs, borrowedMs, recognizedMs, sentMove, sentThreat, result));
            if (sentMove.Jump)
            {
                if (result.DownMs is { } down && result.UpMs is not null) jumpDown = down;
                else jumpCue = null;
            }
            else if (sentThreat?.Label == "Captain" && result.DownMs is { } captainDown)
            {
                if (sentMove.Key == "LEFT") captainContact.MarkBackstep(captainDown);
                else
                {
                    captainContact.MarkSent(captainDown);
                    lastAttackLabel = sentThreat.Label;
                    nextAttack = result.UpMs ?? sentMs;
                }
            }
            else if (sentMove.Key != "RIGHT" && result.Status == "dispatched")
            {
                if (sentThreat?.Label == "Bat") batApproach.MarkSent(sentThreat.Bounds.Left);
                else
                {
                    if (sentThreat?.Label == "Enemy" && result.DownMs is { } down) gobblerHits.MarkSwing(down);
                    attacks++;
                    lastAttackDown = result.DownMs ?? sentMs;
                    lastAttackLabel = sentThreat?.Label;
                    nextAttack = lastAttackDown + AttackRecoveryMs(lastAttackLabel ?? "");
                }
            }
            pending = null;
        }
    }

    internal static bool PauseBetweenBarrels(bool jumping, bool clearedFirst, int? nextBarrelX) =>
        jumping && clearedFirst && nextBarrelX is <= 218;

    internal sealed class DeckArcherRange
    {
        private const double HoldMs = 160;
        private double? _heldSinceMs;

        internal bool Observe(W101DuelingDiegoSprites.Detection? observed, bool confirmed, double stampMs)
        {
            if (observed is not null && observed.Label != "DeckArcher")
            {
                Clear();
                return false;
            }

            if (confirmed && observed is { Label: "DeckArcher" } &&
                observed.Bounds.Left is >= PlayerFront + 10 and <= 185)
            {
                _heldSinceMs = stampMs;
                return true;
            }

            if (_heldSinceMs is { } since && stampMs - since <= HoldMs)
                return true;

            Clear();
            return false;
        }

        internal void Clear() => _heldSinceMs = null;
    }

    internal static bool ShouldHoldForSpacedBarrel(Rectangle first, Rectangle next) =>
        first.Right is >= PlayerFront - 20 and <= PlayerFront + 5 &&
        next.Left <= PlayerFront + 125 && next.Left - first.Left >= 80;

    internal static DiegoLandingEvidence? VerifyLandingAfterDispatch(ModuleVisualFrame cue, double down,
        IReadOnlyList<DiegoPoseRead> samples, double now) =>
        DuelingDiegoLandingReplay.Verify(cue, down, samples.SkipWhile(sample => sample.Frame.CapturedMs <= down).ToArray(),
            W101DuelingDiegoJump.Calibration, now);

    private static async Task WatchForwardAsync(DodgeForwardHold forward, CancellationToken token)
    {
        using var timer = new PeriodicTimer(TimeSpan.FromMilliseconds(12));
        try
        {
            while (await timer.WaitForNextTickAsync(token).ConfigureAwait(false)) forward.Tick(FrameTimeline.TimestampMs());
        }
        catch (OperationCanceledException) when (token.IsCancellationRequested) { }
    }
}
