using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Trace correlation: one trace across spans, strict ID qualification, no authority.</summary>
public class TraceContextTests
{
    [Fact]
    public void Root_QualifiesAndChildInheritsTrace()
    {
        var root = TraceContext.Root("job-1", "host", 1000);
        Assert.True(TraceContext.IsTraceId(root.TraceId));
        Assert.True(TraceContext.IsSpanId(root.SpanId));
        Assert.Null(root.ParentSpanId);
        var child = root.Child("platform", 1100);
        Assert.Equal(root.TraceId, child.TraceId);
        Assert.Equal(root.SpanId, child.ParentSpanId);
        Assert.NotEqual(root.SpanId, child.SpanId);
        Assert.Equal("job-1", child.OperationId);
        Assert.Equal("platform", child.Source);
    }

    [Fact]
    public void GrandchildKeepsSameTraceId()
    {
        var grandchild = TraceContext.Root("job", "host", 1).Child("decision", 2).Child("dispatch", 3);
        Assert.True(TraceContext.IsTraceId(grandchild.TraceId));
        Assert.True(TraceContext.IsSpanId(grandchild.ParentSpanId));
    }

    [Fact]
    public void InvalidInputsAndCorruptedParentFailClosed()
    {
        Assert.Throws<InvalidDataException>(() => TraceContext.Root("", "host", 1));
        Assert.Throws<InvalidDataException>(() => TraceContext.Root("job", "host", 0));
        Assert.Throws<InvalidDataException>(() => TraceContext.Root("job", "host", 1).Child("", 2));
        var corrupted = TraceContext.Root("job", "host", 1) with { TraceId = "short" };
        Assert.Throws<InvalidDataException>(() => corrupted.Child("x", 2));
        Assert.False(TraceContext.IsSpanId("UPPERCASEABCDEF12"));
    }
}
