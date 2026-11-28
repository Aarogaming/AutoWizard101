using System.Text;
using System.Text.Json;
using ProjectMaelstrom.Data;

namespace ProjectMaelstrom.Utilities;

internal enum W101CombatPhase { Unknown, Loading, Planning, Targeting, Resolving, Victory, Defeat, Submitted }
internal enum W101CombatControlRole { Card, Enemy, Self, Pass, Flee }
internal enum W101CombatPlanKind { Card, Pass, Discard }
internal enum W101CombatActionOutcome { SpellCast, SpellFizzled, PassConfirmed, CardDiscarded }

/// <summary>Action-level evidence from the encounter, with its original observation time.
/// Observers preserve that time when carrying a previously observed event forward.</summary>
internal sealed record W101CombatActionObservation(int Round, string ActorSubjectId, W101CombatActionOutcome Outcome,
    string ControlSubjectId, string? TargetSubjectId, long ObservedUtcTicks);

/// <summary>Id is snapshot-local; SubjectId identifies a card instance or combatant.
/// Bounds are normalized to the exact GeometryId's client area, never desktop pixels.</summary>
internal sealed record W101CombatControl(string Id, string SubjectId, W101CombatControlRole Role,
    RectangleF Bounds, bool Enabled, bool? Alive = null);
internal sealed record W101CombatSnapshot(string Id, WizwalkerTarget Target, string? EncounterId,
    int? Round, string GeometryId, long ObservedUtcTicks, W101CombatPhase Phase,
    W101CombatControl[] Controls, string? SelectedCardSubjectId = null,
    bool CleanupConfirmed = false, JsonElement PlannerInput = default,
    string? PlayerSubjectId = null, W101CombatActionObservation? ActionObserved = null);
internal sealed record W101CombatTurnPlan(string SnapshotId, W101CombatPlanKind Kind,
    string ControlSubjectId, string? TargetSubjectId = null, string? SecondaryControlSubjectId = null,
    string? Rationale = null)
{
    public bool Equals(W101CombatTurnPlan? other) =>
        other is not null &&
        SnapshotId == other.SnapshotId &&
        Kind == other.Kind &&
        ControlSubjectId == other.ControlSubjectId &&
        TargetSubjectId == other.TargetSubjectId &&
        SecondaryControlSubjectId == other.SecondaryControlSubjectId;

    public override int GetHashCode() =>
        HashCode.Combine(SnapshotId, Kind, ControlSubjectId, TargetSubjectId, SecondaryControlSubjectId);
}
internal sealed record W101CombatDispatch(string ProposalId, string ActionId, string SnapshotId,
    string GeometryId, W101CombatControl Control);
internal sealed record W101CombatTurnLimits(int TimeoutSeconds = 60, int MaximumReads = 80,
    int PollMilliseconds = 200, int MaximumAgeMilliseconds = 1500);

/// <summary>Trusted application bindings, not user scripts or pack-provided delegates.
/// Read must disconnect before returning and honor cancellation while retaining ownership.
/// Dispatch must check the supplied gate immediately before each input and release it.
/// There is deliberately no default live implementation or implicit capability grant.</summary>
internal sealed record W101CombatTurnRuntime(Func<WizwalkerTarget, bool> IsCurrent,
    Func<uint> Activity, Func<WizwalkerTarget, uint, bool> Ready,
    Func<OperationContext, WizwalkerTarget, int, CancellationToken, Task<W101CombatSnapshot>> Read,
    Func<W101CombatSnapshot, CancellationToken, Task<W101CombatTurnPlan?>> Plan,
    Func<W101CombatDispatch, OperationContext, Func<bool>, CancellationToken, Task<RoutineReceipt>> Dispatch,
    Func<double> Clock, Func<long> UtcTicks, Func<int, CancellationToken, Task> Delay,
    Func<CancellationToken, Task<bool>>? Resume = null,
    Func<W101CombatSnapshot, bool>? CanRecoverWithoutPlan = null,
    MaelstromDataHub? Hub = null);

/// <summary>One bounded, observed combat turn under the existing scheduler/control owner.
/// The caller must qualify the observation, planner and input bindings independently.
/// A turn result is not proof of damage, a collected item or whole-quest completion.</summary>
internal static class W101CombatTurnOperation
{
    internal const string Id = "w101.combat-turn";
    internal const string Version = "w101-combat-turn-v3";
    internal const string SelectCard = "combat.select-card";
    internal const string SelectTarget = "combat.select-target";
    internal const string DiscardCard = "combat.discard-card";
    internal const string EnchantCard = "combat.enchant-card";
    internal const string ApplyEnchant = "combat.apply-enchant";
    internal const string Pass = "combat.pass";
    internal const string Flee = "combat.flee";
    internal const string NextRoundWithoutAction = "combat-next-round-observed-action-unverified";
    private const int MaximumControls = 32, MaximumPlannerBytes = 65536;

    internal static PreparedDeckJob Prepare(WizwalkerTarget target, bool enableCombatActions,
        W101CombatTurnRuntime runtime, W101CombatTurnLimits? limits = null,
        IReadOnlyDictionary<string, string>? sourcePins = null,
        Func<W101CombatSnapshot, bool>? scope = null, bool continueOnNextRound = false)
    {
        if (!enableCombatActions) throw new InvalidOperationException("Combat actions are disabled; enable one qualified turn explicitly.");
        ArgumentNullException.ThrowIfNull(runtime);
        limits ??= new();
        if (limits.TimeoutSeconds is < 1 or > 90 || limits.MaximumReads is < 2 or > 128 ||
            limits.PollMilliseconds is < 100 or > 2000 || limits.MaximumAgeMilliseconds is < 100 or > 2000)
            throw new InvalidDataException("Invalid combat read, timing or freshness limit.");
        if (target.Handle <= 0 || target.ProcessId <= 0 || target.StartedUtcTicks <= 0 ||
            target.ProcessName != "WizardGraphicalClient" || !Path.IsPathFullyQualified(target.ImagePath) ||
            target.ImageSha256 is not { Length: 64 } || !target.ImageSha256.All(Uri.IsHexDigit) || !runtime.IsCurrent(target))
            throw new InvalidOperationException("Select the exact current Wizard101 process instance.");
        var pins = sourcePins?.ToDictionary(p => p.Key, p => p.Value, StringComparer.OrdinalIgnoreCase) ?? new(StringComparer.OrdinalIgnoreCase);
        pins[Path.GetFullPath(target.ImagePath)] = target.ImageSha256;
        var request = OperationRequestSnapshot.Freeze(new(Guid.NewGuid().ToString("N"), Id, Version,
            limits.TimeoutSeconds + 5, true, W101QuestStep.TargetBinding(target), pins));
        var frozenLimits = limits;
        return new(request, (context, token) => RunAsync(context, target, frozenLimits, runtime, scope, continueOnNextRound, token));
    }

    private static async Task<OperationOutcome> RunAsync(OperationContext context, WizwalkerTarget target,
        W101CombatTurnLimits limits, W101CombatTurnRuntime runtime, Func<W101CombatSnapshot, bool>? scope,
        bool continueOnNextRound, CancellationToken token)
    {
        using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(limits.TimeoutSeconds));
        using var bounded = CancellationTokenSource.CreateLinkedTokenSource(token, deadline.Token);
        token = bounded.Token;
        var events = new List<object>();
        var readIds = new HashSet<string>(StringComparer.Ordinal);
        var report = Path.Combine(context.Directory, "combat-turn.json");
        var started = runtime.Clock();
        var baseline = runtime.Activity();
        var reads = 0;
        long lastObservedTicks = 0;
        var dispatches = 0;
        var planningCalls = 0;
        var complete = false;
        long? victoryObservedAt = null;
        var roundAdvanced = false;
        W101CombatActionObservation? verifiedAction = null;
        var reason = "combat-turn-budget-exceeded";
        W101CombatSnapshot? opening = null;
        string? encounter = null, wizard = null, geometry = null;
        int lastNumberedRound = 0, humanRound = 0;
        bool awaitingHumanResolution = false;
        (W101CombatSnapshot Read, bool Evaluated, W101CombatTurnPlan? Plan)? pendingRead = null;
        W101CombatTurnPlan? plan = null;
        RoutineRunner? runner = null;
        RoutineReceipt? lastReceipt = null;
        bool finalActionDispatched = false;
        bool targetSelectionEnded = false;

        bool Owned() => context.Request.WritesGame && !context.Request.DelegatedInput &&
            context.Input is { CanDispatch: true } && ReferenceEquals(context.Input, GameInputLease.Current);
        bool Ready() => !token.IsCancellationRequested && Owned() && runtime.IsCurrent(target) &&
            runtime.Ready(target, baseline) && double.IsFinite(runtime.Clock()) && runtime.Clock() >= started &&
            runtime.Clock() - started < limits.TimeoutSeconds * 1000;
        void RequireReady()
        {
            token.ThrowIfCancellationRequested();
            if (!Ready()) throw new InvalidOperationException("combat-target-owner-activity-or-deadline-changed");
        }
        bool Playable(W101CombatSnapshot read) => read.Phase == W101CombatPhase.Planning &&
            read.SelectedCardSubjectId is null && !awaitingHumanResolution && read.Round > humanRound;
        void Reacquire(W101CombatSnapshot read, string why, bool evaluated = false, W101CombatTurnPlan? replacement = null)
        {
            events.Add(new { kind = "reacquire-before-input", read.Id, read.Round, reason = why });
            opening = null;
            plan = null;
            runner = null;
            pendingRead = (read, evaluated, replacement);
        }
        async Task<W101CombatTurnPlan?> PlanAsync(W101CombatSnapshot read)
        {
            planningCalls++;
            runtime.Hub?.PublishCombatObservation(target, read.ObservedUtcTicks, true);
            var proposal = await runtime.Plan(Freeze(read), token).ConfigureAwait(false);
            RequireReady();
            if (proposal is not null) ValidatePlan(proposal, read);
            if (proposal is not null)
            {
                runtime.Hub?.PublishActions(a => a with
                {
                    ActiveOperationId = context.Request.Id,
                    ActiveActionKind = $"{Id}:{proposal.Kind}",
                    ActiveTargetId = proposal.TargetSubjectId ?? proposal.ControlSubjectId,
                });
            }
            return proposal;
        }
        async Task<W101CombatSnapshot> ReadAsync()
        {
            if (!Ready() && runtime.Resume is { } resume) await resume(token).ConfigureAwait(false);
            RequireReady();
            if (reads >= limits.MaximumReads) throw new InvalidOperationException("combat-read-budget-exceeded");
            W101CombatSnapshot read;
            try { read = await runtime.Read(context, target, reads++, token).ConfigureAwait(false); }
            catch
            {
                context.Input!.RequireRecovery("Combat observer did not return confirmed disconnect evidence.");
                throw;
            }
            if (read is null || !read.CleanupConfirmed)
            {
                context.Input!.RequireRecovery("Combat observer disconnect is unconfirmed.");
                throw new InvalidDataException("combat-observer-cleanup-unconfirmed");
            }
            read = Freeze(read);
            if (!Ready() && runtime.Resume is { } resumeAfterRead && await resumeAfterRead(token).ConfigureAwait(false))
                read = new(Guid.NewGuid().ToString("N"), target, null, null, read.GeometryId, runtime.UtcTicks(),
                    W101CombatPhase.Unknown, [], CleanupConfirmed: true);
            RequireReady();
            Validate(read, target, runtime.UtcTicks(), limits.MaximumAgeMilliseconds, acquiring: dispatches == 0);
            if (!readIds.Add(read.Id)) throw new InvalidDataException("combat-observation-replayed");
            if (read.ObservedUtcTicks <= lastObservedTicks) throw new InvalidDataException("combat-observation-not-newer");
            lastObservedTicks = read.ObservedUtcTicks;
            if (geometry is not null && read.GeometryId != geometry)
                throw new InvalidDataException("combat-geometry-changed");
            if (wizard is not null && read.PlayerSubjectId is not null && read.PlayerSubjectId != wizard)
                throw new InvalidDataException("combat-wizard-changed");
            if (read.Phase is not (W101CombatPhase.Loading or W101CombatPhase.Unknown))
            {
                if (encounter is not null && read.EncounterId != encounter) throw new InvalidDataException("combat-encounter-changed");
                geometry ??= read.GeometryId;
                encounter ??= read.EncounterId;
                wizard ??= read.PlayerSubjectId;
                if (dispatches == 0)
                {
                    if (read.Round is > 0 && read.Round < lastNumberedRound) throw new InvalidDataException("combat-round-regressed-before-input");
                    if (read.Round is > 0) lastNumberedRound = read.Round.Value;
                    if (read.Phase is W101CombatPhase.Targeting or W101CombatPhase.Submitted or W101CombatPhase.Resolving ||
                        read.Phase == W101CombatPhase.Planning && read.SelectedCardSubjectId is not null)
                    {
                        humanRound = lastNumberedRound;
                        awaitingHumanResolution = humanRound == 0 && read.Phase != W101CombatPhase.Resolving;
                    }
                    else if (awaitingHumanResolution && read.Phase == W101CombatPhase.Planning && read.Round is > 0)
                    {
                        // With no observed resolution this could still be the player's original hand.
                        humanRound = read.Round.Value;
                        awaitingHumanResolution = false;
                    }
                }
            }
            if (!(scope?.Invoke(Freeze(read)) ?? true)) throw new InvalidDataException("combat-card-scope-changed");
            var name = $"combat-observation-{reads:D3}.json";
            GameExperiments.WriteAtomic(Path.Combine(context.Directory, name), read);
            events.Add(new { kind = "observation", file = name, read.Id, read.Phase, read.Round });
            return read;
        }
        try
        {
            while (pendingRead is not null || reads < limits.MaximumReads)
            {
                var pending = pendingRead;
                pendingRead = null;
                var read = pending?.Read ?? await ReadAsync().ConfigureAwait(false);
                if (read.Phase is W101CombatPhase.Loading or W101CombatPhase.Unknown)
                {
                    await runtime.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
                    continue;
                }
                if (read.Phase == W101CombatPhase.Defeat) { reason = "combat-defeat-observed"; break; }
                if (opening is null || plan is null)
                {
                    if (read.Phase == W101CombatPhase.Victory)
                    {
                        victoryObservedAt = read.ObservedUtcTicks;
                        reason = "combat-victory-before-turn";
                        break;
                    }
                    if (!Playable(read))
                    {
                        await runtime.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
                        continue;
                    }
                    RequireLivingWizard(read);
                    opening = read;
                    var proposal = pending is { Evaluated: true } evaluated ? evaluated.Plan : await PlanAsync(read).ConfigureAwait(false);
                    if (proposal is null)
                    {
                        reason = "combat-plan-unavailable";
                        if (runtime.CanRecoverWithoutPlan?.Invoke(read) == true) break;
                        await runtime.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
                        continue;
                    }
                    plan = proposal;
                    reason = "combat-turn-budget-exceeded";
                    var graph = Compile(plan!, limits);
                    GameExperiments.WriteAtomic(Path.Combine(context.Directory, "combat-plan.json"), plan!);
                    GameExperiments.WriteAtomic(Path.Combine(context.Directory, "combat-routine.json"), graph);
                    runner = new(graph, new(W101QuestStep.TargetBinding(target), opening.GeometryId,
                        opening.EncounterId + ".round." + opening.Round),
                        new HashSet<string> { SelectCard, SelectTarget, DiscardCard, EnchantCard, ApplyEnchant, Pass }, context.Request.Id);
                }
                var observedTime = runtime.Clock() - TimeSpan.FromTicks(runtime.UtcTicks() - read.ObservedUtcTicks).TotalMilliseconds;
                bool newRound = read.Phase == W101CombatPhase.Planning && read.Round == opening.Round + 1;
                bool victory = read.Phase == W101CombatPhase.Victory && (read.Round == opening.Round || read.Round == opening.Round + 1);
                bool sentFinal = finalActionDispatched && lastReceipt is { Accepted: true, InputReleased: true };
                bool awaitingTarget = !sentFinal && plan!.TargetSubjectId is not null &&
                    lastReceipt is { ActionId: SelectCard, Accepted: true, InputReleased: true };
                if (read.Round != opening.Round && !((sentFinal || awaitingTarget) && (newRound || victory)))
                    throw new InvalidDataException("combat-round-changed-before-verification");
                roundAdvanced |= (sentFinal || awaitingTarget) && newRound;
                if (victory) victoryObservedAt = read.ObservedUtcTicks;
                if (awaitingTarget && victory) { reason = "combat-victory-before-target-selection"; break; }
                if (sentFinal && read.ActionObserved is { } observedAction &&
                    MatchesAction(observedAction, opening, plan!) &&
                    observedTime - TimeSpan.FromTicks(read.ObservedUtcTicks - observedAction.ObservedUtcTicks).TotalMilliseconds > lastReceipt!.TimeMs)
                {
                    if (verifiedAction is null)
                    {
                        verifiedAction = observedAction;
                        events.Add(new { kind = "action-confirmed", snapshotId = read.Id, action = observedAction });
                    }
                    else if (verifiedAction.Outcome != observedAction.Outcome)
                    {
                        events.Add(new { kind = "action-conflict", snapshotId = read.Id, earlier = verifiedAction, later = observedAction });
                        verifiedAction = null;
                        throw new InvalidDataException("combat-action-observation-conflict");
                    }
                }
                bool cardRemovedFromHand = plan!.Kind == W101CombatPlanKind.Discard && sentFinal &&
                    read.Phase == W101CombatPhase.Planning &&
                    !read.Controls.Any(c => c.SubjectId == plan.ControlSubjectId);
                bool verified = sentFinal && (cardRemovedFromHand || (verifiedAction is not null &&
                    (newRound || victory || (plan.Kind == W101CombatPlanKind.Discard && verifiedAction.Outcome == W101CombatActionOutcome.CardDiscarded))));
                if (continueOnNextRound && (sentFinal || awaitingTarget) && newRound && verifiedAction is null &&
                    read.SelectedCardSubjectId is null &&
                    read.PlayerSubjectId == opening.PlayerSubjectId && read.Controls.Any(control =>
                        control.SubjectId == read.PlayerSubjectId && control.Role == W101CombatControlRole.Self && control.Alive == true))
                {
                    // The new round has its own plan and input. Do not retry or credit the previous action.
                    RequireReady();
                    reason = NextRoundWithoutAction;
                    break;
                }
                if (awaitingTarget && newRound) { reason = "combat-round-advanced-before-target-selection"; break; }
                if (awaitingTarget && read.Phase is (W101CombatPhase.Submitted or W101CombatPhase.Resolving))
                    targetSelectionEnded = true;
                if (targetSelectionEnded)
                {
                    // The client has started resolving this round. A flickering target panel cannot reopen it.
                    await runtime.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
                    continue;
                }
                var scene = verified ? "TurnVerified" :
                    read.Phase == W101CombatPhase.Targeting && read.SelectedCardSubjectId == plan!.ControlSubjectId ? "CardSelected" :
                    plan!.SecondaryControlSubjectId is { } eid && read.Phase == W101CombatPhase.Targeting && read.SelectedCardSubjectId == eid ? "EnchantSelected" :
                    plan!.SecondaryControlSubjectId is { } eid2 && read.Phase == W101CombatPhase.Planning && !read.Controls.Any(c => c.SubjectId == eid2) ? "EnchantApplied" :
                    read.Phase == W101CombatPhase.Planning ? "Ready" : "Unknown";
                var binding = new RoutineBinding(W101QuestStep.TargetBinding(target), opening.GeometryId,
                    opening.EncounterId + ".round." + opening.Round);
                var decision = runner!.Observe(new(observedTime, scene, binding, Fresh: true, TargetReady: true,
                    ContextVerified: true, InputOwned: Owned(), ControlVerified: true,
                    OutcomeForProposalId: lastReceipt?.ProposalId));
                events.Add(new { kind = "decision", decision });
                if (decision.Completed)
                {
                    complete = true;
                    reason = victory ? "battle-victory-observed-after-turn"
                        : plan!.Kind == W101CombatPlanKind.Discard ? "card-discarded-observed"
                        : "next-round-observed";
                    break;
                }
                if (decision.Stopped) { reason = decision.Reason; break; }
                if (!decision.IsProposal)
                {
                    await runtime.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
                    continue;
                }
                // A fresh observation resolves semantic identities to this snapshot's geometry.
                // Never reuse the initial hand index or previous target coordinates.
                var selectingTarget = decision.ActionId == SelectTarget;
                var fresh = await ReadAsync().ConfigureAwait(false);
                while (fresh.Phase is W101CombatPhase.Loading or W101CombatPhase.Unknown ||
                    (selectingTarget && fresh.Phase == W101CombatPhase.Targeting && fresh.Round == opening.Round &&
                     fresh.PlayerSubjectId == opening.PlayerSubjectId && fresh.SelectedCardSubjectId == plan!.ControlSubjectId &&
                     !fresh.Controls.Any(c => c.SubjectId == plan.TargetSubjectId)))
                {
                    if (fresh.Phase == W101CombatPhase.Targeting)
                    {
                        events.Add(new { kind = "awaiting-target-control", fresh.Id, plan!.TargetSubjectId });
                        if (reads >= limits.MaximumReads) throw new InvalidDataException("combat-target-still-missing");
                    }
                    await runtime.Delay(limits.PollMilliseconds, token).ConfigureAwait(false);
                    fresh = await ReadAsync().ConfigureAwait(false);
                }
                if (selectingTarget && (fresh.Phase is W101CombatPhase.Victory or W101CombatPhase.Defeat or
                    W101CombatPhase.Submitted or W101CombatPhase.Resolving ||
                    fresh.Phase == W101CombatPhase.Planning && fresh.Round != opening.Round))
                {
                    pendingRead = (fresh, false, null);
                    continue;
                }
                if (dispatches == 0)
                {
                    if (!Playable(fresh) || fresh.Round != opening.Round || !SameHand(opening, fresh))
                    {
                        Reacquire(fresh, "hand-or-turn-changed");
                        continue;
                    }
                    RequireLivingWizard(fresh);
                }
                if (fresh.Round != opening.Round || fresh.EncounterId != opening.EncounterId || fresh.ObservedUtcTicks <= read.ObservedUtcTicks)
                    throw new InvalidDataException("combat-dispatch-context-is-not-newer-and-matching");
                if (fresh.PlayerSubjectId != opening.PlayerSubjectId)
                    throw new InvalidDataException("combat-wizard-unverified");
                var applyingEnchant = decision.ActionId == ApplyEnchant;
                var enchanting = decision.ActionId == EnchantCard;
                if (selectingTarget ? fresh.Phase != W101CombatPhase.Targeting || fresh.SelectedCardSubjectId != plan!.ControlSubjectId :
                    applyingEnchant ? fresh.Phase != W101CombatPhase.Targeting || fresh.SelectedCardSubjectId != plan!.SecondaryControlSubjectId :
                    fresh.Phase != W101CombatPhase.Planning)
                    throw new InvalidDataException("combat-selection-state-changed");
                if (dispatches == 0 && !selectingTarget && !applyingEnchant)
                {
                    // A matching button alone does not renew an old decision: HP, pips,
                    // effects or metadata may have changed while the control stayed put.
                    var confirmedPlan = await PlanAsync(fresh).ConfigureAwait(false);
                    events.Add(new { kind = "plan-revalidation", fresh.Id, confirmedPlan });
                    if (confirmedPlan != plan! with { SnapshotId = fresh.Id })
                    {
                        Reacquire(fresh, "plan-changed", evaluated: true, replacement: confirmedPlan);
                        continue;
                    }
                    GameExperiments.WriteAtomic(Path.Combine(context.Directory, "combat-confirmed-plan.json"), confirmedPlan);
                }
                var subject = selectingTarget ? plan!.TargetSubjectId! :
                    enchanting ? plan!.SecondaryControlSubjectId! : plan!.ControlSubjectId;
                var control = UniqueControl(fresh, subject);
                var expectedRole = selectingTarget ? control.Role == UniqueControl(opening, plan!.TargetSubjectId!).Role :
                    control.Role == (plan.Kind == W101CombatPlanKind.Pass ? W101CombatControlRole.Pass : W101CombatControlRole.Card);
                if (!expectedRole || (plan.Kind != W101CombatPlanKind.Discard && !control.Enabled)) throw new InvalidDataException("combat-control-role-or-availability-changed");
                if (selectingTarget && control.Alive != true) throw new InvalidDataException("combat-target-not-confirmed-alive");
                var maxDispatches = (plan.SecondaryControlSubjectId is not null ? 2 : 0) + (plan.TargetSubjectId is not null ? 2 : 1);
                if (dispatches >= maxDispatches) throw new InvalidOperationException("combat-dispatch-budget-exceeded");
                bool Gate() => Ready() && runtime.UtcTicks() >= fresh.ObservedUtcTicks &&
                    runtime.UtcTicks() - fresh.ObservedUtcTicks <= TimeSpan.FromMilliseconds(limits.MaximumAgeMilliseconds).Ticks;
                if (!Gate()) throw new InvalidOperationException("combat-dispatch-evidence-expired");
                var action = new W101CombatDispatch(decision.ProposalId!, decision.ActionId!, fresh.Id, fresh.GeometryId, control);
                dispatches++;
                var dispatchedAt = runtime.Clock();
                RoutineReceipt receipt;
                try { receipt = await runtime.Dispatch(action, context, Gate, token).ConfigureAwait(false); }
                catch
                {
                    context.Input!.RequireRecovery("Combat input did not return a confirmed release receipt.");
                    throw;
                }
                if (receipt is null || !receipt.InputReleased)
                {
                    context.Input!.RequireRecovery("Combat input release is unconfirmed.");
                    throw new InvalidDataException("combat-input-release-unconfirmed");
                }
                events.Add(new { kind = "input-receipt", action, receipt, releaseConfirmedUtcTicks = runtime.UtcTicks() });
                if (!double.IsFinite(receipt.TimeMs) || receipt.TimeMs < dispatchedAt || receipt.TimeMs > runtime.Clock())
                { reason = "combat-receipt-time-invalid"; break; }
                runner.RecordReceipt(receipt);
                if (runner.Status.Stopped || !receipt.Accepted) { reason = "combat-dispatch-unconfirmed"; break; }
                lastReceipt = receipt;
                finalActionDispatched = selectingTarget ||
                    (decision.ActionId == SelectCard && plan.TargetSubjectId is null) ||
                    decision.ActionId is Pass or DiscardCard;
            }
        }
        catch (OperationCanceledException) { reason = deadline.IsCancellationRequested ? "combat-turn-deadline-exceeded" : "combat-turn-cancelled"; }
        catch (Exception error) { reason = error.Message.Length <= 400 ? error.Message : error.Message[..400]; }
        bool victoryObserved = victoryObservedAt.HasValue;
        if (!complete && finalActionDispatched && verifiedAction is null && (roundAdvanced || victoryObserved) &&
            reason == "combat-turn-budget-exceeded")
            reason = "combat-action-outcome-unverified";
        var cleanup = context.Input?.RecoveryRequired != true;
        var outcomeUnverified = dispatches > 0 && !complete;
        if (victoryObservedAt is long victoryTicks)
            runtime.Hub?.PublishCombatObservation(target, victoryTicks, false);
        runtime.Hub?.PublishActions(a => a with
        {
            ActiveOperationId = null,
            ActiveActionKind = null,
            ActiveTargetId = null,
            LastReceiptId = context.Request.Id,
            LastReceiptAction = Id,
            LastReceiptAccepted = complete,
            LastReceiptReleased = cleanup,
            LastReceiptSummary = reason,
        });
        GameExperiments.WriteAtomic(report, new
        {
            schemaVersion = 2,
            target,
            limits,
            openingSnapshotId = opening?.Id,
            plan,
            reason,
            reads,
            planningCalls,
            dispatches,
            turnVerified = complete,
            victoryObserved,
            questProgressVerified = false,
            roundAdvanced,
            actionVerified = verifiedAction is not null,
            verifiedAction,
            spellCastObserved = verifiedAction?.Outcome == W101CombatActionOutcome.SpellCast,
            outcomeUnverified,
            cleanupConfirmed = cleanup,
            elapsedMs = runtime.Clock() - started,
            events,
            scope = "One observed turn. No damage, loot, collection count or whole-quest completion is inferred."
        });
        return new(!cleanup ? OperationState.CleanupFailed : deadline.IsCancellationRequested ? OperationState.TimedOut : token.IsCancellationRequested ? OperationState.Cancelled :
            complete ? OperationState.Completed : outcomeUnverified ? OperationState.Unknown : OperationState.Failed,
            reason, [report]);
    }

    private static W101CombatSnapshot Freeze(W101CombatSnapshot source)
    {
        if (source.Controls is null || source.Controls.Length > MaximumControls) throw new InvalidDataException("combat-control-budget-exceeded");
        var payload = source.PlannerInput.ValueKind == JsonValueKind.Undefined ? JsonSerializer.SerializeToElement<object?>(null) : source.PlannerInput.Clone();
        if (Encoding.UTF8.GetByteCount(payload.GetRawText()) > MaximumPlannerBytes) throw new InvalidDataException("combat-planner-payload-budget-exceeded");
        return source with { Controls = source.Controls.ToArray(), PlannerInput = payload };
    }
    private static bool SameHand(W101CombatSnapshot opening, W101CombatSnapshot fresh) =>
        opening.Controls.Where(c => c.Role == W101CombatControlRole.Card).Select(c => c.SubjectId).ToHashSet(StringComparer.Ordinal)
            .SetEquals(fresh.Controls.Where(c => c.Role == W101CombatControlRole.Card).Select(c => c.SubjectId));

    private static void RequireLivingWizard(W101CombatSnapshot read)
    {
        if (read.PlayerSubjectId is null || !read.Controls.Any(control =>
                control.SubjectId == read.PlayerSubjectId && control.Role == W101CombatControlRole.Self && control.Alive == true))
            throw new InvalidDataException("combat-wizard-unverified");
    }

    private static void Validate(W101CombatSnapshot read, WizwalkerTarget target, long now, int maximumAge, bool acquiring)
    {
        static bool Text(string? value) => W101QuestStep.ValidText(value, 128);
        if (read.Target != target) throw new InvalidDataException("combat-target-changed");
        if (!Text(read.Id) || !Text(read.GeometryId) || !Enum.IsDefined(read.Phase) || read.ObservedUtcTicks <= 0 ||
            now < read.ObservedUtcTicks || now - read.ObservedUtcTicks > TimeSpan.FromMilliseconds(maximumAge).Ticks)
            throw new InvalidDataException("combat-observation-invalid-or-stale");
        bool awaitingRound = acquiring && read.Phase is (W101CombatPhase.Planning or W101CombatPhase.Targeting or W101CombatPhase.Submitted or W101CombatPhase.Resolving);
        if (read.Phase is not (W101CombatPhase.Loading or W101CombatPhase.Unknown) &&
            (!Text(read.EncounterId) || read.Round is < 0 or > 10000 || !awaitingRound && read.Round is (null or 0)))
            throw new InvalidDataException("combat-encounter-or-round-unknown");
        var ids = new HashSet<string>(StringComparer.Ordinal);
        var subjects = new HashSet<string>(StringComparer.Ordinal);
        foreach (var control in read.Controls)
        {
            if (control is null || !Text(control.Id) || !Text(control.SubjectId) || !ids.Add(control.Id) || !subjects.Add(control.SubjectId) ||
                !Enum.IsDefined(control.Role) || !ValidBounds(control.Bounds)) throw new InvalidDataException("combat-control-ambiguous-or-invalid");
        }
        if (read.SelectedCardSubjectId is not null && !Text(read.SelectedCardSubjectId)) throw new InvalidDataException("combat-selected-card-invalid");
        if (read.PlayerSubjectId is not null && !Text(read.PlayerSubjectId)) throw new InvalidDataException("combat-wizard-subject-invalid");
        if (read.ActionObserved is { } action &&
            (!Enum.IsDefined(action.Outcome) || action.Round is < 1 or > 10000 ||
             !Text(action.ActorSubjectId) || !Text(action.ControlSubjectId) ||
             (action.TargetSubjectId is not null && !Text(action.TargetSubjectId)) ||
             ((action.Outcome is W101CombatActionOutcome.PassConfirmed or W101CombatActionOutcome.CardDiscarded) && action.TargetSubjectId is not null) ||
             action.ObservedUtcTicks <= 0 || action.ObservedUtcTicks > read.ObservedUtcTicks))
            throw new InvalidDataException("combat-action-observation-invalid");
    }
    internal static bool MatchesAction(W101CombatActionObservation action, W101CombatSnapshot opening, W101CombatTurnPlan plan) =>
        action.Round == opening.Round && action.ActorSubjectId == opening.PlayerSubjectId && action.ControlSubjectId == plan.ControlSubjectId &&
        action.TargetSubjectId == plan.TargetSubjectId &&
        (plan.Kind switch
        {
            W101CombatPlanKind.Pass => action.Outcome == W101CombatActionOutcome.PassConfirmed,
            W101CombatPlanKind.Discard => action.Outcome == W101CombatActionOutcome.CardDiscarded,
            _ => action.Outcome is W101CombatActionOutcome.SpellCast or W101CombatActionOutcome.SpellFizzled,
        });
    private static bool ValidBounds(RectangleF r) => float.IsFinite(r.X) && float.IsFinite(r.Y) &&
        float.IsFinite(r.Width) && float.IsFinite(r.Height) && r.X >= 0 && r.Y >= 0 && r.Width > 0 && r.Height > 0 &&
        r.Right <= 1 && r.Bottom <= 1;
    private static W101CombatControl UniqueControl(W101CombatSnapshot snapshot, string subject) =>
        snapshot.Controls.SingleOrDefault(c => c.SubjectId == subject) ?? throw new InvalidDataException("combat-selected-control-unavailable");
    private static void ValidatePlan(W101CombatTurnPlan? plan, W101CombatSnapshot snapshot)
    {
        if (plan is null || !Enum.IsDefined(plan.Kind) || plan.SnapshotId != snapshot.Id)
            throw new InvalidDataException("combat-plan-missing-or-wrong-snapshot");
        var control = UniqueControl(snapshot, plan.ControlSubjectId);
        if (control.Role != (plan.Kind == W101CombatPlanKind.Pass ? W101CombatControlRole.Pass : W101CombatControlRole.Card) ||
            (plan.Kind != W101CombatPlanKind.Discard && !control.Enabled))
            throw new InvalidDataException("combat-plan-control-unavailable");
        if (plan.SecondaryControlSubjectId is { } enchantId)
        {
            if (plan.Kind != W101CombatPlanKind.Card || enchantId == plan.ControlSubjectId)
                throw new InvalidDataException("combat-plan-enchant-invalid");
            var enchant = UniqueControl(snapshot, enchantId);
            if (!enchant.Enabled || enchant.Role != W101CombatControlRole.Card)
                throw new InvalidDataException("combat-plan-enchant-unavailable");
        }
        if (plan.TargetSubjectId is not null)
        {
            var target = UniqueControl(snapshot, plan.TargetSubjectId);
            if (plan.Kind != W101CombatPlanKind.Card || target.Alive != true ||
                target.Role is not (W101CombatControlRole.Enemy or W101CombatControlRole.Self) ||
                (target.Role == W101CombatControlRole.Self && target.SubjectId != snapshot.PlayerSubjectId))
                throw new InvalidDataException("combat-plan-target-unavailable");
        }
    }
    private static RoutineGraph Compile(W101CombatTurnPlan plan, W101CombatTurnLimits limits)
    {
        double timeout = limits.TimeoutSeconds * 1000;
        var target = plan.TargetSubjectId is not null;
        var hasEnchant = plan.SecondaryControlSubjectId is not null;
        var done = new RoutineNode("done", [], "TurnVerified");
        var nodes = new List<RoutineNode>();
        if (hasEnchant)
        {
            nodes.Add(new("enchant", [new("enchant", "Ready", EnchantCard, ["EnchantSelected"], "apply", timeout, true, true)]));
            nodes.Add(new("apply", [new("apply", "EnchantSelected", ApplyEnchant, ["EnchantApplied"], "choose", timeout, true, true)]));
            nodes.Add(new("choose", [new("choose", "EnchantApplied", SelectCard,
                [target ? "CardSelected" : "TurnVerified"], target ? "target" : "done", timeout, true, true)]));
        }
        else
        {
            var firstAction = plan.Kind == W101CombatPlanKind.Pass ? Pass : plan.Kind == W101CombatPlanKind.Discard ? DiscardCard : SelectCard;
            nodes.Add(new("choose", [new("choose", "Ready", firstAction,
                [target ? "CardSelected" : "TurnVerified"], target ? "target" : "done", timeout, true, true)]));
        }
        if (target)
            nodes.Add(new("target", [new("target", "CardSelected", SelectTarget, ["TurnVerified"], "done", timeout, true, true)]));
        nodes.Add(done);
        var maxSteps = (hasEnchant ? 2 : 0) + (target ? 2 : 1);
        return new(1, "combat-one-turn", "wizard101", hasEnchant ? "enchant" : "choose", timeout, maxSteps, ["Loading", "Unknown"], [.. nodes]);
    }
}
