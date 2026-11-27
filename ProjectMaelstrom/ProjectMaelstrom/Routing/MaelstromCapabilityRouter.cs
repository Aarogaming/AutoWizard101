using ProjectMaelstrom.Data;
using ProjectMaelstrom.Utilities;
using ProjectMaelstrom.Vision;

namespace ProjectMaelstrom.Routing;

internal sealed record CapabilityRequest(
    string Capability,
    string Context = "desktop",
    string? Label = null,
    nint WindowHwnd = 0,
    Bitmap? Frame = null,
    Bitmap? Template = null,
    IReadOnlyList<string>? CandidateNodes = null,
    string? Goal = null,
    PointF? DistillPoint = null,
    Func<ContextAnchor, int, bool>? DispatchAtAnchor = null,
    Func<int, bool>? UntilSatisfied = null,
    bool AllowVlm = false);

internal sealed record CapabilityOutcome(
    bool Executed,
    string Capability,
    string Reason,
    DataBorrow BorrowUsed,
    object? Payload = null);

/// <summary>
/// Clean Output-side capability router (Navigation, Actions, Learning) + Vision queries.
/// Enforces the Owner/Borrower invariant: every output capability must borrow fresh,
/// non-loading, epoch-consistent truth from <see cref="MaelstromDataHub"/> before acting.
/// </summary>
internal sealed class MaelstromCapabilityRouter
{
    private readonly MaelstromDataHub _hub;

    internal MaelstromCapabilityRouter(MaelstromDataHub hub)
    {
        _hub = hub ?? throw new ArgumentNullException(nameof(hub));
    }

    internal async Task<CapabilityOutcome> DispatchAsync(CapabilityRequest request, CancellationToken token = default)
    {
        ArgumentNullException.ThrowIfNull(request);
        ArgumentException.ThrowIfNullOrWhiteSpace(request.Capability);

        var borrow = _hub.Borrow();
        long nowTicks = DateTime.UtcNow.Ticks;

        return request.Capability switch
        {
            "vision.resolve" => await RouteVisionResolveAsync(request, borrow, token).ConfigureAwait(false),
            "vision.ground" => await RouteVisionGroundAsync(request, borrow, token).ConfigureAwait(false),
            "nav.propose" => await RouteNavigationProposeAsync(request, borrow, nowTicks, token).ConfigureAwait(false),
            "action.bounded-click" => RouteBoundedAction(request, borrow, nowTicks),
            "learn.distill" => RouteLearnDistill(request, borrow),
            _ => new CapabilityOutcome(false, request.Capability, $"unknown-capability:{request.Capability}", borrow)
        };
    }

    private async Task<CapabilityOutcome> RouteVisionResolveAsync(CapabilityRequest req, DataBorrow borrow, CancellationToken token)
    {
        if (string.IsNullOrWhiteSpace(req.Label))
            return new(false, req.Capability, "missing-label", borrow);
        var hit = await _hub.Vision.ResolveControlAsync(
            req.WindowHwnd, req.Frame, req.Label, req.Template, req.Context, borrow.TransitionEpoch, req.AllowVlm, token).ConfigureAwait(false);
        return hit is null
            ? new(false, req.Capability, "control-not-found", _hub.Borrow())
            : new(true, req.Capability, hit.TierRoute, _hub.Borrow(), hit);
    }

    private async Task<CapabilityOutcome> RouteVisionGroundAsync(CapabilityRequest req, DataBorrow borrow, CancellationToken token)
    {
        var probe = await _hub.Vision.ProbeWhereAmIAsync(tree: null, frame: req.Frame, token: token).ConfigureAwait(false);
        return probe is null
            ? new(false, req.Capability, "grounding-unavailable", _hub.Borrow())
            : new(true, req.Capability, probe.Source, _hub.Borrow(), probe);
    }

    private async Task<CapabilityOutcome> RouteNavigationProposeAsync(CapabilityRequest req, DataBorrow borrow, long nowTicks, CancellationToken token)
    {
        if (!borrow.CanAct(nowTicks, borrow.TransitionEpoch))
            return new(false, req.Capability, "stale-or-loading-borrow", borrow);
        if (req.Frame is null || string.IsNullOrWhiteSpace(req.Goal) || req.CandidateNodes is null)
            return new(false, req.Capability, "missing-frame-goal-or-nodes", borrow);

        var proposal = await _hub.Vision.ProposeNavigationWaypointAsync(
            req.Frame, req.Goal, req.CandidateNodes, () => _hub.Borrow().TransitionEpoch, () => _hub.Borrow().Loading, req.AllowVlm, token).ConfigureAwait(false);
        return proposal is null
            ? new(false, req.Capability, "vlm-disabled-or-epoch-invalidated", _hub.Borrow())
            : new(true, req.Capability, $"nav-proposed:{proposal.DestinationNode}", _hub.Borrow(), proposal);
    }

    private CapabilityOutcome RouteBoundedAction(CapabilityRequest req, DataBorrow borrow, long nowTicks)
    {
        if (!borrow.CanAct(nowTicks, borrow.TransitionEpoch))
            return new(false, req.Capability, "stale-or-loading-borrow", borrow);
        if (req.Frame is null || req.Template is null || string.IsNullOrWhiteSpace(req.Label) ||
            req.DispatchAtAnchor is null || req.UntilSatisfied is null)
            return new(false, req.Capability, "missing-action-dependencies", borrow);

        var loopResult = _hub.Vision.RunBoundedAction(
            req.Context,
            req.Label,
            () => new Bitmap(req.Frame),
            req.Template,
            () => _hub.Borrow().TransitionEpoch,
            () => _hub.Borrow().Loading,
            req.DispatchAtAnchor,
            req.UntilSatisfied);

        return new(loopResult.Satisfied, req.Capability, loopResult.Reason, _hub.Borrow(), loopResult);
    }

    private CapabilityOutcome RouteLearnDistill(CapabilityRequest req, DataBorrow borrow)
    {
        if (req.Frame is null || string.IsNullOrWhiteSpace(req.Label) || req.DistillPoint is not { } pt)
            return new(false, req.Capability, "missing-frame-label-or-point", borrow);

        var anchor = _hub.Vision.Anchors.DistillPatchFromPoint(req.Context, req.Label, req.Frame, pt, borrow.TransitionEpoch);
        return anchor is null
            ? new(false, req.Capability, "distill-patch-too-small", borrow)
            : new(true, req.Capability, "distilled-tier2-anchor", _hub.Borrow(), anchor);
    }
}
