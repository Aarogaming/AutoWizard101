using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101InteractOnceTests
{
    private const string Title = "Mutation Chamber B";
    private const long Now = 200 * TimeSpan.TicksPerSecond;
    private const string Run = "test-visit";
    private static readonly WizwalkerTarget Target = new(7, 11, 13, "WizardGraphicalClient", "test-image", new('a', 64));
    private static readonly string[] Options = ["--workspace", ".", "--window", "7", "--process-id", "11",
        "--started-utc-ticks", "13", "--enable-client-observation", "--enable-ui-tree", "--output", "new-report.json"];

    private static W101UiTreeResult Reading() => new(1, Run, W101UiTreeOperation.Version, WizwalkerOperation.SourceSha256,
        Target, "observed", "test", false, new() { ["interactionPrompt"] = true, ["menu"] = false, ["dialogue"] = false },
        Now, Now, 20, true, true, 2, 2, 0, new() { ["interactionPrompt"] = true },
        InteractionTitle: Title, StableInteractionTitle: Title);

    [Fact]
    public void ParserRequiresExactPromptAndSeparateActionOptIn()
    {
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(["--cli", "interact-once", .. Options, "--enable-module-actions"], "."));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(["--cli", "interact-once", .. Options, "--prompt", Title], "."));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(["--cli", "ui-tree-watch", .. Options, "--prompt", Title], "."));
        var parsed = MaelstromCli.Parse(["--cli", "interact-once", .. Options, "--prompt", Title, "--enable-module-actions"], ".");
        Assert.Equal(Title, parsed.PromptTitle);
        Assert.True(parsed.ModuleActions);
    }

    [Fact]
    public void PromptRequiresFreshStableEvidenceFromSameOwner()
    {
        var read = Reading();
        Assert.True(W101InteractOnce.PromptMatches(Target, Run, read, Title, Now));
        Assert.False(W101InteractOnce.PromptMatches(Target, Run, read, "Mutation Chamber A", Now));
        Assert.False(W101InteractOnce.PromptMatches(Target, "other", read, Title, Now));
        Assert.False(W101InteractOnce.PromptMatches(Target, Run, read, Title, Now + 3 * TimeSpan.TicksPerSecond));
        Assert.False(W101InteractOnce.PromptMatches(Target, Run, read with { HookRestored = false }, Title, Now));
        Assert.False(W101InteractOnce.PromptMatches(Target, Run, read with { TreeSamples = 1 }, Title, Now));
    }

    [Fact]
    public void MissingOrUnchangedPromptCannotProveEffect()
    {
        var read = Reading();
        Assert.False(W101InteractOnce.EffectObserved(read, Title));
        Assert.False(W101InteractOnce.EffectObserved(read with { States = [], StableStates = [], StableInteractionTitle = null }, Title));
        Assert.True(W101InteractOnce.EffectObserved(read with { Loading = true }, Title));
        Assert.True(W101InteractOnce.EffectObserved(read with
        {
            States = new() { ["interactionPrompt"] = false },
            StableStates = new() { ["interactionPrompt"] = false },
            StableInteractionTitle = null
        }, Title));
    }
}
