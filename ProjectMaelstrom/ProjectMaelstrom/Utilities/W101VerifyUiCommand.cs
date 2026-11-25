namespace ProjectMaelstrom.Utilities;

/// <summary>Outcome of actually asking the live UI-tree read whether it still works.</summary>
internal sealed record UiVerificationResult(bool Usable, int FactCount, string? RejectedReason, string Message);

/// <summary>
/// The outbound half of "--verify-ui": actually run the live read through the existing
/// <see cref="IGamePerceptionProvider"/> seam (the same one the real scheduler uses) and
/// report whether it came back with usable candidate facts or a structured rejection. The
/// offline profile-table self-check (w101_ui_profile_self_check.py) only validates that our
/// own configuration is internally consistent; this is what actually asks the live client.
/// </summary>
internal static class W101VerifyUiCommand
{
    internal static async Task<UiVerificationResult> RunOutboundAsync(
        IGamePerceptionProvider perception, OperationContext context, CancellationToken cancellation = default)
    {
        GamePerceptionResult result;
        try
        {
            result = await perception.ReadAsync(context, cancellation).ConfigureAwait(false);
        }
        catch (InvalidOperationException error)
        {
            return new UiVerificationResult(false, 0, null, "Live UI read failed: " + error.Message);
        }
        if (result.RejectedReason is { } reason)
            return new UiVerificationResult(false, result.Facts.Count, reason,
                $"The live UI-tree read reported '{reason}'; the reviewed hook/profile did not " +
                "produce usable facts.");
        return new UiVerificationResult(true, result.Facts.Count, null,
            $"Live UI-tree read succeeded with {result.Facts.Count} candidate fact(s).");
    }
}
