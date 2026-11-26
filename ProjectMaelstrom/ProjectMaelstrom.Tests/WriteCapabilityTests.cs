using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Typestate capability tests: unadmitted has no dispatch surface; admission is
/// all-or-nothing. Synthetic core delegate only — no lease, window or game input.</summary>
public class WriteCapabilityTests
{
    private static int _calls;
    private static WriteCapability<Unadmitted> Create()
    {
        _calls = 0;
        return WriteCapability.Create((invocation, _) =>
        {
            _calls++;
            return Task.FromResult(new ActionReceipt(invocation.KeyOrClick, 1, "test", true));
        });
    }

    private static WriteAdmissionEvidence Qualified() => new(true, false, true, true, false, true);
    private static WriteInvocation Invocation() => new("W", 50, "test");

    [Fact]
    public void Unadmitted_HasNoDispatchSurface()
    {
        var capability = Create();
        Assert.Null(typeof(WriteCapability<Unadmitted>).GetMethod("DispatchAsync"));
        Assert.Null(typeof(WriteCapability<Admitted>).GetMethod("DispatchAsync")); // extension, not instance
        Assert.Equal(0, _calls);
    }

    [Theory]
    [InlineData(false, false, true, true, false, true)]  // WritesGame
    [InlineData(true, true, true, true, false, true)]    // DelegatedInput
    [InlineData(true, false, false, true, false, true)]  // LeaseCanDispatch
    [InlineData(true, false, true, false, false, true)]  // SameOwner
    [InlineData(true, false, true, true, true, true)]    // RecoveryRequired
    [InlineData(true, false, true, true, false, false)]  // OwnerVerified
    public void Admission_RejectsAnyMissingFlag(bool writes, bool delegated, bool lease,
        bool sameOwner, bool recovery, bool ownerVerified)
    {
        Assert.Throws<InvalidOperationException>(() => WriteCapability.Admit(Create(),
            new(writes, delegated, lease, sameOwner, recovery, ownerVerified)));
        Assert.Equal(0, _calls);
    }

    [Fact]
    public async Task Admitted_CanReachDispatchExactlyOnce()
    {
        var admitted = WriteCapability.Admit(Create(), Qualified());
        var receipt = await admitted.DispatchAsync(Invocation());
        Assert.True(receipt.Sent);
        Assert.Equal(1, _calls);
    }
}
