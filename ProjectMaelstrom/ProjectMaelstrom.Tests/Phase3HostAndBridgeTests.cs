using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public sealed class Phase3HostAndBridgeTests
{
    [Fact]
    public void RustBridge_CreateLive_IsQuarantinedByDefault()
    {
        var ex = Assert.Throws<InvalidOperationException>(() =>
            MaelstromRustBridge.CreateLive("WizardGraphicalClient", safeMode: true));
        Assert.Contains("quarantined", ex.Message, StringComparison.OrdinalIgnoreCase);
    }

    [Fact]
    public void ActionContract_TranslatesSnakeCaseRustProposalAndRejectsMalformedPayloads()
    {
        string rustJson = """
        {
          "schema_version": 1,
          "proposal_id": "prop-123",
          "action_id": "combat.cast",
          "target_subject_id": "enemy-1",
          "confidence": 0.94,
          "requires_outcome_binding": true,
          "expected_scenes": ["Animation", "Victory"],
          "rationale": "Lethal strike"
        }
        """;

        var proposal = MaelstromActionContract.ParseDecisionJson(rustJson);
        Assert.Equal("prop-123", proposal.ProposalId);
        Assert.Equal("combat.cast", proposal.ActionId);
        Assert.Equal("enemy-1", proposal.TargetSubjectId);
        Assert.Equal(0.94, proposal.Confidence, 3);
        Assert.True(proposal.RequiresOutcomeBinding);
        Assert.Equal(["Animation", "Victory"], proposal.ExpectedScenes);

        Assert.Throws<InvalidDataException>(() =>
            MaelstromActionContract.ParseDecisionJson("""{"schema_version": 1, "action_id": "missing-pid"}"""));
        Assert.Throws<InvalidDataException>(() =>
            MaelstromActionContract.ParseDecisionJson("""{"schema_version": 99, "proposal_id": "p", "action_id": "a"}"""));
    }

    [Fact]
    public async Task SchedulerActuationSeam_RunsInsideSchedulerContextAndHonorsCancellation()
    {
        string dir = Path.Combine(Path.GetTempPath(), "maelstrom-phase3-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(dir);
        try
        {
            await using var scheduler = new OperationScheduler(dir);
            var proposal = new MaelstromActuationProposal(
                1, "prop-1", "nav.step", "wp-1", 0.99, true, ["Moved"], "test");

            bool observedSchedulerContext = false;
            var receipt = await SchedulerActuationSeam.SubmitProposalAsync(
                scheduler,
                proposal,
                "generic-target",
                writesGame: false,
                (p, ctx, ct) =>
                {
                    observedSchedulerContext = ctx.Request.Operation == "core.actuate" &&
                                               !string.IsNullOrWhiteSpace(ctx.Directory) &&
                                               !ct.IsCancellationRequested;
                    return Task.FromResult(new OperationOutcome(OperationState.Completed, "dispatched:" + p.ProposalId, []));
                });

            Assert.True(observedSchedulerContext);
            Assert.Equal(OperationState.Completed, receipt.State);
            Assert.Contains("prop-1", receipt.Message);

            // Live writesGame=true acquires a scheduler-owned GameInputLease for core.actuate
            bool sawSchedulerLease = false;
            var liveReceipt = await SchedulerActuationSeam.SubmitProposalAsync(
                scheduler,
                proposal,
                "generic-target",
                writesGame: true,
                (_, ctx, _) =>
                {
                    sawSchedulerLease = ctx.Input is not null &&
                                        ctx.Input.CanDispatch &&
                                        ReferenceEquals(ctx.Input, GameInputLease.Current) &&
                                        ctx.Input.Owner == "core.actuate";
                    return Task.FromResult(new OperationOutcome(OperationState.Completed, "lease-verified", []));
                });
            Assert.True(sawSchedulerLease);
            Assert.Equal(OperationState.Completed, liveReceipt.State);
        }
        finally
        {
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
        }
    }

    [Fact]
    public void JobDeckRoutines_UnconnectedCardsReportUnavailableAccurately()
    {
        var defaults = JobDeckRoutines.Create();
        var prepOnly = defaults.Where(r => !r.Info.Id.StartsWith("review.", StringComparison.Ordinal) &&
                                           !r.Info.Id.StartsWith("module.", StringComparison.Ordinal) &&
                                           !r.Info.Id.StartsWith("w101.goal.", StringComparison.Ordinal) &&
                                           r.Info.Id != "w101.inspect-current-wizard").ToArray();
        Assert.All(prepOnly, r => Assert.False(r.Info.Available));
    }
}
