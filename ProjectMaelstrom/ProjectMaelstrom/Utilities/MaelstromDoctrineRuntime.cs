namespace ProjectMaelstrom.Utilities;

using System.Text.Json;

/// <summary>One doctrine decision record. Facts observed, decisions taken, never an invented
/// gameplay outcome. All fields are supplied by the owning routine.</summary>
internal sealed record DoctrineRecord(long Sequence, double TimeMs, FrameVerdict Verdict,
    FrameAction Action, RecoveryStep Recovery, RepeatDecision Repeat, string Source,
    string? Reason = null);

/// <summary>Bounded append-only journal for doctrine decisions. No process, window or input;
/// an oversized journal fails closed instead of truncating evidence.</summary>
internal sealed class DoctrineJournal(string directory, int maximumBytes = 1_048_576)
{
    internal string Path { get; } = System.IO.Path.Combine(directory, "doctrine.jsonl");

    internal void Append(DoctrineRecord record)
    {
        if (maximumBytes <= 0) throw new InvalidDataException("Journal budget must be positive.");
        var line = JsonSerializer.Serialize(record) + "\n";
        if (File.Exists(Path) && new FileInfo(Path).Length + line.Length > maximumBytes)
            throw new InvalidDataException("Doctrine journal budget exhausted.");
        Directory.CreateDirectory(directory);
        using var stream = new FileStream(Path, FileMode.Append, FileAccess.Write, FileShare.Read);
        using var writer = new StreamWriter(stream);
        writer.Write(line);
    }

    internal IReadOnlyList<DoctrineRecord> Read()
    {
        if (!File.Exists(Path)) return [];
        var records = new List<DoctrineRecord>();
        foreach (var line in File.ReadLines(Path))
            if (!string.IsNullOrWhiteSpace(line))
                records.Add(JsonSerializer.Deserialize<DoctrineRecord>(line)
                    ?? throw new InvalidDataException("Invalid doctrine record."));
        return records;
    }
}

/// <summary>P3 adoption seam: maps a recovery step to injected trusted host actions. The host
/// supplies the real W101ControlScope calls; this runner never acquires a lease itself.</summary>
internal sealed record DoctrineRecoveryActions(
    Func<bool> Reobserve,
    Func<bool> ResumeWithCountdown,
    Func<bool> FinalizeIdle);

internal sealed record DoctrineRecoveryReceipt(RecoveryStep Step, bool Performed, string Reason);

internal static class DoctrineRecoveryRunner
{
    internal static DoctrineRecoveryReceipt Run(RecoveryStep step, DoctrineRecoveryActions actions)
    {
        ArgumentNullException.ThrowIfNull(actions);
        var (performed, reason) = step switch
        {
            RecoveryStep.Reobserve => (actions.Reobserve(), "fresh-observation-required"),
            RecoveryStep.ResumeWithCountdown => (actions.ResumeWithCountdown(), "visible-countdown-required"),
            RecoveryStep.FinalizeIdle => (actions.FinalizeIdle(), "verified-idle-finalization"),
            _ => (false, "recovery-hold-unchanged"),
        };
        return new(step, performed, reason);
    }
}

/// <summary>P4 adoption seam: bounded repeat loop over injected post-game evidence. Never
/// dispatches input; uncertainty ends the loop through the caller's recovery path.</summary>
internal sealed record DoctrineRepeatEvidence(bool PostGameVerified, bool OwnerCurrent,
    bool TargetCurrent, bool RecoveryHold, int RepeatsUsed, int MaximumRepeats,
    long ElapsedMs, long MaximumMs);

internal static class DoctrineRepeatSession
{
    internal static RepeatDecision Decide(DoctrineRepeatEvidence evidence)
        => RepeatPolicy.Decide(evidence.PostGameVerified, evidence.OwnerCurrent,
            evidence.TargetCurrent, evidence.RecoveryHold, evidence.RepeatsUsed,
            evidence.MaximumRepeats, evidence.ElapsedMs, evidence.MaximumMs);
}
