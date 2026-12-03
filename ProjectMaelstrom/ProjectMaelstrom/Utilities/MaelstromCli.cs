using System.Globalization;
using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal sealed record MaelstromCliOptions(string Command, string Output, string DataRoot,
    string? Workspace = null, long Handle = 0, int ProcessId = 0, long StartedUtcTicks = 0, string? StopFile = null, int DurationSeconds = 15,
    bool IncludeQuestContext = false, string? SelectionPath = null, bool QuestActions = false, bool IncludeCombatContext = false,
    bool ModuleActions = false, string? NavigationKey = null, int PulseMs = 0, string CycleMode = "round-trip", W101VisitPolicy? VisitPolicy = null, bool IncludePoseContext = false, int WaypointDistance = 0, bool FeedbackWaypoint = false, bool AssistedHold = false, bool WalkUntilLoading = false, string? UntilInteraction = null, bool IncludeResourceContext = false, bool IncludeDanceEntryContext = false, double? HeadingRadians = null, int MovingPoseSeconds = 0, bool SafeMode = false, string? CaptureSession = null, string? PromptTitle = null, bool RecoverQuestRead = false, bool CaptureConjuration = false, string? ConjurationMatchProfile = null, bool ConjurationPlayAll = false, bool ConjurationQuickRefill = false, bool CapturePotionMotion = false, bool PotionMotionOneDrag = false, bool PotionMotionPlayAll = false, bool CaptureDuelingDiego = false, string? StreamDir = null, string? LogJsonl = null)
{
    internal bool AutoAttachW101 { get; init; }
    internal string? RecordPath { get; init; }
    internal string? PrimitiveAction { get; init; }
    internal int? ConjurationStopLevel { get; init; }
    internal bool NoLimit { get; init; }
    internal string? SorceryHudReference { get; init; }
    internal bool RecoverSorcery { get; init; }
    internal int SorcerySwapCount { get; init; }
    internal W101FairgroundsGame? InspectedFairgroundsGame { get; init; }
    internal FairgroundsGuidedPhase GuidedDiego { get; init; }
    internal bool DiegoJumpTrial { get; init; }
    internal string? DiegoPlayPack { get; init; }
    internal W101FairgroundsGame? PlayFairgroundsGame { get; init; }
    internal bool CloseFairgroundsGame { get; init; }
    internal int FairgroundsRounds { get; init; } = 1;
    internal bool InspectSorceryStones => InspectedFairgroundsGame == W101FairgroundsGame.SorceryStones;
    internal string? CheckpointPath { get; init; }
    internal int? MaxScheduleCycles { get; init; }
    internal int? DailyCircuitIntervalMinutes { get; init; }
    internal bool EnableDailyCircuit { get; init; } = true;
    internal bool EnableQuestAutopilot { get; init; } = true;
    internal bool ScheduleEnableActions { get; init; }
}

internal sealed record MaelstromCliRuntime(Func<IReadOnlyList<GameWindow>> Windows,
    Func<MaelstromCliOptions, CancellationToken, Task<OperationReceipt>> Check, Func<nint>? ForegroundHandle = null);

/// <summary>Windowless commands over existing services. Observation sends no input;
/// the selected-conversation command separately admits bounded quest progression.
/// No UI activation, persistent server, generic script runner or second owner.</summary>
internal static class MaelstromCli
{
    internal static readonly JsonSerializerOptions Json = new(JsonSerializerDefaults.Web) { WriteIndented = true };
    private static readonly string[] Commands = ["help", "windows", "status", "patch-history", "recover-input", "wizwalker-check", "wizwalker-watch", "ui-tree-watch", "module-observe", "character-inspect", "character-roster", "character-enter", "character-verify", "character-frame", "character-home", "world-gate-inspect", "world-gate-close", "world-gate-travel-current", "travel-card", "idle-cycle", "navigation-probe", "navigation-visit", "quest-conversation", "quest-journal", "manual-capture", "facts-watch", "facts-subscribe", "interact-once", "fairgrounds-visit", "primitive", "mcp", "lifecycle", "record-start", "record-stop", "preflight", "account-schedule-status", "account-schedule"];

    private static Dictionary<string, object> BuildAccountScheduleArguments(MaelstromCliOptions options, bool includeRunOptions)
    {
        var payload = new Dictionary<string, object>(StringComparer.Ordinal);
        if (!string.IsNullOrWhiteSpace(options.CheckpointPath))
            payload["checkpointPath"] = options.CheckpointPath;
        if (!includeRunOptions)
            return payload;
        if (options.MaxScheduleCycles is int maxCycles)
            payload["maxScheduleCycles"] = maxCycles;
        if (options.DailyCircuitIntervalMinutes is int intervalMinutes)
            payload["dailyCircuitIntervalMinutes"] = intervalMinutes;
        payload["enableDailyCircuit"] = options.EnableDailyCircuit;
        payload["enableQuestAutopilot"] = options.EnableQuestAutopilot;
        payload["enableActions"] = options.ScheduleEnableActions;
        return payload;
    }

    internal static string FormatQuickHelp() =>
        """
        Maelstrom CLI & Host Entrypoints
        ================================
        Host & Tray Modes (Interactive Desktop, no Windows Task Scheduler):
          --deck-tray <data-root> <stop-file>     Single-owner taskbar tray host (status, recording, Spellbook, stop)
          --deck-host <data-root> <stop-file>     Headless single-owner deck host pipe server
          --deck-api <data-root> <req.json> <out.json>   Send raw JSON command to running deck host

        Ergonomic CLI Commands (--output is optional; prints to stdout when omitted):
          --cli help [--output <new.json>]        Show this help (or write full JSON reference)
          --cli preflight [--workspace <repo>]    Run offline calibration, FFI, and OCR preflight checks
          --cli lifecycle [--data-root <dir>]     Query running deck host lifecycle & attached client status
          --cli record-start [--record-path <jsonl>] [--data-root <dir>]  Start sanitized live-analysis recording
          --cli record-stop [--data-root <dir>]   Stop live-analysis recording
          --cli account-schedule-status [--checkpoint-path <json>] [--data-root <dir>]  Inspect account schedule status
          --cli account-schedule [--max-cycles 1..16] [--interval-minutes 1..1440] [--checkpoint-path <json>] [--enable-actions] [--data-root <dir>]  Start bounded account schedule on running deck host

        Observation & Bounded Automation Commands (require --output <new-report.json>):
          --cli windows | status | patch-history | recover-input
          --cli wizwalker-check | wizwalker-watch | ui-tree-watch | facts-watch | facts-subscribe
          --cli character-inspect | character-roster | character-enter | character-verify
          --cli quest-journal | quest-conversation | manual-capture | fairgrounds-visit | primitive | mcp
        """;

    internal static MaelstromCliOptions Parse(string[] args, string defaultDataRoot)
    {
        if (args.Length < 2 || args[0] != "--cli" || !Commands.Contains(args[1]))
            throw new ArgumentException("Use --cli help --output <new-report.json>.");
        var command = args[1];
        var values = new Dictionary<string, string>(StringComparer.Ordinal);
        bool resourceContext = false, danceEntryContext = false;
        bool enabled = false, uiEnabled = false, questContext = false, questActions = false, combatContext = false, moduleActions = false, poseContext = false, safeMode = false;
        string? captureSession = null;
        bool recoverQuestRead = false;
        bool captureConjuration = false;
        string? conjurationMatchProfile = null;
        bool conjurationPlayAll = false;
        bool conjurationQuickRefill = false;
        bool noLimit = false;
        int? conjurationStopLevel = null;
        bool capturePotionMotion = false;
        bool potionMotionOneDrag = false;
        bool potionMotionPlayAll = false;
        bool captureDuelingDiego = false;
        var guidedDiego = FairgroundsGuidedPhase.None;
        bool diegoJumpTrial = false;
        string? diegoPlayPack = null;
        W101FairgroundsGame? playGame = null;
        bool closeGame = false;
        int rounds = 1;
        string? sorceryHudReference = null;
        bool recoverSorcery = false;
        int sorcerySwapCount = 0;
        W101FairgroundsGame? inspectGame = null;
        bool autoAttach = false;
        bool scheduleEnableActions = false;
        bool disableDailyCircuit = false;
        bool disableQuestAutopilot = false;
        bool desktopObserver = command is "wizwalker-check" or "wizwalker-watch" or "ui-tree-watch" or "facts-watch";

        for (int i = 2; i < args.Length; i++)
        {
            var name = args[i];
            if (name == "--auto-attach-w101")
            {
                if (autoAttach || (!desktopObserver && command is not ("module-observe" or "idle-cycle" or "primitive")))
                    throw new ArgumentException("This command does not accept automatic attachment or received the option twice.");
                autoAttach = true;
                continue;
            }
            if (name == "--inspect-sorcery-stones")
            {
                if (inspectGame is not null || command != "fairgrounds-visit")
                    throw new ArgumentException("Only fairgrounds-visit accepts one --inspect-sorcery-stones option.");
                inspectGame = W101FairgroundsGame.SorceryStones;
                continue;
            }
            if (name == "--inspect-fairgrounds-game")
            {
                if (inspectGame is not null || command != "fairgrounds-visit" || i + 1 >= args.Length ||
                    W101FairgroundsGame.ForInspection(args[++i]) is not { } game)
                    throw new ArgumentException("Choose one Fairgrounds instructions inspection: sorcery-stones, choo-choo-zoo, doodle-doug, skull-riders, or hot-shots.");
                inspectGame = game;
                continue;
            }
            if (name is "--capture-dueling-diego" or "--diego-jump-trial" or "--play-dueling-diego")
            {
                if (captureDuelingDiego || command != "fairgrounds-visit")
                    throw new ArgumentException("Choose one Diego mode for a fairgrounds visit.");
                captureDuelingDiego = true;
                diegoJumpTrial = name == "--diego-jump-trial";
                if (name == "--play-dueling-diego")
                {
                    if (i + 1 == args.Length || args[i + 1].StartsWith("--", StringComparison.Ordinal))
                        throw new ArgumentException("Native Diego play requires a local sprite pack.");
                    diegoPlayPack = Path.GetFullPath(args[++i]);
                }
                continue;
            }
            if (name == "--rounds")
            {
                if (rounds != 1 || command != "fairgrounds-visit" || ++i >= args.Length ||
                    !int.TryParse(args[i], NumberStyles.None, CultureInfo.InvariantCulture, out rounds) || rounds is < 1 or > 5)
                    throw new ArgumentException("--rounds accepts 1 through 5 consecutive rounds of one Fairgrounds game.");
                continue;
            }
            if (name == "--close-fairgrounds-game")
            {
                if (playGame is not null || command != "fairgrounds-visit" || i + 1 >= args.Length ||
                    W101FairgroundsGame.ForInspection(args[++i]) is not { } toClose)
                    throw new ArgumentException("Choose one Fairgrounds game to close: sorcery-stones, choo-choo-zoo, doodle-doug, skull-riders, or hot-shots.");
                playGame = toClose;
                closeGame = true;
                continue;
            }
            if (name is "--play-skull-riders" or "--play-fairgrounds-game")
            {
                if (playGame is not null || command != "fairgrounds-visit")
                    throw new ArgumentException("Only fairgrounds-visit accepts one Fairgrounds play option.");
                playGame = name == "--play-skull-riders" ? W101FairgroundsGame.SkullRiders :
                    i + 1 < args.Length && W101FairgroundsGame.ForPlay(args[++i]) is { } chosen ? chosen :
                    throw new ArgumentException("Choose one Fairgrounds game to play: potion-motion, conjuration, dueling-diego, sorcery-stones, choo-choo-zoo, doodle-doug, skull-riders, or hot-shots.");
                continue;
            }
            if (name is "--start-guided-dueling-diego" or "--finish-guided-dueling-diego")
            {
                if (captureDuelingDiego || command != "fairgrounds-visit")
                    throw new ArgumentException("Choose one Diego mode for a fairgrounds visit.");
                captureDuelingDiego = true;
                guidedDiego = name == "--start-guided-dueling-diego" ? FairgroundsGuidedPhase.Start : FairgroundsGuidedPhase.Finish;
                continue;
            }
            if (name is "--capture-sorcery-stones" or "--recover-sorcery-stones")
            {
                if (sorceryHudReference is not null || command != "fairgrounds-visit" || i + 1 >= args.Length ||
                    args[i + 1].StartsWith("--", StringComparison.Ordinal))
                    throw new ArgumentException("fairgrounds-visit accepts one Sorcery Stones capture or recovery with a HUD reference.");
                sorceryHudReference = Path.GetFullPath(args[++i]);
                recoverSorcery = name == "--recover-sorcery-stones";
                continue;
            }
            if (name is "--sorcery-stones-one-swap" or "--sorcery-stones-two-swaps" or "--sorcery-stones-swaps")
            {
                if (sorcerySwapCount != 0 || command != "fairgrounds-visit")
                    throw new ArgumentException("Only fairgrounds-visit accepts a single Sorcery Stones swap mode.");
                if (name == "--sorcery-stones-swaps")
                {
                    if (++i == args.Length || !int.TryParse(args[i], out sorcerySwapCount) ||
                        sorcerySwapCount is < 1 or > W101SorceryStonesTrial.MaximumSwaps)
                        throw new ArgumentException($"Choose 1 through {W101SorceryStonesTrial.MaximumSwaps} verified Sorcery Stones swaps.");
                }
                else sorcerySwapCount = name == "--sorcery-stones-one-swap" ? 1 : 2;
                continue;
            }
            if (name == "--potion-motion-play-all")
            {
                if (potionMotionPlayAll || command != "fairgrounds-visit")
                    throw new ArgumentException("Only fairgrounds-visit accepts --potion-motion-play-all.");
                potionMotionPlayAll = true;
                continue;
            }
            if (name == "--potion-motion-one-drag")
            {
                if (potionMotionOneDrag || command != "fairgrounds-visit")
                    throw new ArgumentException("Only fairgrounds-visit accepts --potion-motion-one-drag.");
                potionMotionOneDrag = true;
                continue;
            }
            if (name == "--capture-potion-motion")
            {
                if (capturePotionMotion || command != "fairgrounds-visit")
                    throw new ArgumentException("Only fairgrounds-visit accepts --capture-potion-motion.");
                capturePotionMotion = true;
                continue;
            }
            if (name == "--conjuration-quick-refill")
            {
                if (conjurationQuickRefill || command != "fairgrounds-visit")
                    throw new ArgumentException("Only fairgrounds-visit accepts --conjuration-quick-refill.");
                conjurationQuickRefill = true;
                continue;
            }
            if (name == "--conjuration-play-all")
            {
                if (conjurationPlayAll || command != "fairgrounds-visit")
                    throw new ArgumentException("Only fairgrounds-visit accepts --conjuration-play-all.");
                conjurationPlayAll = true;
                continue;
            }
            if (name == "--no-limit")
            {
                if (noLimit || command != "fairgrounds-visit")
                    throw new ArgumentException("Only fairgrounds-visit accepts one --no-limit option.");
                noLimit = true;
                continue;
            }
            if (name == "--conjuration-stop-level")
            {
                if (conjurationStopLevel.HasValue || command != "fairgrounds-visit" || i + 1 >= args.Length ||
                    !int.TryParse(args[++i], NumberStyles.None, CultureInfo.InvariantCulture, out var targetLevel) ||
                    !W101FairgroundsRuntime.SupportsConjurationStopLevel(targetLevel))
                    throw new ArgumentException("fairgrounds-visit accepts one --conjuration-stop-level from 2 through 5.");
                conjurationStopLevel = targetLevel;
                continue;
            }
            if (name == "--conjuration-match-profile")
            {
                if (conjurationMatchProfile is not null || command != "fairgrounds-visit" || i + 1 >= args.Length ||
                    args[i + 1].StartsWith("--", StringComparison.Ordinal))
                    throw new ArgumentException("Only fairgrounds-visit accepts one Conjuration match profile.");
                conjurationMatchProfile = Path.GetFullPath(args[++i]);
                continue;
            }
            if (name == "--capture-conjuration")
            {
                if (captureConjuration || command != "fairgrounds-visit") throw new ArgumentException("Only fairgrounds-visit accepts --capture-conjuration.");
                captureConjuration = true;
                continue;
            }
            if (name == "--recover-quest-read")
            {
                if (recoverQuestRead || command != "quest-journal") throw new ArgumentException("Only quest-journal accepts --recover-quest-read.");
                recoverQuestRead = true;
                continue;
            }
            if (name == "--capture-session") { if (captureSession != null || command != "manual-capture" || i + 1 >= args.Length) throw new ArgumentException("Only manual-capture accepts --capture-session <folder>."); captureSession = Path.GetFullPath(args[++i]); continue; }
            if (name == "--safe-mode") { if (safeMode || command != "manual-capture") throw new ArgumentException("Only manual-capture accepts --safe-mode."); safeMode = true; continue; }
            if (name == "--include-dance-entry-context") { if (danceEntryContext) throw new ArgumentException("Duplicate Dance entry opt-in."); danceEntryContext = true; continue; }
            if (name == "--include-resource-context") { if (resourceContext) throw new ArgumentException("Duplicate resource opt-in."); resourceContext = true; continue; }
            if (name == "--enable-module-actions")
            {
                if (moduleActions) throw new ArgumentException("Duplicate module-action opt-in.");
                moduleActions = true; continue;
            }
            if (name == "--include-pose-context")
            {
                if (poseContext) throw new ArgumentException("Duplicate pose-context opt-in.");
                poseContext = true; continue;
            }
            if (name == "--include-combat-context")
            {
                if (combatContext) throw new ArgumentException("Duplicate combat-context opt-in.");
                combatContext = true; continue;
            }
            if (name == "--enable-quest-actions")
            {
                if (questActions) throw new ArgumentException("Duplicate quest-action opt-in.");
                questActions = true; continue;
            }
            if (name == "--include-quest-context")
            {
                if (questContext) throw new ArgumentException("Duplicate quest-context opt-in.");
                questContext = true; continue;
            }
            if (name == "--enable-ui-tree")
            {
                if (uiEnabled) throw new ArgumentException("Duplicate UI-tree opt-in.");
                uiEnabled = true; continue;
            }
            if (name == "--enable-actions")
            {
                if (scheduleEnableActions || command != "account-schedule")
                    throw new ArgumentException("Only account-schedule accepts --enable-actions.");
                scheduleEnableActions = true;
                continue;
            }
            if (name == "--disable-daily-circuit")
            {
                if (disableDailyCircuit || command != "account-schedule")
                    throw new ArgumentException("Only account-schedule accepts --disable-daily-circuit.");
                disableDailyCircuit = true;
                continue;
            }
            if (name == "--disable-quest-autopilot")
            {
                if (disableQuestAutopilot || command != "account-schedule")
                    throw new ArgumentException("Only account-schedule accepts --disable-quest-autopilot.");
                disableQuestAutopilot = true;
                continue;
            }
            if (name == "--enable-client-observation")
            {
                if (enabled) throw new ArgumentException("Duplicate opt-in.");
                enabled = true; continue;
            }
            if (name is not ("--output" or "--record-path" or "--checkpoint-path" or "--max-cycles" or "--interval-minutes" or "--prompt" or "--action" or "--data-root" or "--workspace" or "--window" or "--process-id" or "--started-utc-ticks" or "--stop-file" or "--duration-seconds" or "--selection" or "--key" or "--pulse-ms" or "--cycle-mode" or "--idle-retries" or "--resume-after-quiet" or "--quiet-seconds" or "--waypoint-distance" or "--activate-when-quiet" or "--feedback-waypoint" or "--assisted-hold" or "--walk-until-loading" or "--until-interaction" or "--heading-radians" or "--moving-pose-seconds" or "--stream-dir" or "--log-jsonl") ||
                i + 1 >= args.Length || args[i + 1].StartsWith("--", StringComparison.Ordinal) || !values.TryAdd(name, args[++i]))
                throw new ArgumentException("Unknown, duplicate or incomplete command option.");
        }

        string Required(string name) => values.TryGetValue(name, out var value) && !string.IsNullOrWhiteSpace(value)
            ? value : throw new ArgumentException($"Missing {name}.");
        bool optionalOutput = command is "help" or "lifecycle" or "record-start" or "record-stop" or "preflight" or "account-schedule-status" or "account-schedule";
        var output = values.TryGetValue("--output", out var outVal) && !string.IsNullOrWhiteSpace(outVal)
            ? Path.GetFullPath(outVal)
            : optionalOutput ? string.Empty : throw new ArgumentException("Missing --output.");
        if (conjurationMatchProfile is not null && !captureConjuration && playGame != W101FairgroundsGame.Conjuration ||
            (conjurationPlayAll || conjurationQuickRefill) && conjurationMatchProfile is null)
            throw new ArgumentException("Conjuration play requires --capture-conjuration and a match profile.");
        if (conjurationPlayAll && conjurationQuickRefill)
            throw new ArgumentException("Select full Conjuration play or Quick Refill.");
        if (conjurationStopLevel.HasValue && !conjurationPlayAll && !conjurationQuickRefill)
            throw new ArgumentException("--conjuration-stop-level requires --conjuration-play-all or --conjuration-quick-refill.");
        if (noLimit && !(conjurationPlayAll && !conjurationStopLevel.HasValue || potionMotionPlayAll))
            throw new ArgumentException("--no-limit requires --potion-motion-play-all or --conjuration-play-all without a stop level.");
        if (new[] { capturePotionMotion, captureConjuration, captureDuelingDiego, inspectGame is not null,
                sorceryHudReference is not null }.Count(selected => selected) > 1)
            throw new ArgumentException("Select one minigame per visit.");
        if ((potionMotionOneDrag || potionMotionPlayAll) && !capturePotionMotion)
            throw new ArgumentException("Potion Motion drag requires --capture-potion-motion.");
        if (sorcerySwapCount != 0 && (sorceryHudReference is null || recoverSorcery))
            throw new ArgumentException("Sorcery Stones swap requires a dedicated --capture-sorcery-stones visit.");
        if (potionMotionOneDrag && potionMotionPlayAll)
            throw new ArgumentException("Choose one Potion Motion play mode.");
        if (danceEntryContext && command != "ui-tree-watch") throw new ArgumentException("Dance entry candidates require ui-tree-watch.");
        if (resourceContext && command != "ui-tree-watch") throw new ArgumentException("Resources require ui-tree-watch.");
        var root = Path.GetFullPath(values.GetValueOrDefault("--data-root", defaultDataRoot));
        var prompt = command == "interact-once" ? Required("--prompt") : null;
        if (command == "interact-once" ? !W101QuestStep.ValidText(prompt, 160, optional: false) : values.ContainsKey("--prompt"))
            throw new ArgumentException("Only interact-once accepts one exact --prompt title.");
        var primitiveAction = command == "primitive" ? Required("--action") : null;
        if (command == "primitive" ? primitiveAction!.Length > 64 || primitiveAction.Any(char.IsControl) : values.ContainsKey("--action"))
            throw new ArgumentException("Only primitive accepts one catalog --action id.");

        if (command is not ("wizwalker-check" or "wizwalker-watch" or "ui-tree-watch" or "manual-capture" or "facts-watch" or "module-observe" or "world-gate-inspect" or "world-gate-close" or "world-gate-travel-current" or "travel-card" or "character-home" or "character-frame" or "character-verify" or "character-enter" or "character-roster" or "character-inspect" or "idle-cycle" or "navigation-probe" or "navigation-visit" or "quest-conversation" or "quest-journal" or "interact-once" or "fairgrounds-visit" or "primitive"))
        {
            if (command == "facts-subscribe")
            {
                if (enabled || uiEnabled || questContext || questActions || combatContext || moduleActions ||
                    values.Keys.Any(k => k is not ("--output" or "--data-root" or "--workspace" or "--stream-dir" or "--log-jsonl" or "--duration-seconds" or "--stop-file")))
                    throw new ArgumentException("facts-subscribe only accepts --output, --data-root, --workspace, --stream-dir, --log-jsonl, --duration-seconds and --stop-file.");
                int subDuration = 15;
                if (values.TryGetValue("--duration-seconds", out var subDurVal) &&
                    (!int.TryParse(subDurVal, NumberStyles.None, CultureInfo.InvariantCulture, out subDuration) ||
                     subDuration is < 1 or > WizwalkerLoadingWatch.MaximumWatchSeconds))
                    throw new ArgumentException("facts-subscribe accepts --duration-seconds from 1 through 60.");
                var subStop = values.TryGetValue("--stop-file", out var subStopPath) ? Path.GetFullPath(subStopPath) : null;
                var subWorkspace = values.TryGetValue("--workspace", out var subWs) ? Path.GetFullPath(subWs) : null;
                var subStreamDir = values.TryGetValue("--stream-dir", out var subSd) ? Path.GetFullPath(subSd) : null;
                var subLogJsonl = values.TryGetValue("--log-jsonl", out var subLj)
                    ? Path.GetFullPath(subLj)
                    : Path.ChangeExtension(output, ".events.jsonl");
                return new(command, output, root, Workspace: subWorkspace, StopFile: subStop, DurationSeconds: subDuration,
                    StreamDir: subStreamDir, LogJsonl: subLogJsonl);
            }
            if (command is "account-schedule-status" or "account-schedule")
            {
                bool allowedScheduleOption(string k) =>
                    k is "--output" or "--data-root" or "--checkpoint-path" ||
                    (command == "account-schedule" && k is "--max-cycles" or "--interval-minutes");
                if (enabled || uiEnabled || questContext || questActions || combatContext || moduleActions ||
                    values.Keys.Any(k => !allowedScheduleOption(k)))
                    throw new ArgumentException("account-schedule commands only accept --data-root, --output, --checkpoint-path, and (for account-schedule) --max-cycles, --interval-minutes, --enable-actions, --disable-daily-circuit, and --disable-quest-autopilot.");
                int? maxCycles = null;
                if (values.TryGetValue("--max-cycles", out var cyclesText))
                {
                    if (!int.TryParse(cyclesText, NumberStyles.None, CultureInfo.InvariantCulture, out var parsedCycles) || parsedCycles is < 1 or > 16)
                        throw new ArgumentException("--max-cycles accepts an integer from 1 through 16.");
                    maxCycles = parsedCycles;
                }
                int? intervalMinutes = null;
                if (values.TryGetValue("--interval-minutes", out var intervalText))
                {
                    if (!int.TryParse(intervalText, NumberStyles.None, CultureInfo.InvariantCulture, out var parsedInterval) || parsedInterval is < 1 or > 1440)
                        throw new ArgumentException("--interval-minutes accepts an integer from 1 through 1440.");
                    intervalMinutes = parsedInterval;
                }
                return new(command, output, root)
                {
                    CheckpointPath = values.TryGetValue("--checkpoint-path", out var cp) && !string.IsNullOrWhiteSpace(cp) ? Path.GetFullPath(cp) : null,
                    MaxScheduleCycles = maxCycles,
                    DailyCircuitIntervalMinutes = intervalMinutes,
                    EnableDailyCircuit = !disableDailyCircuit,
                    EnableQuestAutopilot = !disableQuestAutopilot,
                    ScheduleEnableActions = scheduleEnableActions,
                };
            }
            if (enabled || uiEnabled || questContext || questActions || combatContext || moduleActions ||
                values.Keys.Any(k => k is not ("--output" or "--data-root") &&
                    !(command == "preflight" && k == "--workspace") &&
                    !(command == "record-start" && k == "--record-path")))
                throw new ArgumentException("This read-only command does not accept client-control options.");
            return new(
                command,
                output,
                root,
                Workspace: values.TryGetValue("--workspace", out var roWs) && !string.IsNullOrWhiteSpace(roWs) ? Path.GetFullPath(roWs) : null)
            {
                RecordPath = values.TryGetValue("--record-path", out var roRp) && !string.IsNullOrWhiteSpace(roRp) ? Path.GetFullPath(roRp) : null,
            };
        }

        if (values.ContainsKey("--checkpoint-path") || values.ContainsKey("--max-cycles") || values.ContainsKey("--interval-minutes"))
            throw new ArgumentException("Only account-schedule commands accept --checkpoint-path, --max-cycles, and --interval-minutes.");
        if (!enabled) throw new ArgumentException("This check requires --enable-client-observation each time.");
        if ((command is "ui-tree-watch" or "facts-watch" or "module-observe" or "world-gate-inspect" or "world-gate-close" or "world-gate-travel-current" or "travel-card" or "character-home" or "character-frame" or "character-verify" or "character-enter" or "character-roster" or "character-inspect" or "idle-cycle" or "navigation-probe" or "navigation-visit" or "quest-conversation" or "interact-once" or "fairgrounds-visit" or "primitive") != uiEnabled)
            throw new ArgumentException("UI-tree and selected conversation commands require --enable-ui-tree.");
        if ((command is "world-gate-inspect" or "world-gate-close" or "world-gate-travel-current" or "travel-card" or "character-home" or "character-frame" or "character-verify" or "character-enter" or "character-roster" or "character-inspect" or "idle-cycle" or "navigation-probe" or "navigation-visit" or "quest-journal" or "interact-once" or "fairgrounds-visit" or "primitive") != moduleActions)
            throw new ArgumentException("This command does not match the required module-action opt-in.");

        var untilInteraction = values.GetValueOrDefault("--until-interaction");
        if (untilInteraction is not null && (command != "navigation-visit" || !values.ContainsKey("--assisted-hold") || string.IsNullOrWhiteSpace(untilInteraction) || untilInteraction.Length > 160 || untilInteraction.Any(char.IsControl)))
            throw new ArgumentException("Choose one exact interaction title for an assisted visit.");
        var walkUntilLoading = values.ContainsKey("--walk-until-loading");
        if (walkUntilLoading && (command != "navigation-visit" || values["--walk-until-loading"] != "true" || untilInteraction is not null || !values.ContainsKey("--assisted-hold")))
            throw new ArgumentException("Loading walk requires an explicitly assisted navigation visit.");
        var assistedHold = values.ContainsKey("--assisted-hold");
        if (assistedHold && (command != "navigation-visit" || values["--assisted-hold"] != "true" || !poseContext))
            throw new ArgumentException("Assisted holds require navigation-visit, pose measurement and --assisted-hold true.");
        string? navigationKey = null; int pulseMs = 0;
        if (command is "navigation-probe" or "navigation-visit")
        {
            navigationKey = Required("--key");
            var diagnostic = command == "navigation-probe" && navigationKey is ("W-background" or "W-foreground");
            if (!diagnostic && navigationKey is not ("W" or "S" or "A" or "D" or "HOME" or "END") ||
                !int.TryParse(Required("--pulse-ms"), NumberStyles.None, CultureInfo.InvariantCulture, out pulseMs) || pulseMs < (untilInteraction is not null ? 0 : 1) || pulseMs > (untilInteraction is not null ? 30000 : walkUntilLoading ? 15000 : assistedHold ? 3000 : 300) || assistedHold && navigationKey is not ("W" or "S"))
                throw new ArgumentException("Navigation teaching requires W, A or D and a 1–300 millisecond pulse.");
        }
        else if (values.ContainsKey("--key") || values.ContainsKey("--pulse-ms"))
            throw new ArgumentException("Only navigation-probe and navigation-visit accept a selected movement pulse.");

        W101VisitPolicy? visitPolicy = null;
        var policyOptions = new[] { "--idle-retries", "--resume-after-quiet", "--quiet-seconds" };
        if (command != "navigation-visit" && policyOptions.Any(values.ContainsKey))
            throw new ArgumentException("Only navigation-visit accepts Idle retry and quiet-resume options.");
        if (command == "navigation-visit")
        {
            if (!int.TryParse(values.GetValueOrDefault("--idle-retries", "2"), NumberStyles.None, CultureInfo.InvariantCulture, out var retries) ||
                !int.TryParse(values.GetValueOrDefault("--quiet-seconds", "2"), NumberStyles.None, CultureInfo.InvariantCulture, out var quiet) ||
                !bool.TryParse(values.GetValueOrDefault("--resume-after-quiet", "false"), out var resume))
                throw new ArgumentException("Use idle-retries 0–2, quiet-seconds 2–10, resume-after-quiet true|false.");
            visitPolicy = new(retries, resume, quiet);
            visitPolicy.Validate();
        }

        if ((navigationKey is "HOME" or "END") && (command != "navigation-visit" || pulseMs != 40 || !poseContext || assistedHold))
            throw new ArgumentException("Home calibration requires one measured 40 ms visit.");
        var cycleMode = values.GetValueOrDefault("--cycle-mode", "round-trip");
        if (cycleMode is not ("round-trip" or "wake" or "idle") || command != "idle-cycle" && values.ContainsKey("--cycle-mode"))
            throw new ArgumentException("Only idle-cycle accepts --cycle-mode round-trip|wake|idle.");

        if (questContext && command is not ("ui-tree-watch" or "quest-conversation"))
            throw new ArgumentException("Only ui-tree-watch accepts --include-quest-context; it records selected quest HUD/dialogue fields without advancing them.");
        if (poseContext && command is not ("ui-tree-watch" or "navigation-visit"))
            throw new ArgumentException("Only ui-tree-watch and navigation-visit accept --include-pose-context.");
        if (combatContext && command != "ui-tree-watch")
            throw new ArgumentException("Only ui-tree-watch accepts --include-combat-context; structural candidates do not authorize combat.");

        var conversation = command == "quest-conversation";
        if (conversation != questActions || conversation && !questContext || !conversation && command is not ("character-inspect" or "character-roster" or "character-enter" or "character-home" or "travel-card" or "quest-journal") && values.ContainsKey("--selection"))
            throw new ArgumentException("Only quest-conversation accepts --enable-quest-actions and --selection; it also requires --include-quest-context.");

        var selection = conversation || command is "character-inspect" or "character-roster" or "character-enter" or "character-home" or "travel-card" or "quest-journal" ? Path.GetFullPath(Required("--selection")) : null;

        static long Positive(string value) => long.TryParse(value, NumberStyles.None, CultureInfo.InvariantCulture, out var parsed) && parsed > 0
            ? parsed : throw new ArgumentException("Use the exact positive identity values from the windows report.");

        if (desktopObserver && !values.ContainsKey("--window") && !values.ContainsKey("--process-id") &&
            !values.ContainsKey("--started-utc-ticks")) autoAttach = true;
        if (autoAttach && (values.ContainsKey("--window") || values.ContainsKey("--process-id") ||
                           values.ContainsKey("--started-utc-ticks") || values.GetValueOrDefault("--activate-when-quiet") == "true"))
            throw new ArgumentException("Automatic attachment requires a fresh window search and does not request foreground.");
        var handle = autoAttach ? 0 : Positive(Required("--window"));
        var pid = autoAttach ? 0 : checked((int)Positive(Required("--process-id")));
        var ticks = autoAttach ? 0 : Positive(Required("--started-utc-ticks"));
        var workspace = command == "quest-journal" && !values.ContainsKey("--workspace") ? null : Path.GetFullPath(Required("--workspace"));
        var stop = values.TryGetValue("--stop-file", out var stopPath) ? Path.GetFullPath(stopPath) : null;
        if (stop != null && string.Equals(stop, output, StringComparison.OrdinalIgnoreCase))
            throw new ArgumentException("The stop request and result must use different files.");

        int duration = 15;
        if (values.TryGetValue("--duration-seconds", out var durationValue))
        {
            if (command is not ("wizwalker-watch" or "ui-tree-watch" or "manual-capture" or "facts-watch") || !int.TryParse(durationValue, NumberStyles.None, CultureInfo.InvariantCulture, out duration) ||
                duration is < 1 or > WizwalkerLoadingWatch.MaximumWatchSeconds)
                throw new ArgumentException("Only watch, manual-capture and facts-watch commands accept --duration-seconds, from 1 through 60.");
        }

        if (selection != null && new[] { output, stop }.Contains(selection, StringComparer.OrdinalIgnoreCase))
            throw new ArgumentException("Selection, output and stop paths must be distinct.");

        if (values.TryGetValue("--activate-when-quiet", out var activateText))
        {
            if (command is not ("navigation-visit" or "idle-cycle" or "fairgrounds-visit") || activateText is not ("true" or "false"))
                throw new ArgumentException("Only navigation-visit, idle-cycle and fairgrounds-visit accept --activate-when-quiet true|false.");
            visitPolicy = (visitPolicy ?? new()) with { ActivateWhenQuiet = activateText == "true" };
        }

        var waypointDistance = 0;
        if (values.TryGetValue("--waypoint-distance", out var waypointText))
        {
            if (command != "navigation-visit" || !poseContext || navigationKey != "W" ||
                !int.TryParse(waypointText, out waypointDistance) || waypointDistance is < 20 or > 100)
                throw new ArgumentException("A measured W navigation visit accepts a waypoint distance of 20–100 game units.");
        }

        bool feedbackWaypoint = false;
        if (values.TryGetValue("--feedback-waypoint", out var feedbackText))
        {
            if (command != "navigation-visit" || feedbackText is not ("true" or "false"))
                throw new ArgumentException("Only navigation-visit accepts --feedback-waypoint true|false.");
            feedbackWaypoint = feedbackText == "true";
            if (feedbackWaypoint && (waypointDistance == 0 || pulseMs is < 20 or > 100))
                throw new ArgumentException("Feedback requires a measured waypoint and maximum pulse of 20-100 ms.");
        }
        double? headingRadians = null;
        if (values.TryGetValue("--heading-radians", out var headingText))
        {
            if (command != "navigation-visit" || !poseContext || navigationKey is not ("A" or "D") ||
                assistedHold || feedbackWaypoint || waypointDistance != 0 || pulseMs < 20 ||
                !double.TryParse(headingText, NumberStyles.Float, CultureInfo.InvariantCulture, out var heading) ||
                !double.IsFinite(heading) || heading < 0 || heading >= Math.Tau)
                throw new ArgumentException("Heading feedback requires a measured A/D visit, 20-300 ms pulses and a heading in [0, 2pi).");
            headingRadians = heading;
        }
        int movingPoseSeconds = 0;
        if (values.TryGetValue("--moving-pose-seconds", out var movingText) &&
            (command != "ui-tree-watch" || !poseContext || !int.TryParse(movingText, out movingPoseSeconds) || movingPoseSeconds is < 1 or > 3))
            throw new ArgumentException("Moving sampling requires ui-tree-watch, pose opt-in and 1..3 seconds.");
        return new(command, output, root, workspace, handle, pid, ticks, stop, duration, questContext, selection, questActions, combatContext, moduleActions, navigationKey, pulseMs, cycleMode, visitPolicy, poseContext, waypointDistance, feedbackWaypoint, assistedHold, walkUntilLoading, untilInteraction, resourceContext, danceEntryContext, headingRadians, movingPoseSeconds, safeMode, captureSession, prompt, recoverQuestRead, captureConjuration, conjurationMatchProfile, conjurationPlayAll, conjurationQuickRefill, capturePotionMotion, potionMotionOneDrag, potionMotionPlayAll, captureDuelingDiego)
        {
            AutoAttachW101 = autoAttach,
            RecordPath = values.TryGetValue("--record-path", out var rp) && !string.IsNullOrWhiteSpace(rp) ? Path.GetFullPath(rp) : null,
            PrimitiveAction = primitiveAction,
            ConjurationStopLevel = conjurationStopLevel,
            NoLimit = noLimit,
            InspectedFairgroundsGame = inspectGame,
            GuidedDiego = guidedDiego,
            DiegoJumpTrial = diegoJumpTrial,
            DiegoPlayPack = diegoPlayPack,
            PlayFairgroundsGame = playGame,
            CloseFairgroundsGame = closeGame,
            FairgroundsRounds = rounds,
            SorceryHudReference = sorceryHudReference,
            RecoverSorcery = recoverSorcery,
            SorcerySwapCount = sorcerySwapCount
        };
    }

    internal static async Task<int> RunAsync(string[] args, TextWriter error, CancellationToken token = default,
        MaelstromCliRuntime? runtime = null, string? defaultDataRoot = null)
    {
        FileStream? output = null;
        try
        {
            string? envRoot = Environment.GetEnvironmentVariable("MAELSTROM_DATA_ROOT");
            string resolvedDefaultRoot = defaultDataRoot
                ?? (!string.IsNullOrWhiteSpace(envRoot)
                    ? Path.GetFullPath(envRoot)
                    : WorkshopHost.DataRoot(AppContext.BaseDirectory));
            var options = Parse(args, resolvedDefaultRoot);
            var patchInstall = options.Command == "patch-history" ? W101PatchHistory.FindInstall() : null;
            if (patchInstall is not null) W101PatchHistory.RequireExternalOutput(patchInstall, options.Output);
            // Reserve the result before doing anything when --output is given. Never overwrite user data or a prior report.
            if (!string.IsNullOrWhiteSpace(options.Output))
                output = new FileStream(options.Output, FileMode.CreateNew, FileAccess.Write, FileShare.Read);
            runtime ??= new(GameWindows.List, CheckAsync, WinAPI.GetForegroundWindow);
            object result;
            int exit = 0;

            if (options.Command == "help" && string.IsNullOrWhiteSpace(options.Output))
            {
                Console.WriteLine(FormatQuickHelp());
                return 0;
            }
            if (options.Command == "preflight")
            {
                string preflightRoot = options.Workspace
                    ?? ToolIntegrationService.FindWorkspace(Environment.CurrentDirectory)
                    ?? ToolIntegrationService.FindWorkspace(AppContext.BaseDirectory)
                    ?? AppContext.BaseDirectory;
                var report = W101LiveQualificationHarness.RunPreflight(preflightRoot);
                result = new { schemaVersion = 1, command = options.Command, report };
                exit = report.ReadyForLiveQualification ? 0 : 2;
            }
            else if (options.Command is "lifecycle" or "record-start" or "record-stop" or "account-schedule-status" or "account-schedule")
            {
                string deckCommand = options.Command switch
                {
                    "lifecycle" => "lifecycle",
                    "record-start" or "record-stop" => "record-session",
                    "account-schedule-status" => "account-schedule-status",
                    "account-schedule" => "account-schedule",
                    _ => options.Command,
                };
                object deckArgs = options.Command switch
                {
                    "record-start" => new
                    {
                        path = options.RecordPath ?? Path.Combine(
                            options.DataRoot, "recordings", $"live-analysis-{DateTimeOffset.UtcNow:yyyyMMdd-HHmmss}.jsonl"),
                    },
                    "record-stop" => new { path = (string?)null },
                    "account-schedule-status" => BuildAccountScheduleArguments(options, includeRunOptions: false),
                    "account-schedule" => BuildAccountScheduleArguments(options, includeRunOptions: true),
                    _ => new { },
                };
                var reqBytes = JsonSerializer.SerializeToUtf8Bytes(new { command = deckCommand, arguments = deckArgs }, JobDeckRules.Json);
                var reply = await Maelstrom.DeckApi.JobDeckWire.CallAsync(options.DataRoot, reqBytes, token).ConfigureAwait(false);
                result = new { schemaVersion = 1, command = options.Command, reply };
                exit = reply.TryGetProperty("ok", out var okEl) && okEl.GetBoolean() ? 0 : 2;
            }
            else if (options.Command == "recover-input")
            {
                var recovery = await CliInputRecovery.RunAsync(token).ConfigureAwait(false);
                result = new { schemaVersion = 1, command = options.Command, recovery };
                exit = recovery.Stage == RecoveryFlowStage.Restored ? 0 : 2;
            }
            else if (patchInstall is not null)
                result = new { schemaVersion = 1, command = options.Command, report = W101PatchHistory.Record(patchInstall, options.DataRoot, token) };
            else if (options.Command == "help")
                result = new { schemaVersion = 1, command = "help", commands = Commands, required = "--output <new-report.json>",
                    patchHistory = "patch-history compares the detected installation with its last local snapshot and saves allowlisted video settings. It opens no client.",
                    check = "wizwalker-check --workspace <repo> --window <handle> --process-id <pid> --started-utc-ticks <ticks> --enable-client-observation [--stop-file <path>]",
                    watch = "wizwalker-watch uses the same identity/opt-in options; default 15 seconds/32 observations. Optional --duration-seconds 1..60, at most 128 serial observations under one control lease.",
                    uiTree = "ui-tree-watch also requires --enable-ui-tree; uses one scoped root-window hook with verified restoration. Staggered loading/UI reads, no inputs, default 15 seconds, maximum 60. Optional --include-quest-context reads only known objective/dialogue fields and the advance control. --include-combat-context adds bounded source-layout card/participant/duel candidates, raw layout rectangles and a combat-readiness report. Selection, geometry, input response and battle outcomes remain unqualified. Neither option sends inputs. --include-resource-context obtains two UI samples then a serialized stats snapshot; HUD-correlated health/mana/energy current and globe maxima become facts; potion charge/capacity require PotionButton agreement. Other named fields remain candidates. Qualified readings also produce resource-facts.json through the shared registry projection. --include-dance-entry-context exports structural PetGameTracks candidates only, never click or selection qualification.",
                    primitive = "primitive --action <id> runs one entry of <workspace>/games/w101/primitives.json: observation, UI-tree and module-action opt-ins plus window identity or --auto-attach-w101; an owned reading must show the entry's required states, then one addressed 40 ms key pulse after the visible countdown, then a fresh reading must show at least one of its expected state changes.",
                    interactOnce = "interact-once --prompt <exact title> uses the window identity, observation and module-action opt-ins, visible countdown, one addressed X pulse and a fresh follow-up reading.",
                    fairgroundsVisit = "fairgrounds-visit requires exact window identity and the observation, UI-tree and module-action opt-ins. The default opens and dismisses the selector and verifies native Idle. Conjuration supports --capture-conjuration, --conjuration-match-profile, --conjuration-quick-refill, and --conjuration-play-all. Either Conjuration play mode accepts --conjuration-stop-level 2 through 5. Potion Motion supports --capture-potion-motion with an optional --potion-motion-one-drag or --potion-motion-play-all. --capture-dueling-diego and --capture-sorcery-stones <calibrated HUD reference> record one opening board and dismiss the panels. --inspect-fairgrounds-game accepts sorcery-stones, choo-choo-zoo, doodle-doug, skull-riders, or hot-shots, records the instructions, and dismisses them without pressing Play. --inspect-sorcery-stones remains an alias. Optional --activate-when-quiet true requests foreground before the countdown.",
                    fairgroundsNoLimit = "Add --no-limit to --potion-motion-play-all or --conjuration-play-all for one game without a host play deadline. The stop file and takeover controls still apply.",
                    guidedDiego = "--start-guided-dueling-diego verifies a playable board and releases control to the player. After manual play, --finish-guided-dueling-diego uses the same data root and game identity to close a verified result and restore native Idle.",
                    diegoJumpTrial = "--diego-jump-trial verifies the opening board, attempts one stationary jump on the calibrated layout, checks landing, and returns to native Idle.",
                    diegoPlay = "--play-dueling-diego <pack.json> plays with a calibrated local sprite pack until a verified result is visible.",
                    fairgroundsPlay = "--play-fairgrounds-game <sorcery-stones|choo-choo-zoo|doodle-doug|skull-riders|hot-shots> uses the shared panel wrapper: verified tile, PLAY!, then the game's play loop (Skull Riders) or board capture (others), then close or continue and restore native Idle. A board left open is closed first.", skullRidersPlay = "--play-skull-riders presses Play, flies with timed Up taps, faces and fires at level enemies on the calibrated 2544x1372 layout until the game-over panel covers the arena, then closes the game and restores native Idle.",
                    sorceryRecovery = "--recover-sorcery-stones <calibrated HUD reference> verifies and closes the current Sorcery Stones panel or returns from the sigil to native Idle.",
                    sorcerySwap = "Add --sorcery-stones-swaps <1–36> to a Bastion capture visit to verify consecutive board clears before exiting. Score changes are reported separately. The one-swap and two-swaps options remain available.",
                    moduleObserve = "module-observe requires selected identity, --enable-client-observation and --enable-ui-tree. One UI-tree reading followed by current game-only capture and local OCR; no input or navigation. Records candidate prompt, menu controls and cleanup evidence without qualifying gameplay.",
                    autoAttach = "Read-only wizwalker-check, wizwalker-watch, ui-tree-watch and facts-watch refresh the desktop window list by default when no identity is supplied. Run these from the interactive desktop. An empty desktop inventory leaves availability unknown. module-observe, primitive and idle-cycle accept --auto-attach-w101. Each invocation selects one visible Wizard101 window and pins its exact process identity. Missing or ambiguous windows return exit 2 before client access.",
                    idleCycle = "idle-cycle additionally requires --enable-module-actions and W101 foreground. --cycle-mode round-trip (default) wakes from verified Idle, returns to Idle and checks again under the same owner. A fresh Options view can admit one additional Idle click. wake leaves Idle and closes Options; idle enters or verifies Idle and checks again. Loading pauses and takeover stops. No movement, purchases or quest progression.",
                    navigationProbe = "For one measured W use --key W-background or W-foreground, with --pulse-ms 1..150. navigation-probe requires the same observation/action opt-ins, --key W|A|D and --pulse-ms 1..300. One explicitly selected teaching pulse with before/after evidence; no automatic pathfinding or arrival claim. W101 must be foreground, awake and outside menus/dialogue/loading.",
                    navigationVisit = "navigation-visit owns wake, one teaching pulse and return to Idle within 85 seconds. W101 must already be foreground in native Idle. No route arrival is inferred.",
                    idleRecovery = "navigation-visit: --idle-retries 0..2 (default 2), --resume-after-quiet true|false (default false), --quiet-seconds 2..10 (default 2). Retries use fresh Idle observations within 40 seconds. Quiet recovery resumes only cleanup, never gameplay. Escape, cancellation and uncertain cleanup stop input.",
                    conversation = "quest-conversation requires all three observation opt-ins, --enable-quest-actions and --selection <json>. Up to 12 selected dialogue pages by default, 60 seconds; changed pages required between Space pulses; verify a new objective after closing. Stops on desktop activity. No navigation, combat or Idle cleanup.",
                    factsWatch = "facts-watch requires exact window identity, --enable-client-observation and --enable-ui-tree; it runs bounded 5-second observation cycles under the same scheduler/lease and publishes only candidate facts. No input or actions are dispatched.",
                    manualCapture = "manual-capture requires exact window identity and --output; starts a persistent nonactivating overlay with Play/Pause/Stop hotkeys (Ctrl+Alt+P/S/R/Q). NORMAL is default; --safe-mode disables automatic resume. Bounded by --duration-seconds 1..60 or a fresh --stop-file. The host never dispatches game input; the pure gate requires quiet+countdown+verification and explicit pause/stop is never auto-cleared.",
                    note = "No window activation. Observation commands send no input; the separately enabled quest-conversation can advance the selected quest. Existing scheduler/control lease. Exit 0 completed, 2 run not completed, 3 cancelled, 1 command/setup error." };
            else if (options.Command == "windows")
                {
                    var windows = GameWindows.DescribeAll(runtime.Windows, runtime.ForegroundHandle);
                    if (windows.Length == 0)
                        windows = GameWindows.DescribeAll(runtime.Windows, runtime.ForegroundHandle);
                    result = new { schemaVersion = 1, command = "windows", windows,
                        desktopStatus = windows.Length == 0 ? "interactive-desktop-unverified" : "windows-enumerated" };
                }
            else if (options.Command == "status")
                result = new { schemaVersion = 1, command = "status", dataRoot = options.DataRoot, runs = OperationScheduler.History(options.DataRoot),
                    note = "Saved receipts only; status does not acquire control or clear recovery." };
            else if (options.Command == "mcp")
                result = new { schemaVersion = 1, command = "mcp", serverScript = "tools/maelstrom_mcp_server.py", protocol = "JSON-RPC 2.0", transport = "stdio",
                    tools = new[] { "list_game_workspaces", "get_w101_policy_state", "validate_routine_graph", "evaluate_combat_damage", "solve_potion_motion_grid", "plan_combat_turn", "compile_macro_demonstration", "maelstrom_get_capability_catalog",
                        "maelstrom_get_session_telemetry", "maelstrom_inspect_routine_deck", "maelstrom_deal_job_card", "maelstrom_step_deck_loop", "maelstrom_deck_command" },
                    launcher = "Launch Maelstrom MCP.cmd" };
            else if (options.Command == "facts-watch")
            {
                token.ThrowIfCancellationRequested();
                if (options.StopFile != null && File.Exists(options.StopFile)) throw new OperationCanceledException();
                var window = ReadCurrentWindow(options);
                var target = WizwalkerTarget.FromWindow(window);
                await using var scheduler = new OperationScheduler(options.DataRoot);
                var launch = WizwalkerLaunch.FromWorkspace(options.Workspace!) with
                { Worker = Path.Combine(options.Workspace!, "tools", "w101_ui_tree.py") };
                var store = new W101FactsStore(W101FactsMapper.ProposedFacts);
                W101BackgroundFacts.ReplaceStore(store);
                var cycle = W101FactsCycle.Create(scheduler, target, launch, options.IncludePoseContext);
                var session = new W101FactsSession(cycle,
                    () => GameWindows.IsCurrent(window) ? (true, "") : (false, "target-changed"),
                    () => GameInputLease.Current?.RecoveryRequired == true,
                    maximumCycles: Math.Max(1, options.DurationSeconds / W101FactsCycle.CycleSeconds));
                var cycles = Math.Max(1, options.DurationSeconds / W101FactsCycle.CycleSeconds);
                var reason = await session.RunAsync(store, token).ConfigureAwait(false);
                var facts = store.Snapshot(DateTime.UtcNow.Ticks);
                result = new { schemaVersion = 1, command = options.Command, reason,
                    target = new { handle = window.Handle.ToInt64(), window.ProcessId, window.StartedUtcTicks, window.ProcessName },
                    cycles, facts,
                    note = "Read-only facts from the pinned observer under the shared owner. Candidate values are not action authority." };
                exit = reason == "cancelled" ? 3 : reason.StartsWith("cycle-budget", StringComparison.Ordinal) ? 0 : 2;
            }
            else if (options.Command == "facts-subscribe")
            {
                token.ThrowIfCancellationRequested();
                if (options.StopFile != null && File.Exists(options.StopFile)) throw new OperationCanceledException();
                var searchRoots = new[]
                {
                    options.DataRoot,
                    Path.Combine(options.Workspace ?? Directory.GetCurrentDirectory(), ".local")
                };
                var streamDir = options.StreamDir ?? W101ObservationSubscriber.DiscoverActiveStreams(searchRoots).FirstOrDefault();
                if (string.IsNullOrWhiteSpace(streamDir) || !Directory.Exists(streamDir))
                {
                    result = new { schemaVersion = 1, command = options.Command, reason = "no-active-stream",
                        searchedRoots = searchRoots, note = "No ui-observations.jsonl stream found. Zero game contact." };
                    exit = 2;
                }
                else
                {
                    var subscriberRoot = Path.Combine(Path.GetTempPath(), "maelstrom-sub-" + Guid.NewGuid().ToString("N"));
                    await using var scheduler = new OperationScheduler(subscriberRoot, Path.Combine(subscriberRoot, "locks"));
                    await using var host = new JobDeckHost(subscriberRoot, scheduler);
                    var subscriber = new W101ObservationSubscriber(streamDir);
                    var events = new List<StructuredObservationEvent>();
                    using var watchCts = CancellationTokenSource.CreateLinkedTokenSource(token);
                    watchCts.CancelAfter(TimeSpan.FromSeconds(options.DurationSeconds));
                    var reason = "duration-limit";
                    try
                    {
                        await subscriber.WatchAsync(batch =>
                        {
                            events.AddRange(batch);
                            if (options.StopFile != null && File.Exists(options.StopFile))
                            {
                                reason = "cancelled";
                                watchCts.Cancel();
                            }
                        }, host, options.LogJsonl, watchCts.Token).ConfigureAwait(false);
                    }
                    catch (OperationCanceledException) when (!token.IsCancellationRequested)
                    {
                        if (options.StopFile != null && File.Exists(options.StopFile))
                            reason = "cancelled";
                    }
                    if (Directory.Exists(subscriberRoot)) try { Directory.Delete(subscriberRoot, true); } catch { }
                    var latestFacts = events.LastOrDefault(e => e.Facts is not null)?.Facts;
                    result = new
                    {
                        schemaVersion = 1,
                        command = options.Command,
                        reason,
                        streamDirectory = streamDir,
                        structuredLogPath = options.LogJsonl,
                        eventsCount = events.Count,
                        loadingSamples = subscriber.LoadingSamples,
                        treeSamples = subscriber.TreeSamples,
                        latestLoading = subscriber.LatestLoading,
                        latestFacts,
                        events,
                        note = "Lock-free read-only subscriber attached to ui-observations.jsonl; zero game contact and zero scheduler.lock contention."
                    };
                    exit = reason == "cancelled" ? 3 : 0;
                }
            }
            else if (options.Command == "manual-capture")
            {
                token.ThrowIfCancellationRequested();
                var selected = ReadCurrentWindow(options);
                if (options.StopFile != null && File.Exists(options.StopFile)) throw new OperationCanceledException();
                var mode = options.SafeMode ? ManualCaptureMode.Safe : ManualCaptureMode.Normal;
                var timeline = options.CaptureSession == null ? null :
                    new ManualCaptureTimeline(options.CaptureSession, DateTime.UtcNow.Ticks, options.Workspace);
                await using var host = await ManualCaptureHost.StartAsync(selected, mode, token).ConfigureAwait(false);
                timeline?.Add(host.Snapshot, DateTime.UtcNow.Ticks);
                var deadline = DateTime.UtcNow.AddSeconds(options.DurationSeconds);
                var reason = "duration-limit";
                while (!token.IsCancellationRequested && DateTime.UtcNow < deadline &&
                       !(options.StopFile != null && File.Exists(options.StopFile)))
                {
                    await Task.Delay(100, token).ConfigureAwait(false);
                    timeline?.Add(host.Snapshot, DateTime.UtcNow.Ticks);
                }
                timeline?.Write();
                if (token.IsCancellationRequested) reason = "cancelled";
                else if (options.StopFile != null && File.Exists(options.StopFile)) reason = "stop-file";
                var snapshot = host.Snapshot;
                result = new { schemaVersion = 1, command = options.Command, mode = mode.ToString(), reason,
                    target = new { handle = selected.Handle.ToInt64(), processId = selected.ProcessId, startedUtcTicks = selected.StartedUtcTicks, processName = selected.ProcessName },
                    hotkeysRegistered = host.RegisteredHotkeys, snapshot,
                    note = "Manual capture only. No game input dispatched; explicit pause/stop is never auto-cleared." };
                exit = reason == "cancelled" ? 3 : 0;
            }
            else
            {
                token.ThrowIfCancellationRequested();
                if (options.StopFile != null && File.Exists(options.StopFile)) throw new OperationCanceledException();
                var inventory = options.AutoAttachW101 ? runtime.Windows() : [];
                var matches = FindWindows(inventory);
                if (options.AutoAttachW101 && matches.Length == 0)
                {
                    inventory = runtime.Windows();
                    matches = FindWindows(inventory);
                }
                if (options.AutoAttachW101 && matches.Length != 1)
                {
                    exit = 2;
                    result = new { schemaVersion = 1, command = options.Command, status = matches.Length == 0 ? "waiting-for-window" : "ambiguous-window",
                        desktopStatus = inventory.Count == 0 ? "interactive-desktop-unverified" : "windows-enumerated" };
                }
                else
                {
                    var attached = options.AutoAttachW101 ? matches[0] : null;
                    if (attached != null)
                        options = options with { Handle = attached.Handle.ToInt64(), ProcessId = attached.ProcessId, StartedUtcTicks = attached.StartedUtcTicks };
                    token.ThrowIfCancellationRequested();
                    if (options.StopFile != null && File.Exists(options.StopFile)) throw new OperationCanceledException();
                    var receipt = await runtime.Check(options, token).ConfigureAwait(false);
                    exit = receipt.State == OperationState.Completed ? 0 : receipt.State == OperationState.Cancelled ? 3 : 2;
                    result = attached == null ? new { schemaVersion = 1, command = options.Command, receipt }
                        : new { schemaVersion = 1, command = options.Command, attachment = GameWindows.Describe(attached), receipt };
                }
            }

            if (output is not null)
            {
                await JsonSerializer.SerializeAsync(output, result, Json).ConfigureAwait(false);
                await output.FlushAsync().ConfigureAwait(false);
            }
            else
            {
                Console.WriteLine(JsonSerializer.Serialize(result, Json));
            }
            return exit;
        }
        catch (Exception ex)
        {
            var cancelled = ex is OperationCanceledException;
            var message = cancelled ? "Stopped before starting a client check." : ex.Message;
            if (output != null)
            {
                try
                {
                    output.SetLength(0); output.Position = 0;
                    await JsonSerializer.SerializeAsync(output, new { schemaVersion = 1, status = cancelled ? "cancelled" : "command-error", message }, Json).ConfigureAwait(false);
                    await output.FlushAsync().ConfigureAwait(false);
                }
                catch (IOException) { /* Retain the failure exit even if report storage fails. */ }
            }
            await error.WriteLineAsync(message).ConfigureAwait(false);
            return cancelled ? 3 : 1;
        }
        finally { if (output != null) await output.DisposeAsync().ConfigureAwait(false); }
    }

    private static GameWindow[] FindWindows(IReadOnlyList<GameWindow> windows) => windows
        .Where(w => w.ProcessName == "WizardGraphicalClient" && w.Handle != 0 && w.ProcessId > 0 && w.StartedUtcTicks > 0)
        .Take(2).ToArray();

    internal static bool HasGuidedDiegoHandoff(IEnumerable<OperationReceipt> history, WizwalkerTarget target, DateTime now)
    {
        var targetKey = $"pid-{target.ProcessId}-start-{target.StartedUtcTicks}";
        var latest = history.Where(run => run.Request.WritesGame && run.Request.Target == targetKey &&
            !(run.Request.Version == "dueling-diego-guided-finish-v1" && run.State == OperationState.Failed))
            .OrderByDescending(run => run.UpdatedUtc).FirstOrDefault();
        return latest is { SchemaVersion: 1, State: OperationState.Completed,
            Request: { Operation: W101FairgroundsVisit.Id, Version: "dueling-diego-guided-start-v1" } } &&
            latest.UpdatedUtc <= now;
    }

    private static GameWindow ReadCurrentWindow(MaelstromCliOptions options) =>
        GameWindows.RefreshW101Attachment((nint)options.Handle, options.ProcessId, options.StartedUtcTicks, GameWindows.Read, GameWindows.List)
        ?? throw new InvalidOperationException("No unique current window belongs to the selected Wizard101 process. Maelstrom refreshed the list without opening a client.");

    private static async Task<OperationReceipt> CheckAsync(MaelstromCliOptions options, CancellationToken token)
    {
        var window = ReadCurrentWindow(options);
        var target = WizwalkerTarget.FromWindow(window);
        // Same durable scheduler and shared per-user control lease as the GUI.
        // If the GUI owns this data root, the scheduler refuses a second controller.
        await using var scheduler = new OperationScheduler(options.DataRoot);
        token.ThrowIfCancellationRequested();
        if (options.Command == "quest-journal")
        {
            var prepared = W101QuestJournalVisit.Prepare(target, options.SelectionPath!, options.ModuleActions, options.RecoverQuestRead);
            var journal = scheduler.Submit(prepared.Request, prepared.Execute);
            using var cancelled = token.Register(journal.Cancel);
            while (!journal.Completion.IsCompleted)
            {
                if (options.StopFile != null && File.Exists(options.StopFile)) journal.Cancel();
                await Task.WhenAny(journal.Completion, Task.Delay(100)).ConfigureAwait(false);
            }
            return await journal.Completion.ConfigureAwait(false);
        }
        var launch = WizwalkerLaunch.FromWorkspace(options.Workspace!);

        if (options.Command is "world-gate-inspect" or "world-gate-close" or "world-gate-travel-current" or "travel-card" or "character-home" or "character-frame" or "character-verify" or "character-enter" or "character-roster" or "character-inspect" or "idle-cycle" or "navigation-probe" or "navigation-visit" or "interact-once" or "fairgrounds-visit" or "primitive")
        {
            if (options.GuidedDiego == FairgroundsGuidedPhase.Finish &&
                !HasGuidedDiegoHandoff(OperationScheduler.History(options.DataRoot), target, DateTime.UtcNow))
                throw new InvalidOperationException("Finishing guided Diego requires an open handoff for this game process in the same data root.");
            var moduleLaunch = launch with { Worker = Path.Combine(options.Workspace!, "tools", "w101_ui_tree.py") };
            var prepared = options.Command switch
            {
                "character-home" => W101CharacterOperation.PrepareHome(new(target, true), moduleLaunch, options.ModuleActions, options.SelectionPath!),
                "character-frame" => W101CharacterOperation.PrepareFrame(new(target, true), moduleLaunch, options.ModuleActions),
                "character-verify" => W101CharacterOperation.PrepareVerify(new(target, true), moduleLaunch, options.ModuleActions),
                "character-enter" => W101CharacterOperation.PrepareRoster(new(target, true), moduleLaunch, options.ModuleActions, options.SelectionPath!, true),
                "character-roster" => W101CharacterOperation.PrepareRoster(new(target, true), moduleLaunch, options.ModuleActions, options.SelectionPath!),
                "travel-card" => W101TravelCard.Prepare(new(target, true), moduleLaunch, options.ModuleActions, W101TravelCard.Load(options.SelectionPath!)),
                "world-gate-travel-current" => W101WorldGateVisit.Prepare(new(target, true), moduleLaunch, options.ModuleActions, travelCurrent: true),
                "world-gate-close" => W101WorldGateVisit.Prepare(new(target, true), moduleLaunch, options.ModuleActions, closeOnly: true),
                "world-gate-inspect" => W101WorldGateVisit.Prepare(new(target, true), moduleLaunch, options.ModuleActions),
                "character-inspect" => W101CharacterOperation.Prepare(new(target, true), moduleLaunch, options.ModuleActions, options.SelectionPath!),
                "interact-once" => W101InteractOnce.Prepare(new(target, true), moduleLaunch, options.ModuleActions, options.PromptTitle!),
                "primitive" => W101PrimitiveOperation.Prepare(new(target, true), moduleLaunch, options.ModuleActions,
                    W101PrimitiveCatalog.Find(W101PrimitiveCatalog.Load(W101PrimitiveCatalog.DefaultPath(options.Workspace!)), options.PrimitiveAction!)),
                "fairgrounds-visit" => W101FairgroundsRuntime.Prepare(new(target, true), moduleLaunch, options.ModuleActions,
                    options.VisitPolicy?.ActivateWhenQuiet == true, options.CaptureConjuration, options.ConjurationMatchProfile,
                    options.ConjurationMatchProfile is null ? null : Path.Combine(options.Workspace!, "target", "release", "maelstrom_reflex.dll"),
                    options.ConjurationPlayAll, options.ConjurationQuickRefill, options.CapturePotionMotion, options.PotionMotionOneDrag,
                    options.PotionMotionPlayAll, options.CaptureDuelingDiego, conjurationStopLevel: options.ConjurationStopLevel,
                    inspectGame: options.InspectedFairgroundsGame, noLimit: options.NoLimit,
                    sorceryHudReference: options.SorceryHudReference, recoverSorcery: options.RecoverSorcery,
                    sorcerySwapCount: options.SorcerySwapCount, guidedDiego: options.GuidedDiego, diegoJumpTrial: options.DiegoJumpTrial,
                    diegoPlayPack: options.DiegoPlayPack, playGame: options.PlayFairgroundsGame, closeOnly: options.CloseFairgroundsGame, rounds: options.FairgroundsRounds),
                "idle-cycle" => W101IdleCycleOperation.Prepare(new(target, true), moduleLaunch, options.ModuleActions, mode: options.CycleMode, activateWhenQuiet: options.VisitPolicy?.ActivateWhenQuiet == true),
                "navigation-visit" => W101NavigationVisit.Prepare(new(target, true), moduleLaunch, options.ModuleActions, options.NavigationKey!, options.PulseMs, policy: options.VisitPolicy, measurePose: options.IncludePoseContext, waypointDistance: options.WaypointDistance, feedbackWaypoint: options.FeedbackWaypoint, assistedHold: options.AssistedHold, walkUntilLoading: options.WalkUntilLoading, untilInteraction: options.UntilInteraction, headingRadians: options.HeadingRadians,
                    persistentEmulation: AppPreferences.Load(options.DataRoot).W101PlayerEmulation),
                _ => W101NavigationProbe.Prepare(new(target, true), moduleLaunch, options.ModuleActions, options.NavigationKey!, options.PulseMs)
            };
            if (options.Command == "fairgrounds-visit" && options.VisitPolicy?.ActivateWhenQuiet != true)
            {
                var focusReport = options.Output + ".focus.json";
                if (string.Equals(options.StopFile, focusReport, StringComparison.OrdinalIgnoreCase) || File.Exists(focusReport))
                    throw new InvalidOperationException("The Fairgrounds focus status requires a new path distinct from the stop file.");
                if (!await WaitForFairgroundsFocusAsync(target.Window, options.StopFile, focusReport, token).ConfigureAwait(false))
                    return new(prepared.Request, OperationState.Cancelled, DateTime.UtcNow,
                        "Fairgrounds visit cancelled before focus was available.", [focusReport]);
            }
            var cycle = scheduler.Submit(prepared.Request, prepared.Execute);
            using var cancelled = token.Register(cycle.Cancel);
            while (!cycle.Completion.IsCompleted)
            {
                if (options.StopFile != null && File.Exists(options.StopFile)) cycle.Cancel();
                await Task.WhenAny(cycle.Completion, Task.Delay(100)).ConfigureAwait(false);
            }
            return await cycle.Completion.ConfigureAwait(false);
        }

        var ticket = options.Command switch
        {
            "module-observe" => W101ModuleProbe.Submit(scheduler, new(target, true),
                launch with { Worker = Path.Combine(options.Workspace!, "tools", "w101_ui_tree.py") }),
            "quest-conversation" => W101QuestConversationOperation.Submit(scheduler, new(target, true),
                launch with { Worker = Path.Combine(options.Workspace!, "tools", "w101_ui_tree.py") }, options.SelectionPath!, options.QuestActions),
            "ui-tree-watch" => W101UiTreeOperation.Submit(scheduler, new(target, true),
                launch with { Worker = Path.Combine(options.Workspace!, "tools", "w101_ui_tree.py") },
                uiTreeEnabled: true, durationSeconds: options.DurationSeconds, includeQuestContext: options.IncludeQuestContext, includeCombatContext: options.IncludeCombatContext, includePoseContext: options.IncludePoseContext, includeResourceContext: options.IncludeResourceContext, includeDanceEntryContext: options.IncludeDanceEntryContext, movingPoseSeconds: options.MovingPoseSeconds),
            "wizwalker-watch" => WizwalkerLoadingWatch.Submit(scheduler, new(target, true), launch, durationSeconds: options.DurationSeconds),
            _ => WizwalkerOperation.Submit(scheduler, new(target, true), launch)
        };
        using var registration = token.Register(ticket.Cancel);
        while (!ticket.Completion.IsCompleted)
        {
            if (options.StopFile != null && File.Exists(options.StopFile)) ticket.Cancel();
            await Task.WhenAny(ticket.Completion, Task.Delay(100)).ConfigureAwait(false);
        }
        return await ticket.Completion.ConfigureAwait(false);
    }

    private static async Task<bool> WaitForFairgroundsFocusAsync(GameWindow target, string? stopFile,
        string focusReport, CancellationToken token)
    {
        const string pending = "Please return focus to Wizard101 so Maelstrom can start.";
        bool announced = false;
        double? quietSince = null;
        while (stopFile is null || !File.Exists(stopFile))
        {
            token.ThrowIfCancellationRequested();
            if (!GameWindows.IsCurrent(target))
                throw new InvalidOperationException("The pending Wizard101 window closed or changed.");
            if (W101ControlScope.TargetHasFocus(target) && !DesktopActivityMonitor.AnyKeyHeld(true))
            {
                var now = FrameTimeline.TimestampMs();
                quietSince ??= now;
                if (now - quietSince >= 500)
                {
                    GameExperiments.WriteAtomic(focusReport, new { state = "focused", message = "Wizard101 focus confirmed. Preparing countdown." });
                    return true;
                }
            }
            else
            {
                quietSince = null;
                if (!announced)
                {
                    GameExperiments.WriteAtomic(focusReport, new { state = "waiting-for-focus", message = pending });
                    announced = true;
                }
            }
            await Task.Delay(150, token).ConfigureAwait(false);
        }
        GameExperiments.WriteAtomic(focusReport, new { state = "cancelled", message = "Stopped before Wizard101 focus returned." });
        return false;
    }
}
