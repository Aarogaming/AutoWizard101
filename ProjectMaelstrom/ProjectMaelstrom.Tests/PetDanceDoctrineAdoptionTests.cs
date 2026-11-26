using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Doctrine P4 adoption in the real lifecycle planner. The gate is injected; default
/// behavior is unchanged. Synthetic frames only — no input, window or capture.</summary>
public class PetDanceDoctrineAdoptionTests
{
    private static readonly Size Geometry = new(1282, 759);
    private static DoctrineRepeatEvidence Evidence(bool hold = false)
        => new(true, true, true, hold, 1, 3, 100, 1000);

    private static PetDanceLifecycleOptions Options(Func<DoctrineRepeatEvidence, RepeatDecision>? gate)
        => new("window-1", Geometry, "w101-pet-dance", LevelId: "wizard-city",
            ApproachRouteId: "recorded-approach", ApproachRouteQualified: true, RepeatGate: gate);

    private static PetDanceLifecycleObservation Frame(double time, PetDanceScene scene) => new(time,
        "transition-" + time, scene, "window-1", Geometry, "w101-pet-dance",
        Fresh: true, TargetReady: true, ContextVerified: true, SelectedLevelId: "wizard-city",
        OutcomeVerified: true);

    private static void Start(PetDanceLifecycle planner)
    {
        Assert.Equal(PetDanceLifecycleAction.Play, planner.Observe(Frame(1, PetDanceScene.InstructionsReady)).Action);
        Assert.Equal(PetDanceLifecycleAction.TeacherHandoff, planner.Observe(Frame(2, PetDanceScene.Watch)).Action);
    }

    [Fact]
    public void DefaultPlanner_StillProposesNext()
    {
        var planner = new PetDanceLifecycle(Options(null));
        Start(planner);
        Assert.Equal(PetDanceLifecycleAction.Next, planner.Observe(Frame(3, PetDanceScene.GameResult)).Action);
    }

    [Theory]
    [InlineData(RepeatDecision.Finalize)]
    [InlineData(RepeatDecision.Stop)]
    public void DoctrineGate_WithholdsNext(RepeatDecision decision)
    {
        var planner = new PetDanceLifecycle(Options(_ => decision));
        Start(planner);
        var plan = planner.Observe(Frame(3, PetDanceScene.GameResult), Evidence());
        Assert.Equal(PetDanceLifecycleAction.Wait, plan.Action);
        Assert.Contains("doctrine-repeat-withheld", plan.Reason);
        Assert.False(plan.IsProposal);
    }

    [Fact]
    public void RealRepeatPolicy_WithholdsOnRecoveryHold()
    {
        var planner = new PetDanceLifecycle(Options(DoctrineRepeatSession.Decide));
        Start(planner);
        var plan = planner.Observe(Frame(3, PetDanceScene.GameResult), Evidence(hold: true));
        Assert.False(plan.IsProposal);
        Assert.Contains("doctrine-repeat-withheld", plan.Reason);
    }

    [Fact]
    public void RealRepeatPolicy_AllowsWhenEvidenceQualifies()
    {
        var planner = new PetDanceLifecycle(Options(DoctrineRepeatSession.Decide));
        Start(planner);
        Assert.Equal(PetDanceLifecycleAction.Next,
            planner.Observe(Frame(3, PetDanceScene.GameResult), Evidence()).Action);
    }
}
