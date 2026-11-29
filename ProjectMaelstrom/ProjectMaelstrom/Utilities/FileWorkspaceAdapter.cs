using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Onboarding;
using ProjectMaelstrom.Routing;

namespace ProjectMaelstrom.Utilities;

/// <summary>File-backed replay adapter. The operator supplies the pack and data root at host startup.
/// Desktop Save copies draft.txt to saved.txt. Audio Export copies signed 16-bit PCM to exported.pcm.</summary>
internal sealed class FileWorkspaceAdapter(string root, string game, string pack)
{
    internal JobDeckDocument Start(MaelstromDataHub hub, MaelstromCapabilityRegistry registry, out JobRoutine[] routines)
    {
        var (title, producer, source, destination) = game switch
        {
            "desktop" => ("Save", "document", "draft.txt", "saved.txt"),
            "audio-editor" => ("Export", "waveform", "clip.pcm", "exported.pcm"),
            _ => throw new InvalidDataException("Unknown file adapter.")
        };
        var input = Path.Combine(root, source);
        var output = Path.Combine(root, destination);
        var target = Path.GetFullPath(input);
        const int limit = 4 * 1024 * 1024;
        bool Valid(long size) => size >= 0 && size <= limit && (game != "audio-editor" || size % 2 == 0);
        var facts = new JobFactDefinition[] {
            new("source.ready", "boolean", "", producer, true, "Source exists and fits the file format and size budget."),
            new("output.available", "boolean", "", "disk", true, "Destination is unused.")
        };
        Func<string, string[], CancellationToken, Task> Reader(JobFactDefinition fact, Func<bool> observe) =>
            (subject, keys, token) =>
            {
                token.ThrowIfCancellationRequested();
                if (subject != target || keys.Length != 1 || keys[0] != fact.Id) throw new InvalidDataException("Unexpected adapter request.");
                hub.PublishFacts(new(game, target, DateTime.UtcNow, new() { [fact.Id] = JsonSerializer.SerializeToElement(observe()) }, fact.Producer));
                return Task.CompletedTask;
            };
        var sourceReader = Reader(facts[0], () => File.Exists(input) && Valid(new FileInfo(input).Length));
        var diskReader = Reader(facts[1], () => !File.Exists(output) && !Directory.Exists(output));
        var candidate = new MaelstromCapabilityRegistry();
        candidate.RegisterFactReader(game, producer, sourceReader);
        candidate.RegisterFactReader(game, "disk", diskReader);
        var manifest = OnboardingRegistry.LoadPack(pack, hub.Vision.Anchors, capabilities: candidate, validateManifest: data =>
        {
            if (data.GameId != game || data.FactReaders == null ||
                !data.FactReaders.ToHashSet(StringComparer.Ordinal).SetEquals(facts.Select(f => f.Producer)))
                throw new InvalidDataException("The saved pack must declare this adapter and its two readers.");
        });
        if (manifest is null) throw new InvalidDataException("Missing file adapter pack manifest.");
        registry.RegisterFactReader(game, producer, sourceReader);
        registry.RegisterFactReader(game, "disk", diskReader);
        hub.PublishFacts(new(game, target, DateTime.UtcNow, new(), "workspace"));
        var info = new JobRoutineInfo(game + ".write", title, "Files", "file", game, "Offline file workspace", true, false, [], title);
        routines = [new(info, _ => { }, (_, _) => new(new(Guid.NewGuid().ToString("N"), info.Id, "1", 10, false, target, new Dictionary<string, string>()),
            async (context, token) =>
            {
                var staging = Path.Combine(context.Directory, "staged-output");
                using (var read = File.OpenRead(input))
                {
                    if (!Valid(read.Length)) throw new InvalidDataException("Source changed before execution.");
                    using var write = new FileStream(staging, FileMode.CreateNew, FileAccess.Write, FileShare.None);
                    await read.CopyToAsync(write, token);
                }
                token.ThrowIfCancellationRequested();
                File.Move(staging, output, overwrite: false);
                return OperationOutcome.Completed(title, output);
            }), Facts: facts)];
        return new(title, game, [new(Guid.NewGuid().ToString("N"), info.Id, title, true,
            Conditions: facts.Select(f => new JobCondition(f.Id, "eq", JsonSerializer.SerializeToElement(true))).ToArray())]);
    }
}
