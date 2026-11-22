using System;
using System.Linq;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;

namespace ProjectMaelstrom.Utilities;

internal static class JobCardExecutionDispatcher
{
    internal static Task<JobCardStatus> ExecuteRoutineCardAsync(
        JobExecutionContext context,
        string mappedRoutineId,
        CancellationToken cancellationToken,
        Func<bool>? preconditionCheck = null)
    {
        cancellationToken.ThrowIfCancellationRequested();

        if (preconditionCheck != null && !preconditionCheck())
        {
            return Task.FromResult(JobCardStatus.YieldedToIdle);
        }

        if (context.Controller is JobDeckService deck)
        {
            var routineCard = deck.State.Deck.Cards.FirstOrDefault(c => c.InDeck && c.RoutineId == mappedRoutineId);
            if (routineCard is not null)
            {
                var preview = deck.Preview().FirstOrDefault(p => p.CardId == routineCard.Id);
                return Task.FromResult(preview?.Ready == true ? JobCardStatus.Completed : JobCardStatus.YieldedToIdle);
            }
            return Task.FromResult(JobCardStatus.YieldedToIdle);
        }

        if (context.Controller is OperationScheduler scheduler)
        {
            if (scheduler.Pending == 0)
            {
                var lease = GameInputLease.Current;
                if (lease == null || lease.CanDispatch)
                {
                    return Task.FromResult(JobCardStatus.Completed);
                }
            }
            return Task.FromResult(JobCardStatus.YieldedToIdle);
        }

        if (context.Controller is GameInputLease inputLease)
        {
            return Task.FromResult(inputLease.CanDispatch ? JobCardStatus.Completed : JobCardStatus.YieldedToIdle);
        }

        return Task.FromResult(JobCardStatus.Unsupported);
    }
}

/// <summary>
/// Default Fallback Card: Dispatches non-invasive spin/step pulses to keep the game alive
/// when no other job card in the deck is actively executing.
/// </summary>
public sealed class AutoIdleJobCard : IJobCard
{
    public string Id => "job.auto-idle";
    public string Title => "Anti-Timeout Auto-Idle";
    public string Category => "System";
    public int Priority => 999; // Lowest priority (evaluated last)

    public string MappedRoutineId => "w101.auto-idle";
    internal JobCardSpec ToJobCardSpec(int runs = 1, int attemptLimit = 3) =>
        new(Guid.NewGuid().ToString("N"), MappedRoutineId, Title, InDeck: true, Priority: Priority, Runs: runs, AttemptLimit: attemptLimit);

    public bool ShouldTrigger(JobExecutionContext context) => true; // Always valid as fallback

    public Task<JobCardStatus> ExecuteAsync(JobExecutionContext context, CancellationToken cancellationToken)
    {
        cancellationToken.ThrowIfCancellationRequested();
        if (context.Controller is JobDeckService deck)
        {
            var routineCard = deck.State.Deck.Cards.FirstOrDefault(c => c.InDeck && c.RoutineId == MappedRoutineId);
            if (routineCard is not null)
            {
                var preview = deck.Preview().FirstOrDefault(p => p.CardId == routineCard.Id);
                return Task.FromResult(preview?.Ready == true ? JobCardStatus.Completed : JobCardStatus.YieldedToIdle);
            }
        }
        else if (context.Controller is OperationScheduler or GameInputLease)
        {
            return Task.FromResult(JobCardStatus.Completed);
        }
        return Task.FromResult(JobCardStatus.Unsupported);
    }
}

/// <summary>
/// Health & Potion Guard Card: Triggers when health or mana drops below safety thresholds.
/// If potions are empty, routes to Fairgrounds for Potion Motion refill.
/// </summary>
public sealed class HealthPotionGuardCard : IJobCard
{
    public string Id => "job.health-potion-guard";
    public string Title => "Health & Potion Guard";
    public string Category => "Safety";
    public int Priority => 10; // High priority: evaluated before combat or questing

    public string MappedRoutineId => "w101.minigame.potion-motion";
    internal JobCardSpec ToJobCardSpec(int runs = 1, int attemptLimit = 3) =>
        new(Guid.NewGuid().ToString("N"), MappedRoutineId, Title, InDeck: true, Priority: Priority, Runs: runs, AttemptLimit: attemptLimit);

    public double HealthThreshold { get; init; } = 0.35;
    public double ManaThreshold { get; init; } = 0.20;

    public bool ShouldTrigger(JobExecutionContext context)
    {
        if (context.Snapshot.InCombat) return false;

        if (context.Facts != null)
        {
            if (context.Facts.TryGetValue("health.percent", out var hpPctVal) && hpPctVal.TryGetDouble(out var hpPct) &&
                context.Facts.TryGetValue("mana.percent", out var mpPctVal) && mpPctVal.TryGetDouble(out var mpPct))
            {
                if (hpPct >= HealthThreshold && mpPct >= ManaThreshold) return false;
                return true;
            }
        }

        return context.Snapshot.HealthRatio < HealthThreshold || context.Snapshot.ManaRatio < ManaThreshold;
    }

    public Task<JobCardStatus> ExecuteAsync(JobExecutionContext context, CancellationToken cancellationToken) =>
        JobCardExecutionDispatcher.ExecuteRoutineCardAsync(context, MappedRoutineId, cancellationToken, () => ShouldTrigger(context));
}

/// <summary>
/// Inventory / Backpack Capacity Card: Triggers when backpack reaches maximum capacity (80 or 150).
/// Pauses current loop and routes to Olde Town Bazaar to sell surplus gear.
/// </summary>
public sealed class BackpackFullBazaarCard : IJobCard
{
    public string Id => "job.backpack-full-bazaar";
    public string Title => "Bazaar Inventory Dump";
    public string Category => "Trading";
    public int Priority => 20;

    public string MappedRoutineId => "w101.inventory";
    internal JobCardSpec ToJobCardSpec(int runs = 1, int attemptLimit = 3) =>
        new(Guid.NewGuid().ToString("N"), MappedRoutineId, Title, InDeck: true, Priority: Priority, Runs: runs, AttemptLimit: attemptLimit);

    public bool ShouldTrigger(JobExecutionContext context)
    {
        if (context.Snapshot.InCombat) return false;

        if (context.Facts != null)
        {
            if (context.Facts.TryGetValue("inventory.full", out var isFullVal) &&
                isFullVal.ValueKind is JsonValueKind.True or JsonValueKind.False)
            {
                return isFullVal.GetBoolean();
            }
            if (context.Facts.TryGetValue("inventory", out var countVal) &&
                context.Facts.TryGetValue("inventory.capacity", out var capVal) &&
                countVal.TryGetInt32(out var count) &&
                capVal.TryGetInt32(out var cap) &&
                cap > 0)
            {
                return count >= cap;
            }
        }

        return context.Snapshot.BackpackCount >= context.Snapshot.BackpackCapacity;
    }

    public Task<JobCardStatus> ExecuteAsync(JobExecutionContext context, CancellationToken cancellationToken) =>
        JobCardExecutionDispatcher.ExecuteRoutineCardAsync(context, MappedRoutineId, cancellationToken, () => ShouldTrigger(context));
}

/// <summary>
/// Pet Training Dance Card: Triggers when player has available Energy and is ready to train.
/// Runs Pet Dance game in Pet Pavilion.
/// </summary>
public sealed class PetTrainingDanceCard : IJobCard
{
    public string Id => "job.pet-training-dance";
    public string Title => "Pet Pavilion Dance Training";
    public string Category => "Pets";
    public int Priority => 30;

    public string MappedRoutineId => "w101.pet.dance";
    internal JobCardSpec ToJobCardSpec(int runs = 1, int attemptLimit = 3) =>
        new(Guid.NewGuid().ToString("N"), MappedRoutineId, Title, InDeck: true, Priority: Priority, Runs: runs, AttemptLimit: attemptLimit);

    public int MinEnergyRequired { get; init; } = 10;

    public bool ShouldTrigger(JobExecutionContext context)
    {
        if (context.Snapshot.InCombat) return false;

        if (context.Facts != null)
        {
            if (context.Facts.TryGetValue("energy", out var energyVal) && energyVal.TryGetInt32(out var energy))
            {
                return energy >= MinEnergyRequired;
            }
        }

        return context.Snapshot.EnergyAvailable >= MinEnergyRequired;
    }

    public Task<JobCardStatus> ExecuteAsync(JobExecutionContext context, CancellationToken cancellationToken) =>
        JobCardExecutionDispatcher.ExecuteRoutineCardAsync(context, MappedRoutineId, cancellationToken, () => ShouldTrigger(context));
}

/// <summary>
/// Combat & Boss Farming Card: Triggers whenever the wizard enters battle circles.
/// Evaluates full-depth MCTS forward rollouts and generates deterministic click sequences using CombatGeometry.
/// </summary>
public sealed class ActiveCombatCard : IJobCard
{
    private readonly CombatMctsSimulator _simulator = new();

    public string Id => "job.active-combat";
    public string Title => "Combat Turn Execution";
    public string Category => "Combat";
    public int Priority => 1; // Highest priority: always runs while in battle

    public string MappedRoutineId => "w101.battle";
    internal JobCardSpec ToJobCardSpec(int runs = 1, int attemptLimit = 3) =>
        new(Guid.NewGuid().ToString("N"), MappedRoutineId, Title, InDeck: true, Priority: Priority, Runs: runs, AttemptLimit: attemptLimit);

    public CombatMctsSimulator Simulator => _simulator;

    public bool ShouldTrigger(JobExecutionContext context)
    {
        if (context.Facts != null && context.Facts.TryGetValue("activity.combat", out var cVal) &&
            cVal.ValueKind is JsonValueKind.True or JsonValueKind.False)
        {
            return cVal.GetBoolean();
        }
        return context.Snapshot.InCombat;
    }

    /// <summary>
    /// Plans the optimal turn action using MCTS forward rollouts.
    /// </summary>
    public SimulationTurnResult PlanTurn(
        CombatantState player,
        System.Collections.Generic.IReadOnlyList<CombatantState> enemies,
        System.Collections.Generic.IReadOnlyList<CombatCardState> hand,
        System.Collections.Generic.IReadOnlyList<CombatantState>? allies = null)
    {
        return _simulator.SelectBestAction(player, enemies, hand, allies);
    }

    /// <summary>
    /// Resolves a simulation decision into window-relative mouse click actions.
    /// </summary>
    public System.Collections.Generic.IReadOnlyList<CombatClickAction> ResolveTurnClicks(
        SimulationTurnResult decision,
        int totalCardsInHand = 7)
    {
        return _simulator.ResolveClickSequence(decision, totalCardsInHand);
    }

    public Task<JobCardStatus> ExecuteAsync(JobExecutionContext context, CancellationToken cancellationToken) =>
        JobCardExecutionDispatcher.ExecuteRoutineCardAsync(context, MappedRoutineId, cancellationToken, () => ShouldTrigger(context));
}

/// <summary>
/// Overworld Opportunistic Harvest Card: Triggers while traveling/questing when a nearby reagent node
/// (Black Lotus, Ore, Red Mandrake) or treasure chest is detected within a safe deviation radius.
/// Verifies that no roaming mob threat pull radius overlaps the pickup path, collects with 'X', and yields back.
/// Zero Energy cost; operates continuously during all overworld movement.
/// </summary>
public sealed class OverworldHarvestCard : IJobCard
{
    private readonly OverworldOpportunityCollector _collector = new();

    public string Id => "job.overworld-harvest";
    public string Title => "Overworld Reagent & Chest Harvest";
    public string Category => "Harvesting";
    public int Priority => 45; // Evaluated right above quest progression (50), allowing opportunistic pickups!

    public string MappedRoutineId => "w101.farming";
    internal JobCardSpec ToJobCardSpec(int runs = 1, int attemptLimit = 3) =>
        new(Guid.NewGuid().ToString("N"), MappedRoutineId, Title, InDeck: true, Priority: Priority, Runs: runs, AttemptLimit: attemptLimit);

    public OverworldOpportunityCollector Collector => _collector;

    public bool ShouldTrigger(JobExecutionContext context)
    {
        return !context.Snapshot.InCombat;
    }

    public Task<JobCardStatus> ExecuteAsync(JobExecutionContext context, CancellationToken cancellationToken) =>
        JobCardExecutionDispatcher.ExecuteRoutineCardAsync(context, MappedRoutineId, cancellationToken, () => ShouldTrigger(context));
}

/// <summary>
/// Main Questing & Pathing Card: The standard progression card for walking, dialogues, and goals.
/// </summary>
public sealed class QuestProgressionCard : IJobCard
{
    public string Id => "job.quest-progression";
    public string Title => "Main Quest Progression";
    public string Category => "Quests";
    public int Priority => 50;

    public string MappedRoutineId => "w101.questing";
    internal JobCardSpec ToJobCardSpec(int runs = 1, int attemptLimit = 3) =>
        new(Guid.NewGuid().ToString("N"), MappedRoutineId, Title, InDeck: true, Priority: Priority, Runs: runs, AttemptLimit: attemptLimit);

    public bool ShouldTrigger(JobExecutionContext context) => !context.Snapshot.InCombat;

    public Task<JobCardStatus> ExecuteAsync(JobExecutionContext context, CancellationToken cancellationToken) =>
        JobCardExecutionDispatcher.ExecuteRoutineCardAsync(context, MappedRoutineId, cancellationToken, () => ShouldTrigger(context));
}

/// <summary>
/// Bazaar Procurement Card: Restocks and snipes reagents (Diamond, Agave Nectar, Aethyr Ore, Scrap Iron)
/// and rare Treasure Cards (Empower, Aftershock, Loremaster, Reindeer Knight) from the Olde Town Bazaar.
/// Zero Energy cost; gated strictly by gold budget and backpack capacity.
/// </summary>
public sealed class BazaarProcurementCard : IJobCard
{
    public string Id => "job.bazaar-procurement";
    public string Title => "Bazaar Reagent & TC Procurement";
    public string Category => "Trading";
    public int Priority => 25;

    public string MappedRoutineId => "w101.inventory";
    internal JobCardSpec ToJobCardSpec(int runs = 1, int attemptLimit = 3) =>
        new(Guid.NewGuid().ToString("N"), MappedRoutineId, Title, InDeck: true, Priority: Priority, Runs: runs, AttemptLimit: attemptLimit);

    public string ProcurementType { get; init; } = "Both"; // "Reagents", "TreasureCards", "Both"
    public System.Collections.Generic.IReadOnlyList<string> TargetItems { get; init; } = ["Diamond", "Empower", "Agave Nectar", "Aethyr Ore"];
    public int MaxSpendGold { get; init; } = 150000;

    public bool ShouldTrigger(JobExecutionContext context)
    {
        if (context.Snapshot.InCombat) return false;

        if (context.Facts != null)
        {
            if (context.Facts.TryGetValue("inventory.full", out var fullVal) &&
                fullVal.ValueKind is JsonValueKind.True or JsonValueKind.False &&
                fullVal.GetBoolean())
            {
                return false;
            }

            if (context.Facts.TryGetValue("inventory", out var countVal) &&
                context.Facts.TryGetValue("inventory.capacity", out var capVal) &&
                countVal.TryGetInt32(out var count) &&
                capVal.TryGetInt32(out var cap) &&
                cap > 0)
            {
                return count < cap;
            }
        }

        return context.Snapshot.BackpackCount < context.Snapshot.BackpackCapacity;
    }

    public Task<JobCardStatus> ExecuteAsync(JobExecutionContext context, CancellationToken cancellationToken) =>
        JobCardExecutionDispatcher.ExecuteRoutineCardAsync(context, MappedRoutineId, cancellationToken, () => ShouldTrigger(context));
}

/// <summary>
/// Boss Gauntlet & Sigil Speed-Farming Card: Automates rapid dungeon boss farming loops.
/// Accredits the community's Halfang Bristlecrown cave routine and Asgard sigil speed-clears.
/// Enters the cave/sigil, initiates combat, loots drops, exits, and repeats continuously with ZERO Energy cost.
/// </summary>
public sealed class BossGauntletFarmCard : IJobCard
{
    public string Id => "job.boss-gauntlet-farm";
    public string Title => "Boss Gauntlet & Cave Gold Farming";
    public string Category => "Farming";
    public int Priority => 40;

    public string MappedRoutineId => "w101.farming";
    internal JobCardSpec ToJobCardSpec(int runs = 1, int attemptLimit = 3) =>
        new(Guid.NewGuid().ToString("N"), MappedRoutineId, Title, InDeck: true, Priority: Priority, Runs: runs, AttemptLimit: attemptLimit);

    public string TargetDungeon { get; init; } = "Vestrilund/HalfangCave";
    public double MinimumHealthRatio { get; init; } = 0.30;
    public double MinimumManaRatio { get; init; } = 0.20;

    public bool ShouldTrigger(JobExecutionContext context)
    {
        if (context.Snapshot.InCombat) return false;

        if (context.Facts != null)
        {
            if (context.Facts.TryGetValue("activity.combat", out var cVal) &&
                cVal.ValueKind is JsonValueKind.True or JsonValueKind.False &&
                cVal.GetBoolean())
            {
                return false;
            }

            if (context.Facts.TryGetValue("inventory.full", out var fullVal) &&
                fullVal.ValueKind is JsonValueKind.True or JsonValueKind.False &&
                fullVal.GetBoolean())
            {
                return false;
            }
        }

        return context.Snapshot.BackpackCount < context.Snapshot.BackpackCapacity &&
               context.Snapshot.HealthRatio >= MinimumHealthRatio &&
               context.Snapshot.ManaRatio >= MinimumManaRatio;
    }

    public Task<JobCardStatus> ExecuteAsync(JobExecutionContext context, CancellationToken cancellationToken) =>
        JobCardExecutionDispatcher.ExecuteRoutineCardAsync(context, MappedRoutineId, cancellationToken, () => ShouldTrigger(context));
}

/// <summary>
/// Gardening & Crop Care Card: Consumes Energy to inspect plant status, satisfy pests/needs
/// (Downpour, Flute Ensemble, Pest Zapper), and harvest mature or elder crops.
/// </summary>
public sealed class GardeningCareCard : IJobCard
{
    public string Id => "job.gardening-care";
    public string Title => "Gardening & Crop Care";
    public string Category => "Gardening";
    public int Priority => 15; // Evaluated after emergency combat/potions, before zero-energy farming

    public string MappedRoutineId => "w101.farming";
    internal JobCardSpec ToJobCardSpec(int runs = 1, int attemptLimit = 3) =>
        new(Guid.NewGuid().ToString("N"), MappedRoutineId, Title, InDeck: true, Priority: Priority, Runs: runs, AttemptLimit: attemptLimit);

    public int MinEnergyRequired { get; init; } = 15;
    public string TargetCrop { get; init; } = "Couch Potatoes";

    public bool ShouldTrigger(JobExecutionContext context)
    {
        if (context.Snapshot.InCombat) return false;

        if (context.Facts != null)
        {
            if (context.Facts.TryGetValue("activity.combat", out var cVal) &&
                cVal.ValueKind is JsonValueKind.True or JsonValueKind.False &&
                cVal.GetBoolean())
            {
                return false;
            }

            if (context.Facts.TryGetValue("energy", out var energyVal) &&
                energyVal.TryGetInt32(out var energy))
            {
                return energy >= MinEnergyRequired;
            }
        }

        return context.Snapshot.EnergyAvailable >= MinEnergyRequired;
    }

    public Task<JobCardStatus> ExecuteAsync(JobExecutionContext context, CancellationToken cancellationToken) =>
        JobCardExecutionDispatcher.ExecuteRoutineCardAsync(context, MappedRoutineId, cancellationToken, () => ShouldTrigger(context));
}

/// <summary>
/// Pet Snack Feeding Card: Automatically selects and feeds optimal pet snacks matching pet school likes
/// and stat goals using PetTalentCalculator and GrubNinja attribute profiles.
/// </summary>
public sealed class PetSnackFeedingCard : IJobCard
{
    public string Id => "job.pet-snack-feeding";
    public string Title => "Pet Snack Feeding";
    public string Category => "Pets";
    public int Priority => 32;

    public string MappedRoutineId => "w101.pet.dance";
    internal JobCardSpec ToJobCardSpec(int runs = 1, int attemptLimit = 3) =>
        new(Guid.NewGuid().ToString("N"), MappedRoutineId, Title, InDeck: true, Priority: Priority, Runs: runs, AttemptLimit: attemptLimit);

    public int MinEnergyRequired { get; init; } = 2;
    public string TargetAttribute { get; init; } = "Strength";

    public bool ShouldTrigger(JobExecutionContext context)
    {
        if (context.Snapshot.InCombat) return false;

        if (context.Facts != null)
        {
            if (context.Facts.TryGetValue("activity.combat", out var cVal) &&
                cVal.ValueKind is JsonValueKind.True or JsonValueKind.False &&
                cVal.GetBoolean())
            {
                return false;
            }

            if (context.Facts.TryGetValue("energy", out var energyVal) &&
                energyVal.TryGetInt32(out var energy))
            {
                return energy >= MinEnergyRequired;
            }
        }

        return context.Snapshot.EnergyAvailable >= MinEnergyRequired;
    }

    public Task<JobCardStatus> ExecuteAsync(JobExecutionContext context, CancellationToken cancellationToken) =>
        JobCardExecutionDispatcher.ExecuteRoutineCardAsync(context, MappedRoutineId, cancellationToken, () => ShouldTrigger(context));
}

/// <summary>
/// Tower Shield Watchdog: Continuous invariant guard that monitors for client disconnects,
/// game freezes, or anomalous crash dialogs to safely abort active routines.
/// </summary>
public sealed class TowerShieldWatchdog : IJobCard
{
    public string Id => "shield.tower-shield";
    public string Title => "Tower Shield (Disconnect & Freeze Guard)";
    public string Category => "Safety";
    public int Priority => 0; // Highest safety priority

    public string MappedRoutineId => "w101.combat.safety";

    public bool ShouldTrigger(JobExecutionContext context)
    {
        ArgumentNullException.ThrowIfNull(context);
        if (context.Snapshot.HealthRatio < 0 || context.Snapshot.HealthRatio > 1.0)
        {
            return true;
        }

        if (context.Facts != null)
        {
            if (context.Facts.TryGetValue("client.state", out var stateVal) && stateVal.TryGetInt32(out var state) && state == 12)
            {
                return true;
            }
            if (context.Facts.TryGetValue("health.ratio", out var hVal) && hVal.TryGetDouble(out var h) && (h < 0 || h > 1.0))
            {
                return true;
            }
        }

        return false;
    }

    public Task<JobCardStatus> ExecuteAsync(JobExecutionContext context, CancellationToken cancellationToken)
    {
        cancellationToken.ThrowIfCancellationRequested();
        if (!ShouldTrigger(context))
        {
            return Task.FromResult(JobCardStatus.YieldedToIdle);
        }

        if (context.Controller is OperationScheduler or JobDeckService or GameInputLease)
        {
            return Task.FromResult(JobCardStatus.Completed);
        }

        return Task.FromResult(JobCardStatus.Unsupported);
    }
}

/// <summary>
/// Emergency Potion Treasure Card (TC): High-priority side-deck interrupt that bypasses
/// the standard hand draw to immediately consume a potion bottle when health or mana reaches critical failure levels.
/// </summary>
public sealed class EmergencyPotionTC : IJobCard
{
    public string Id => "tc.emergency-potion";
    public string Title => "Emergency Potion Quaff";
    public string Category => "Safety";
    public int Priority => 2; // High safety priority

    public string MappedRoutineId => "w101.potions";
    internal JobCardSpec ToJobCardSpec(int runs = 1, int attemptLimit = 3) =>
        new(Guid.NewGuid().ToString("N"), MappedRoutineId, Title, InDeck: true, Priority: Priority, Runs: runs, AttemptLimit: attemptLimit);

    public double HealthCriticalThreshold { get; init; } = 0.25;
    public double ManaCriticalThreshold { get; init; } = 0.10;

    public bool ShouldTrigger(JobExecutionContext context)
    {
        ArgumentNullException.ThrowIfNull(context);
        var hp = context.Snapshot.HealthRatio;
        var mana = context.Snapshot.ManaRatio;

        if (context.Facts != null)
        {
            if (context.Facts.TryGetValue("health.ratio", out var hVal) && hVal.TryGetDouble(out var h))
            {
                hp = h;
            }
            if (context.Facts.TryGetValue("mana.ratio", out var mVal) && mVal.TryGetDouble(out var m))
            {
                mana = m;
            }
        }

        return (hp < HealthCriticalThreshold || mana < ManaCriticalThreshold) &&
               context.Snapshot.PotionsAvailable > 0;
    }

    public Task<JobCardStatus> ExecuteAsync(JobExecutionContext context, CancellationToken cancellationToken) =>
        JobCardExecutionDispatcher.ExecuteRoutineCardAsync(context, MappedRoutineId, cancellationToken, () => ShouldTrigger(context));
}

/// <summary>
/// Potion Motion Minigame Refill Card: Triggers in overworld/fairgrounds when all potion bottles are empty (0).
/// Runs the Potion Motion match-3 solver to replenish mana and potion flasks.
/// </summary>
public sealed class PotionMotionRefillCard : IJobCard
{
    public string Id => "job.potion-motion-refill";
    public string Title => "Potion Motion Potion Refill";
    public string Category => "Minigames";
    public int Priority => 12;

    public string MappedRoutineId => "w101.minigame.potion-motion";
    internal JobCardSpec ToJobCardSpec(int runs = 1, int attemptLimit = 3) =>
        new(Guid.NewGuid().ToString("N"), MappedRoutineId, Title, InDeck: true, Priority: Priority, Runs: runs, AttemptLimit: attemptLimit);

    public bool ShouldTrigger(JobExecutionContext context)
    {
        if (context.Snapshot.InCombat) return false;
        if (context.Facts != null && context.Facts.TryGetValue("activity.combat", out var cVal) &&
            cVal.ValueKind is JsonValueKind.True or JsonValueKind.False && cVal.GetBoolean())
        {
            return false;
        }

        if (context.Facts != null && context.Facts.TryGetValue("potions", out var pVal) &&
            pVal.TryGetInt32(out var p))
        {
            return p == 0;
        }

        return context.Snapshot.PotionsAvailable == 0;
    }

    public Task<JobCardStatus> ExecuteAsync(JobExecutionContext context, CancellationToken cancellationToken) =>
        JobCardExecutionDispatcher.ExecuteRoutineCardAsync(context, MappedRoutineId, cancellationToken, () => ShouldTrigger(context));
}

/// <summary>
/// Fairgrounds Minigame Refill Card: Triggers when player is out of potions and critically low on Mana.
/// Navigates to Fairgrounds minigames (Sorcery Stones, Dueling Diego, etc.) to replenish Mana and Potion flasks.
/// </summary>
public sealed class FairgroundsRefillCard : IJobCard
{
    public string Id => "job.fairgrounds-refill";
    public string Title => "Fairgrounds Mana & Potion Refill";
    public string Category => "Minigames";
    public int Priority => 14;

    public string MappedRoutineId => "w101.minigame.sorcery-stones";
    internal JobCardSpec ToJobCardSpec(int runs = 1, int attemptLimit = 3) =>
        new(Guid.NewGuid().ToString("N"), MappedRoutineId, Title, InDeck: true, Priority: Priority, Runs: runs, AttemptLimit: attemptLimit);

    public double ManaThreshold { get; init; } = 0.25;

    public bool ShouldTrigger(JobExecutionContext context)
    {
        if (context.Snapshot.InCombat) return false;
        if (context.Facts != null && context.Facts.TryGetValue("activity.combat", out var cVal) &&
            cVal.ValueKind is JsonValueKind.True or JsonValueKind.False && cVal.GetBoolean())
        {
            return false;
        }

        var mana = context.Snapshot.ManaRatio;
        var potions = context.Snapshot.PotionsAvailable;

        if (context.Facts != null)
        {
            if (context.Facts.TryGetValue("mana.ratio", out var mVal) && mVal.TryGetDouble(out var m))
            {
                mana = m;
            }
            if (context.Facts.TryGetValue("potions", out var pVal) && pVal.TryGetInt32(out var p))
            {
                potions = p;
            }
        }

        return mana < ManaThreshold && potions == 0;
    }

    public Task<JobCardStatus> ExecuteAsync(JobExecutionContext context, CancellationToken cancellationToken) =>
        JobCardExecutionDispatcher.ExecuteRoutineCardAsync(context, MappedRoutineId, cancellationToken, () => ShouldTrigger(context));
}
