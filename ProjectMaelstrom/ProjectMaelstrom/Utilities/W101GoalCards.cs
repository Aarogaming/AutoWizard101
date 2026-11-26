using System.Diagnostics;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>Editable goal templates backed by the offline Rust intent planner.</summary>
internal static class W101GoalCards
{
    private const int MaximumJsonBytes = 16_384;
    internal const string Prefix = "w101.goal.";
    private const string PlannerName = "maelstrom-goal-plan.exe";
    private sealed record Definition(string Id, string Intent, string Title, string Icon, string Description,
        string? ParameterLabel = null, string[]? Choices = null);
    internal sealed record Binding(string Id, string Status, string? Title, bool? Available, bool? WritesGame);

    private static readonly Lazy<Definition[]> Definitions = new(() =>
    {
        using var resource = typeof(W101GoalCards).Assembly.GetManifestResourceStream("Maelstrom.W101GoalCards.json")
            ?? throw new InvalidDataException("Wizard101 goal catalog is missing.");
        return JsonSerializer.Deserialize<Definition[]>(resource, JobDeckRules.Json)
            ?? throw new InvalidDataException("Wizard101 goal catalog is empty.");
    });

    internal static IEnumerable<JobRoutine> Create(IReadOnlyList<JobRoutineInfo> existing)
    {
        var planner = Path.Combine(AppContext.BaseDirectory, PlannerName);
        var available = File.Exists(planner);
        var goalRoutines = new List<JobRoutine>();
        foreach (var definition in Definitions.Value)
        {
            var options = new List<JobOption> { new("profileFile", "Saved wizard profile", "file", true) };
            if (definition.ParameterLabel is { } label)
                options.Add(new("parameter", label,
                    definition.Choices is { } choices ? $"choice:{string.Join(',', choices)}" : "text", true,
                    definition.Choices?.FirstOrDefault()));

            var info = new JobRoutineInfo(definition.Id, definition.Title, "W101 Goals", definition.Icon, "wizard101",
                available ? "Offline plan · verify before play" : "Offline plan · requires the Rust goal planner",
                available, false, options.ToArray(), definition.Description);
            goalRoutines.Add(new(info, card => ValidateParameter(card, definition),
                (card, _) => Prepare(card, planner, existing.Concat(goalRoutines.Select(goal => goal.Info)).ToArray()),
                (card, _) => File.Exists(card.Settings?.GetValueOrDefault("profileFile"))
                    ? null : "Choose an existing saved wizard profile."));
        }
        return goalRoutines;
    }

    private static void ValidateParameter(JobCardSpec card, Definition definition)
    {
        if (definition.ParameterLabel is null) return;
        var parameter = card.Settings?.GetValueOrDefault("parameter");
        if ((card.InDeck && string.IsNullOrWhiteSpace(parameter)) ||
            (parameter is not null && (System.Text.Encoding.UTF8.GetByteCount(parameter) > 160 || parameter.Any(char.IsControl))))
            throw new InvalidDataException($"{definition.ParameterLabel} requires a value of up to 160 UTF-8 bytes.");
    }

    private static PreparedDeckJob Prepare(JobCardSpec card, string planner, IReadOnlyList<JobRoutineInfo> catalog)
    {
        using var profile = JsonDocument.Parse(GameExperiments.BoundedBytes(card.Settings!["profileFile"], MaximumJsonBytes));
        if (profile.RootElement.ValueKind != JsonValueKind.Object)
            throw new InvalidDataException("The saved wizard profile must be a JSON object.");
        var payload = JsonSerializer.SerializeToUtf8Bytes(new
        {
            goalId = card.RoutineId,
            parameter = card.Settings.GetValueOrDefault("parameter"),
            profile = profile.RootElement
        });
        if (payload.Length > MaximumJsonBytes) throw new InvalidDataException("Goal request exceeds the size limit.");

        var request = new OperationRequest(Guid.NewGuid().ToString("N"), "w101.goal-plan", "1", 20,
            WritesGame: false, Target: "saved-wizard-profile", Pins: new Dictionary<string, string>
            {
                [planner] = GameExperiments.Digest(planner)
            });
        return new(request, (context, token) => PlanAsync(card.RoutineId, context, planner, payload, catalog, token));
    }

    private static async Task<OperationOutcome> PlanAsync(string goalId, OperationContext context, string planner, byte[] payload,
        IReadOnlyList<JobRoutineInfo> catalog, CancellationToken token)
    {
        var input = Path.Combine(context.Directory, "goal-request.json");
        var output = Path.Combine(context.Directory, "goal-plan.json");
        await File.WriteAllBytesAsync(input, payload, token).ConfigureAwait(false);
        var start = new ProcessStartInfo(planner) { CreateNoWindow = true, UseShellExecute = false, RedirectStandardError = true };
        start.ArgumentList.Add(input);
        start.ArgumentList.Add(output);
        using var process = Process.Start(start) ?? throw new InvalidOperationException("Rust goal planner could not start.");
        var errors = process.StandardError.ReadToEndAsync(token);
        try
        {
            await process.WaitForExitAsync(token).ConfigureAwait(false);
            var diagnostics = await errors.ConfigureAwait(false);
            if (process.ExitCode != 0)
                return new(OperationState.Failed, $"Goal plan rejected: {diagnostics[..Math.Min(diagnostics.Length, 500)].Trim()}", []);
            using var report = JsonDocument.Parse(GameExperiments.BoundedBytes(output, MaximumJsonBytes));
            var result = report.RootElement;
            if (result.GetProperty("schemaVersion").GetInt32() != 1 || result.GetProperty("goalId").GetString() != goalId ||
                result.GetProperty("dispatches").GetInt32() != 0 || result.GetProperty("liveQualified").GetBoolean())
                throw new InvalidDataException("Goal planner returned an invalid offline receipt.");
            var count = result.GetProperty("commands").GetArrayLength();
            var references = result.GetProperty("referencedCardIds").EnumerateArray().Select(value =>
                value.GetString() ?? throw new InvalidDataException("Goal plan contains a missing card ID."));
            var bindings = InspectBindings(references, catalog);
            var bindingPath = Path.Combine(context.Directory, "goal-bindings.json");
            GameExperiments.WriteNew(bindingPath, new
            {
                schemaVersion = 1, goalId, bindings, dispatches = 0, liveQualified = false,
                note = "Exact catalog matches only. Check action semantics, route evidence and current readiness before use."
            });
            var missing = bindings.Count(binding => binding.Status == "missing");
            var message = $"Saved a proposal with {count} step(s). {missing} referenced card ID(s) are missing from the native catalog.";
            return OperationOutcome.Completed(message, input, output, bindingPath);
        }
        catch (OperationCanceledException)
        {
            try { process.Kill(); }
            catch (InvalidOperationException) when (process.HasExited) { }
            await process.WaitForExitAsync().ConfigureAwait(false);
            try { await errors.ConfigureAwait(false); }
            catch (OperationCanceledException) { }
            throw;
        }
    }

    internal static Binding[] InspectBindings(IEnumerable<string> references, IReadOnlyList<JobRoutineInfo> catalog)
    {
        var byId = catalog.ToDictionary(routine => routine.Id, StringComparer.Ordinal);
        return references.Distinct(StringComparer.Ordinal).Select(id =>
        {
            if (!byId.TryGetValue(id, out var info)) return new Binding(id, "missing", null, null, null);
            var status = !info.Available ? "catalog-unavailable" : info.WritesGame ? "adapter-listed" : "offline-routine";
            return new Binding(id, status, info.Title, info.Available, info.WritesGame);
        }).ToArray();
    }
}
