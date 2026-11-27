namespace ProjectMaelstrom.Utilities;

/// <summary>Correlation context for one routine run. Opaque IDs only: no capability, no target
/// identity and no authority. Spans are explicit children, never guessed from a parent string.</summary>
internal sealed record TraceContext(string TraceId, string SpanId, string? ParentSpanId,
    string OperationId, string Source, long StartedUtcTicks)
{
    internal static bool IsTraceId(string? value)
        => value is not null && value.Length == 32 && value.All(Uri.IsHexDigit) && value == value.ToLowerInvariant();

    internal static bool IsSpanId(string? value)
        => value is not null && value.Length == 16 && value.All(Uri.IsHexDigit) && value == value.ToLowerInvariant();

    internal static TraceContext Root(string operationId, string source, long startedUtcTicks)
    {
        if (string.IsNullOrWhiteSpace(operationId) || string.IsNullOrWhiteSpace(source) || startedUtcTicks <= 0)
            throw new InvalidDataException("A trace root needs an operation, source and host-clock start.");
        return new(Guid.NewGuid().ToString("N"), Guid.NewGuid().ToString("N")[..16],
            null, operationId, source, startedUtcTicks);
    }

    internal TraceContext Child(string childSource, long startedUtcTicks)
    {
        if (string.IsNullOrWhiteSpace(childSource) || startedUtcTicks <= 0)
            throw new InvalidDataException("A child span needs a source and host-clock start.");
        if (!IsTraceId(TraceId) || !IsSpanId(SpanId))
            throw new InvalidDataException("Parent trace identifiers are not qualified.");
        return new(TraceId, Guid.NewGuid().ToString("N")[..16], SpanId,
            OperationId, childSource, startedUtcTicks);
    }
}

/// <summary>Attaches a trace to an operation request; the scheduler journal then carries the
/// same IDs into admission and receipts. No capability or identity is implied.</summary>
internal static class OperationTraceExtensions
{
    internal static OperationRequest AttachTrace(this OperationRequest request, TraceContext trace)
    {
        ArgumentNullException.ThrowIfNull(request);
        ArgumentNullException.ThrowIfNull(trace);
        if (!TraceContext.IsTraceId(trace.TraceId) || !TraceContext.IsSpanId(trace.SpanId) ||
            (trace.ParentSpanId is { } parent && !TraceContext.IsSpanId(parent)))
            throw new InvalidDataException("trace identifiers are not qualified");
        return request with { TraceId = trace.TraceId, SpanId = trace.SpanId, ParentSpanId = trace.ParentSpanId };
    }
}
