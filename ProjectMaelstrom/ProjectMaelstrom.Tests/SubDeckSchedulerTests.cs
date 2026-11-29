using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class SubDeckSchedulerTests
{
    private static string TempDir()
    {
        string dir = Path.Combine(Path.GetTempPath(), "maelstrom-subdeck-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(dir);
        return dir;
    }

    private static Dictionary<string, SubDeckDefinition> BuildApproachCatalog() => new(StringComparer.Ordinal)
    {
        ["deck.approach"] = new("deck.approach", "Approach Target",
        [
            new("e1", "Face", LeafActionId: "nav.face", CostUnits: 1),
            new("e2", "MoveForward", LeafActionId: "nav.move_forward", CostUnits: 3),
            new("e3", "VerifyArrival", LeafActionId: "nav.verify_arrival", CostUnits: 1),
        ]),
        ["deck.deliver-twice"] = new("deck.deliver-twice", "Deliver Twice",
        [
            new("p1", "Approach #1", SubDeckId: "deck.approach", CostUnits: 0),
            new("p2", "Approach #2", SubDeckId: "deck.approach", CostUnits: 0),
        ]),
        ["deck.deliver-wrapped"] = new("deck.deliver-wrapped", "Deliver Item (Wrapped)",
        [
            new("p1", "Approach", SubDeckId: "deck.approach", CostUnits: 0),
            new("p2", "Interact", LeafActionId: "act.interact", CostUnits: 2),
        ]),
        ["deck.deliver-flat"] = new("deck.deliver-flat", "Deliver Item (Flat)",
        [
            new("f1", "Face", LeafActionId: "nav.face", CostUnits: 1),
            new("f2", "MoveForward", LeafActionId: "nav.move_forward", CostUnits: 3),
            new("f3", "VerifyArrival", LeafActionId: "nav.verify_arrival", CostUnits: 1),
            new("f4", "Interact", LeafActionId: "act.interact", CostUnits: 2),
        ]),
    };

    [Fact]
    public async Task SameChildCalledTwice_PausesInsideChild2_ResumesThere_AndAdvancesParentOncePerChild()
    {
        string dir = TempDir();
        try
        {
            string checkpointPath = Path.Combine(dir, "checkpoint.json");
            var catalog = BuildApproachCatalog();
            var executed = new List<string>();

            await using var scheduler = new OperationScheduler(dir);

            // Run 1: Executes child #1 completely (3 leaves, parentAdvances = 1), enters child #2,
            // executes Face (4th leaf), then pauses cleanly before MoveForward.
            var run1 = SubDeckOperation.Prepare(
                "deck.deliver-twice",
                catalog,
                (entry, _, _) =>
                {
                    executed.Add(entry.LeafActionId!);
                    return Task.FromResult(entry.CostUnits);
                },
                checkpointPath,
                shouldPause: cp => cp.ParentAdvances == 1 && cp.LeafReceipts.Count == 4,
                injectDuplicateReceipts: [2]); // invocation 2 = child #1; duplicate receipt must be rejected

            var receipt1 = await scheduler.Submit(run1.Request, run1.Execute).Completion;
            Assert.Equal(OperationState.Interrupted, receipt1.State);

            var midCheckpoint = SubDeckOperation.LoadOrCreateCheckpoint(checkpointPath, "deck.deliver-twice");
            Assert.Equal(1, midCheckpoint.ParentAdvances);
            Assert.Equal(4, midCheckpoint.LeafReceipts.Count);
            Assert.Equal(2, midCheckpoint.Frames.Count);
            Assert.Equal("deck.approach", midCheckpoint.Frames[^1].DeckId);
            Assert.Equal(1, midCheckpoint.Frames[^1].EntryIndex); // resumes directly at MoveForward

            // Duplicate receipt from child #1 is rejected idempotently.
            Assert.False(SubDeckOperation.TryCreditChildReceipt(midCheckpoint, 2));

            // Run 2: Resumes from checkpoint inside child #2, completes MoveForward + VerifyArrival,
            // and advances parent exactly once more (total parentAdvances = 2).
            var run2 = SubDeckOperation.Prepare(
                "deck.deliver-twice",
                catalog,
                (entry, _, _) =>
                {
                    executed.Add(entry.LeafActionId!);
                    return Task.FromResult(entry.CostUnits);
                },
                checkpointPath);

            var receipt2 = await scheduler.Submit(run2.Request, run2.Execute).Completion;
            Assert.Equal(OperationState.Completed, receipt2.State);
            Assert.Contains("dupRejected=1", receipt2.Message);

            var finalCp = SubDeckOperation.LoadOrCreateCheckpoint(checkpointPath, "deck.deliver-twice");
            Assert.True(finalCp.Completed);
            Assert.Equal(2, finalCp.ParentAdvances);
            Assert.Equal(10, finalCp.TotalCostUnits);
            Assert.Equal(
                ["nav.face", "nav.move_forward", "nav.verify_arrival", "nav.face", "nav.move_forward", "nav.verify_arrival"],
                executed);
        }
        finally
        {
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
        }
    }

    [Fact]
    public async Task CancellationInsideChild2_StopsCleanlyWithoutAdvancingParent()
    {
        string dir = TempDir();
        try
        {
            string checkpointPath = Path.Combine(dir, "cancel-checkpoint.json");
            var catalog = BuildApproachCatalog();
            var enteredChild2Leaf2 = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            int leafCount = 0;

            await using var scheduler = new OperationScheduler(dir);
            OperationTicket? ticket = null;

            var job = SubDeckOperation.Prepare(
                "deck.deliver-twice",
                catalog,
                async (entry, _, ct) =>
                {
                    leafCount++;
                    if (leafCount == 5) // inside child #2, leaf #2
                    {
                        enteredChild2Leaf2.TrySetResult();
                        await Task.Delay(5000, ct);
                    }
                    return entry.CostUnits;
                },
                checkpointPath);

            ticket = scheduler.Submit(job.Request, job.Execute);
            await enteredChild2Leaf2.Task.WaitAsync(TimeSpan.FromSeconds(5));
            ticket.Cancel();
            var receipt = await ticket.Completion;

            Assert.Equal(OperationState.Cancelled, receipt.State);
            var cp = SubDeckOperation.LoadOrCreateCheckpoint(checkpointPath, "deck.deliver-twice");
            Assert.False(cp.Completed);
            Assert.Equal(1, cp.ParentAdvances); // only child #1 completed; child #2 did not advance parent
            Assert.Equal(4, cp.LeafReceipts.Count);
        }
        finally
        {
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
        }
    }

    [Fact]
    public async Task MissingChildAndCyclicGraph_FailClosed()
    {
        string dir = TempDir();
        try
        {
            await using var scheduler = new OperationScheduler(dir);

            var missingCatalog = new Dictionary<string, SubDeckDefinition>
            {
                ["deck.root"] = new("deck.root", "Root", [new("m1", "Missing", SubDeckId: "deck.does-not-exist")]),
            };
            var missingJob = SubDeckOperation.Prepare(
                "deck.root", missingCatalog, (e, _, _) => Task.FromResult(e.CostUnits), Path.Combine(dir, "m.json"));
            var missingReceipt = await scheduler.Submit(missingJob.Request, missingJob.Execute).Completion;
            Assert.Equal(OperationState.Failed, missingReceipt.State);
            Assert.Contains("Missing SubDeck", missingReceipt.Message);

            var cyclicCatalog = new Dictionary<string, SubDeckDefinition>
            {
                ["deck.a"] = new("deck.a", "A", [new("ab", "Call B", SubDeckId: "deck.b")]),
                ["deck.b"] = new("deck.b", "B", [new("ba", "Call A", SubDeckId: "deck.a")]),
            };
            var cyclicJob = SubDeckOperation.Prepare(
                "deck.a", cyclicCatalog, (e, _, _) => Task.FromResult(e.CostUnits), Path.Combine(dir, "c.json"));
            var cyclicReceipt = await scheduler.Submit(cyclicJob.Request, cyclicJob.Execute).Completion;
            Assert.Equal(OperationState.Failed, cyclicReceipt.State);
            Assert.Contains("Cyclic SubDeck", cyclicReceipt.Message);
        }
        finally
        {
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
        }
    }

    [Fact]
    public async Task WrappedStackMatchesUnwrappedLeafActionsAndSingleCountedCost()
    {
        string dir = TempDir();
        try
        {
            var catalog = BuildApproachCatalog();
            await using var scheduler = new OperationScheduler(dir);

            string wrappedCpPath = Path.Combine(dir, "wrapped.json");
            var wrappedJob = SubDeckOperation.Prepare(
                "deck.deliver-wrapped", catalog, (e, _, _) => Task.FromResult(e.CostUnits), wrappedCpPath);
            var wrappedReceipt = await scheduler.Submit(wrappedJob.Request, wrappedJob.Execute).Completion;
            Assert.Equal(OperationState.Completed, wrappedReceipt.State);

            string flatCpPath = Path.Combine(dir, "flat.json");
            var flatJob = SubDeckOperation.Prepare(
                "deck.deliver-flat", catalog, (e, _, _) => Task.FromResult(e.CostUnits), flatCpPath);
            var flatReceipt = await scheduler.Submit(flatJob.Request, flatJob.Execute).Completion;
            Assert.Equal(OperationState.Completed, flatReceipt.State);

            var wrappedCp = SubDeckOperation.LoadOrCreateCheckpoint(wrappedCpPath, "deck.deliver-wrapped");
            var flatCp = SubDeckOperation.LoadOrCreateCheckpoint(flatCpPath, "deck.deliver-flat");

            Assert.Equal(
                flatCp.LeafReceipts.Select(r => r.LeafActionId).ToArray(),
                wrappedCp.LeafReceipts.Select(r => r.LeafActionId).ToArray());
            Assert.Equal(flatCp.TotalCostUnits, wrappedCp.TotalCostUnits);
            Assert.Equal(7, wrappedCp.TotalCostUnits);
        }
        finally
        {
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
        }
    }

    [Fact]
    public async Task InterruptedInFlightConsumableLeaf_ReconcilesOnRestartWithoutDoubleClick_AndRejectsRevisionDrift()
    {
        string dir = TempDir();
        try
        {
            string checkpointPath = Path.Combine(dir, "potion-checkpoint.json");
            var catalog = new Dictionary<string, SubDeckDefinition>(StringComparer.Ordinal)
            {
                ["deck.potion-use"] = new("deck.potion-use", "Drink Potion",
                [
                    new("c1", "ClickPotion", LeafActionId: "belt.drink_potion", CostUnits: 1),
                    new("c2", "VerifyVitals", LeafActionId: "hud.verify_vitals", CostUnits: 1),
                ], DeckRevision: "rev-1"),
                ["deck.recovery"] = new("deck.recovery", "Recovery Wrapper",
                [
                    new("r1", "UsePotion", SubDeckId: "deck.potion-use", CostUnits: 0),
                ], DeckRevision: "rev-1"),
            };

            int potionBeltCount = 4;
            int potionClicks = 0;
            int vitalsChecks = 0;

            await using var scheduler = new OperationScheduler(dir);

            // Run 1: Potion is consumed (belt 4 -> 3), then host interrupts BEFORE post-action receipt is saved.
            var run1 = SubDeckOperation.Prepare(
                "deck.recovery",
                catalog,
                (entry, _, _) =>
                {
                    if (entry.LeafActionId == "belt.drink_potion")
                    {
                        potionClicks++;
                        potionBeltCount--;
                        throw new OperationCanceledException("Simulated crash immediately after consumption.");
                    }
                    vitalsChecks++;
                    return Task.FromResult(entry.CostUnits);
                },
                checkpointPath);

            var receipt1 = await scheduler.Submit(run1.Request, run1.Execute).Completion;
            Assert.Equal(OperationState.Cancelled, receipt1.State);
            Assert.Equal(3, potionBeltCount);
            Assert.Equal(1, potionClicks);

            // Save a copy of the interrupted checkpoint for the revision-drift test below.
            string driftCheckpointPath = Path.Combine(dir, "potion-drift-checkpoint.json");
            File.Copy(checkpointPath, driftCheckpointPath);

            // Run 2: Restart with re-observation reconciliation (belt == 3 confirms consumption already landed).
            // Must credit original click once, execute VerifyVitals, and issue ZERO additional potion clicks!
            var run2 = SubDeckOperation.Prepare(
                "deck.recovery",
                catalog,
                (entry, _, _) =>
                {
                    if (entry.LeafActionId == "belt.drink_potion")
                    {
                        potionClicks++;
                        potionBeltCount--;
                    }
                    else
                    {
                        vitalsChecks++;
                    }
                    return Task.FromResult(entry.CostUnits);
                },
                checkpointPath,
                reconcileInFlight: (attempt, _, _) =>
                    Task.FromResult(attempt.LeafActionId == "belt.drink_potion" && potionBeltCount == 3));

            var receipt2 = await scheduler.Submit(run2.Request, run2.Execute).Completion;
            Assert.Equal(OperationState.Completed, receipt2.State);
            Assert.Contains("reconciled=1", receipt2.Message);
            Assert.Equal(1, potionClicks); // zero additional clicks!
            Assert.Equal(3, potionBeltCount);
            Assert.Equal(1, vitalsChecks);

            // Run 3: Mutate deck revision on catalog and attempt to resume stale checkpoint -> must fail closed with 0 clicks!
            var changedCatalog = new Dictionary<string, SubDeckDefinition>(catalog, StringComparer.Ordinal)
            {
                ["deck.potion-use"] = catalog["deck.potion-use"] with { DeckRevision = "rev-2" },
            };
            var run3 = SubDeckOperation.Prepare(
                "deck.recovery",
                changedCatalog,
                (_, _, _) =>
                {
                    potionClicks++;
                    return Task.FromResult(1);
                },
                driftCheckpointPath,
                reconcileInFlight: (_, _, _) => Task.FromResult(true));

            var receipt3 = await scheduler.Submit(run3.Request, run3.Execute).Completion;
            Assert.Equal(OperationState.Failed, receipt3.State);
            Assert.Contains("revision mismatch", receipt3.Message);
            Assert.Equal(1, potionClicks); // still zero additional clicks!
        }
        finally
        {
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
        }
    }
}
