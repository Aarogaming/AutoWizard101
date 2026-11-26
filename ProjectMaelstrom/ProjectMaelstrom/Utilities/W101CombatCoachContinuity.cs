using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal sealed record W101CoachDisplayStep(string State, string? CardSubjectId = null,
    Rectangle? Arrow = null, long? RecoveryMs = null);

/// <summary>Tracks an advisory display through visual gaps. Advice and pixel bounds
/// must both correspond to the current observation before any arrow is shown.</summary>
internal sealed class W101CombatCoachContinuity
{
    private const int MaximumSampleSkewMs = 150;
    private long _lastSampleMs = -1;
    private long? _hiddenSinceMs;
    private W101CoachHandObservation? _hand;
    private string? _cardId;

    internal W101CoachDisplayStep Advance(long sampleMs, W101CoachBindingReview binding, W101CoachResult? advice)
    {
        if (sampleMs <= _lastSampleMs)
        {
            Forget();
            return new("withheld-out-of-order");
        }
        _lastSampleMs = sampleMs;
        if (binding.Hand is not { Instances.Length: >= 3 and <= 12 } hand || hand.Context.ObservedMs < 0 ||
            Math.Abs(sampleMs - hand.Context.ObservedMs) > MaximumSampleSkewMs)
        {
            Forget();
            return new("withheld-unverified-hand");
        }

        var changed = _hand is { } previous && !SameHand(previous, hand);
        if (changed) Forget();
        _hand = hand;

        if (binding is not { State: "bound", Frame: { } frame } || frame.Context != hand.Context ||
            Math.Abs(sampleMs - frame.NowMs) > MaximumSampleSkewMs || advice is not { Suggestion: { } suggestion } ||
            !hand.Instances.Any(instance => instance.Enabled && instance.SubjectId == suggestion.CardSubjectId) ||
            W101CombatShimmer.Resolve(advice, frame) is not { } card ||
            W101CombatShimmer.ArrowBounds(card, new(frame.ClientWidth, frame.ClientHeight)) is not { IsEmpty: false } arrow)
        {
            if (_cardId is not null) _hiddenSinceMs ??= sampleMs;
            return new(changed ? "withheld-hand-changed" : "withheld-awaiting-fresh-advice");
        }

        var same = _cardId == suggestion.CardSubjectId;
        var gap = same ? _hiddenSinceMs : null;
        _hiddenSinceMs = null;
        _cardId = suggestion.CardSubjectId;
        return gap is { } started
            ? new("recovered", _cardId, arrow, sampleMs - started)
            : new(same ? "visible" : "new-advice", _cardId, arrow);
    }

    private static bool SameHand(W101CoachHandObservation previous, W101CoachHandObservation current) =>
        previous.Context.WizardId == current.Context.WizardId && previous.Context.EncounterId == current.Context.EncounterId &&
        previous.Context.Round == current.Context.Round && previous.Instances.SequenceEqual(current.Instances);

    private void Forget()
    {
        _hand = null;
        _cardId = null;
        _hiddenSinceMs = null;
    }

    private static readonly JsonSerializerOptions Json = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        RespectRequiredConstructorParameters = true,
        WriteIndented = true
    };

    private sealed record Sample(long SampleMs, string Binding, string? Advice = null);

    internal static void Replay(string manifest, string output)
    {
        var samples = Read<Sample[]>(manifest);
        if (samples.Length is < 1 or > 256) throw new InvalidDataException("Choose 1–256 saved observations.");
        var directory = Path.GetDirectoryName(Path.GetFullPath(manifest))!;
        var continuity = new W101CombatCoachContinuity();
        var results = samples.Select(sample =>
        {
            var binding = Read<W101CoachBindingReview>(Path.GetFullPath(sample.Binding, directory));
            var advice = sample.Advice is { } file ? Read<W101CoachResult>(Path.GetFullPath(file, directory)) : null;
            return new { sample.SampleMs, sample.Binding, sample.Advice, BindState = binding.State,
                Step = continuity.Advance(sample.SampleMs, binding, advice) };
        }).ToArray();
        using var receipt = new FileStream(output, FileMode.CreateNew, FileAccess.Write, FileShare.None);
        JsonSerializer.Serialize(receipt, new { SchemaVersion = 1, Results = results, InputsSent = 0 }, Json);
    }

    private static T Read<T>(string path) => JsonSerializer.Deserialize<T>(GameExperiments.BoundedBytes(path, 128 * 1024), Json)
        ?? throw new InvalidDataException("Missing saved coach replay data.");
}
