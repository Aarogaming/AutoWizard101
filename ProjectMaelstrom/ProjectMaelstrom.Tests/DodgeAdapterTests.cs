using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>G9 offline slice: Dodge adapter seams resolve and observe through injected
/// trusted bindings only. No client attach, hook, capture, input lease or live action here.</summary>
public class DodgeAdapterTests
{
    private const string Digest = "abc123def456abc123def456abc123def456abc123def456abc123def456abc1";

    private static GameWindow Window(string process = "Godot", string title = "Dodge the Creeps")
        => new(4242, 777, 639312185970514328, process, title);

    private static GameTargetIdentity Target()
        => new(4242, 777, 639312185970514328, "Godot", "Dodge the Creeps", Digest);

    private static OperationContext Ctx() => new(
        new OperationRequest("t", "t", "v1", 5, true, "x", new Dictionary<string, string>()),
        Path.Combine(Path.GetTempPath(), "dodge-adapter-test"), null);

    private static DodgeAdapterRuntime Runtime(bool current = true, List<string>? pulses = null)
        => new(
            window => GameWorkspaceCatalog.IsDodgeWindow(window),
            _ => current,
            _ => "DodgeGame.exe",
            _ => Digest,
            (_, _) => Task.FromResult<IReadOnlyDictionary<string, string>>(
                new Dictionary<string, string> { ["survival"] = "candidate" }),
            (key, ms) => pulses?.Add($"{key}:{ms}"),
            Target());

    [Fact]
    public void Identity_RejectsNonDodgeWindow()
    {
        var provider = new DodgeIdentityProvider(Runtime());
        Assert.Throws<InvalidOperationException>(() => provider.Resolve(new GameWindow(
            1, 2, 3, "WizardGraphicalClient", "Wizard101")));
        Assert.Throws<InvalidOperationException>(() => provider.Resolve(Window(process: "explorer")));
    }

    [Fact]
    public void Identity_ResolvesDodgeWindowAndFailsClosedOnBadDigest()
    {
        var provider = new DodgeIdentityProvider(Runtime());
        var identity = provider.Resolve(Window());
        Assert.Equal(777, identity.ProcessId);
        Assert.Equal(Digest, identity.ImageSha256);
        Assert.True(provider.IsCurrent(identity));
        Assert.False(provider.IsCurrent(new GameTargetIdentity(1, 2, 3, "WizardGraphicalClient", "w", Digest)));
        Assert.Throws<InvalidDataException>(() => new DodgeIdentityProvider(Runtime() with { ImageDigest = _ => "bad" })
            .Resolve(Window()));
    }

    [Fact]
    public async Task Perception_RejectsStaleTargetAndOtherwiseReadsCandidateFacts()
    {
        var stale = new DodgePerceptionProvider(Runtime(current: false), Target());
        await Assert.ThrowsAsync<InvalidOperationException>(() => stale.ReadAsync(Ctx(), default));

        var current = new DodgePerceptionProvider(Runtime(), Target());
        var result = await current.ReadAsync(Ctx(), default);
        Assert.Equal("godot-dodge.saved-observation", result.Source);
        Assert.Equal("candidate", result.Facts["survival"]);
    }

    [Fact]
    public async Task Action_RejectsDispatchWithoutLease_AndBinderSeesIt()
    {
        var pulses = new List<string>();
        var provider = new DodgeActionProvider(Runtime(pulses: pulses), Target());
        Assert.False(provider.CanDispatch);
        var receipt = await provider.DispatchKeyAsync(Ctx(), "W", 50, default);
        Assert.False(receipt.Sent);
        Assert.Empty(pulses);

        var binder = new W101PackActionBinder(provider);
        var bound = binder.Bind([("walk", "W", 50)]);
        var boundReceipt = await binder.DispatchAsync(bound[0], Ctx(), default);
        Assert.False(boundReceipt.Sent);
        Assert.Empty(pulses);
    }

    [Fact]
    public void Adapter_ComposesAllFourSeams()
    {
        var adapter = new DodgeAdapter(Runtime());
        Assert.IsType<DodgeIdentityProvider>(adapter.Identity);
        Assert.IsType<DodgeKnowledgeProvider>(adapter.Knowledge);
        Assert.IsType<DodgePerceptionProvider>(adapter.Perception);
        Assert.IsType<DodgeActionProvider>(adapter.Actions);
    }
}
