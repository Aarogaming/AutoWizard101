using System.ComponentModel;
using System.Diagnostics;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>Runs the bundled offline reviewer on a single paired observation. Only the existing
/// native turn runner holds the lease and verifies targets and outcomes.</summary>
internal static class W101BattlePrediction
{
    internal static async Task<JsonElement?> ReadAsync(string reviewer, string path, CancellationToken token)
    {
        var start = new ProcessStartInfo(reviewer) { CreateNoWindow = true, UseShellExecute = false, RedirectStandardOutput = true };
        start.ArgumentList.Add("--predict-hand");
        start.ArgumentList.Add(path);
        using var deadline = CancellationTokenSource.CreateLinkedTokenSource(token);
        deadline.CancelAfter(TimeSpan.FromMilliseconds(850));
        using var process = new Process { StartInfo = start };
        try
        {
            process.Start();
            try
            {
                var output = process.StandardOutput.ReadToEndAsync(deadline.Token);
                await process.WaitForExitAsync(deadline.Token).ConfigureAwait(false);
                var json = await output.ConfigureAwait(false);
                if (process.ExitCode != 0 || json.Length > 512_000) return null;
                using var doc = JsonDocument.Parse(json);
                return doc.RootElement.Clone();
            }
            finally
            {
                if (!process.HasExited)
                {
                    try { process.Kill(); } catch (InvalidOperationException) when (process.HasExited) { }
                    await process.WaitForExitAsync().ConfigureAwait(false);
                }
            }
        }
        catch (OperationCanceledException) when (!token.IsCancellationRequested) { return null; }
        catch (Win32Exception) { return null; }
        catch (JsonException) { return null; }
    }

    internal static W101CombatTurnPlan? Choose(W101CombatSnapshot snapshot, W101CombatUiContext context,
        W101CombatTurnPlan? native, W101CoachSuggestion? suggestion)
    {
        if (native?.Kind != W101CombatPlanKind.Card || suggestion is null || suggestion.ActorSubjectId != snapshot.PlayerSubjectId ||
            suggestion.Context.SnapshotId != snapshot.Id || suggestion.Context.EncounterId != snapshot.EncounterId ||
            suggestion.Context.Round != snapshot.Round || suggestion.Context.WizardId != snapshot.PlayerSubjectId)
            return native;
        var subject = suggestion.CardSubjectId;
        var target = suggestion.Target;
        if (target is null || !snapshot.Controls.Any(c => c.Role == W101CombatControlRole.Card && c.Enabled && c.SubjectId == subject))
            return native;
        // Preserve native survival, pip banking, target binding and charm continuity. Rust can rank
        // area attacks when each alternative independently passes the existing native spell checks.
        if (native.TargetSubjectId is null && target is { Kind: "all_enemies", SubjectId: null })
        {
            var subset = snapshot with { Controls = snapshot.Controls.Where(c => c.Role != W101CombatControlRole.Card || c.SubjectId == subject).ToArray() };
            var approved = W101LiveBattlePlanning.Plan(subset, context);
            if (approved is { Kind: W101CombatPlanKind.Card, TargetSubjectId: null } && approved.ControlSubjectId == subject)
                return approved;
        }
        return native;
    }
}
