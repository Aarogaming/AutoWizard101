using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

/// <summary>Code-owned adapter and readiness evaluator; saved cards cannot supply either.</summary>
internal sealed record W101ModuleCardAdapter(
    Func<string, JobCardSpec, JobFacts?, PreparedDeckJob> Prepare,
    Func<string, JobCardSpec, JobFacts?, string?> Readiness);

/// <summary>Trusted adapters only. A catalog entry is not live qualification.
/// The collection includes future cards so users can prepare configurations,
/// but those cards cannot enter an input path until an adapter is registered.</summary>
internal static class JobDeckRoutines
{
    internal const string FairgroundsPrefix = "w101.minigame.";

    internal static string PotionMotionMode(JobCardSpec card) =>
        card.Settings?.GetValueOrDefault("refillMode") ?? "full-game";

    internal static string RoutinePlayMode(JobCardSpec card) => card.Settings?.GetValueOrDefault("mode") ?? "instructions";

    internal static int RoutinePlayRounds(JobCardSpec card) =>
        int.TryParse(card.Settings?.GetValueOrDefault("rounds", "1") ?? "1", out var rounds) && rounds is >= 1 and <= 5
            ? rounds : throw new InvalidDataException("Rounds must be 1–5.");

    internal static int? PotionMotionTimeout(JobCardSpec card)
    {
        var configured = card.Settings?.GetValueOrDefault("timeoutSeconds");
        if (string.IsNullOrWhiteSpace(configured)) return null;
        if (!int.TryParse(configured, out var seconds) || seconds is < 30 or > 300)
            throw new InvalidDataException("Timeout must be 30–300 seconds when set.");
        return seconds;
    }

    internal static W101FairgroundsGame? FairgroundsGame(JobCardSpec card)
    {
        if (!card.RoutineId.StartsWith(FairgroundsPrefix, StringComparison.Ordinal)) return null;
        var id = card.RoutineId[FairgroundsPrefix.Length..];
        return id switch
        {
            "conjuration" => W101FairgroundsGame.Conjuration,
            "potion-motion" => W101FairgroundsGame.PotionMotion,
            "dueling-diego" => W101FairgroundsGame.DuelingDiego,
            _ => W101FairgroundsGame.ForInspection(id)
        };
    }

    internal static JobRoutine[] Create(Func<JobCardSpec, JobFacts?, PreparedDeckJob>? quest = null,
        W101ModuleCardAdapter? w101Modules = null, Func<JobCardSpec, JobFacts?, PreparedDeckJob>? travel = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? dance = null, Func<JobCardSpec, JobFacts?, string?>? danceBlock = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? battle = null, Func<JobCardSpec, JobFacts?, string?>? battleBlock = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? fairgrounds = null, Func<JobCardSpec, JobFacts?, string?>? fairgroundsBlock = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? potions = null, Func<JobCardSpec, JobFacts?, string?>? potionsBlock = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? inventory = null, Func<JobCardSpec, JobFacts?, string?>? inventoryBlock = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? farming = null, Func<JobCardSpec, JobFacts?, string?>? farmingBlock = null,
        Func<WizwalkerTarget?>? inspectCurrentWizard = null, Func<W101UiTreeResult?>? inspectionEvidence = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? autopilot = null, Func<JobCardSpec, JobFacts?, string?>? autopilotBlock = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? dailyCircuit = null, Func<JobCardSpec, JobFacts?, string?>? dailyCircuitBlock = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? fishing = null, Func<JobCardSpec, JobFacts?, string?>? fishingBlock = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? silverChest = null, Func<JobCardSpec, JobFacts?, string?>? silverChestBlock = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? petGame = null, Func<JobCardSpec, JobFacts?, string?>? petGameBlock = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? unifiedFairgrounds = null, Func<JobCardSpec, JobFacts?, string?>? unifiedFairgroundsBlock = null,
        Func<JobCardSpec, JobFacts?, PreparedDeckJob>? characterSwitch = null, Func<JobCardSpec, JobFacts?, string?>? characterSwitchBlock = null)
    {
        var combatReviewAvailable = File.Exists(W101CombatLogReplay.LocalReviewer);
        var routines = new List<JobRoutine>
        {
            new(new("review.routine", "Replay", "Offline Review", "replay", "*", "Offline replay · no game inputs", true, false,
                [new("graphFile", "Routine file", "file", true), new("sessionFile", "Recorded session", "file", true)],
                "Test a routine against recorded observations and receipts. Success means the saved replay completed, not that a live game was played."),
                _ => { }, PrepareReplay),
            new(new("review.combat", "Combat Review", "Offline Review", "replay", "wizard101",
                combatReviewAvailable ? "Saved combat evidence" : "Requires the local Rust reviewer",
                combatReviewAvailable, false,
                [new("workspace", "Evidence workspace folder", "text", true),
                    new("mode", "Review", "choice:turn,party-hand", false, "turn"),
                    new("castFile", "Turn · cast evidence", "file"), new("openingFile", "Turn · opening hands", "file"),
                    new("followupFile", "Turn · follow-up observation (optional)", "file"),
                    new("handFile", "Party · observed hand and roster", "file"), new("bindingFile", "Party · card positions", "file"),
                    new("globeFile", "Party · visible health", "file")],
                "Review a recorded turn and its opening hands, or match a party hand to its screen evidence for a coach recommendation."),
                ValidateCombatReview, (card, _) =>
                {
                    ValidateCombatReview(card);
                    var settings = card.Settings!;
                    if (settings.GetValueOrDefault("mode") == "party-hand")
                        return W101CombatLogReplay.PrepareParty(settings["workspace"], settings["handFile"], settings["bindingFile"], settings["globeFile"]);
                    var followup = settings.GetValueOrDefault("followupFile");
                    return W101CombatLogReplay.Prepare(settings["workspace"], settings["castFile"], settings["openingFile"],
                        string.IsNullOrWhiteSpace(followup) ? "-" : followup, W101CombatLogReplay.LocalReviewer);
                }),
            new(new("w101.questing", "Quest", "Questing", "quest", "wizard101", "Selected conversation only · navigation and combat pending", quest != null, true,
                [new("mode", "Quest source", "choice:active-objective,selected-conversation", false, "active-objective"),
                    new("selectionFile", "Selected-conversation file (optional)", "file"), new("maxPages", "Conversation page limit", "text", false, "12")],
                "Auto-fill from the active objective, apply your filters, and choose a qualified action. Open conversations can run; navigation, combat and collecting remain pending."),
                card =>
                {
                    if (!int.TryParse(card.Settings?.GetValueOrDefault("maxPages", "12") ?? "12", out var pages) || pages is < 1 or > 16)
                        throw new InvalidDataException("Conversation page limit must be 1–16.");
                    if (QuestMode(card) == "selected-conversation" && string.IsNullOrWhiteSpace(card.Settings?.GetValueOrDefault("selectionFile")))
                        throw new InvalidDataException("Choose a conversation file or use the active objective.");
                }, quest ?? ((_, _) => throw new InvalidOperationException("No quest adapter is connected.")), QuestBlock)
        };
        foreach (var (kind, title, icon) in new[] { ("navigation", "Navigation", "replay"), ("sigil", "Interact / Sigil", "quest"),
            ("menu", "Menu", "cards"), ("auto-idle", "Auto-Idle", "idle") })
        {
            var moduleKind = kind;
            routines.Add(new(new("module." + kind, title + " · Offline", "Shared Modules", icon, "*",
                "Saved module rehearsal only · no game inputs", true, false,
                [new("mode", "Evidence mode", "choice:offline-replay,screen-review", false, "offline-replay"),
                    new("bundleFile", "Module bundle (labelled replay)", "file"), new("sessionFile", "Saved session manifest", "file", true),
                    new("timeoutSeconds", "Review timeout (1–300 seconds)", "text", false, "60")],
                "Rehearse the existing " + kind + " module through the shared scheduler. Completion verifies recorded evidence only; it does not enable live movement or menus."),
                ValidateModuleCard, (card, _) => PrepareModuleCard(card, moduleKind)));
        }
        void ValidateDance(JobCardSpec card)
        {
            _ = W101PetDanceCard.MaximumEnergy(card);
            if (!int.TryParse(card.Settings?.GetValueOrDefault("level", "1") ?? "1", out var level) || level is < 1 or > 5)
                throw new InvalidDataException("Choose Dance level 1–5.");
            if ((card.Settings?.GetValueOrDefault("snacks", "none") ?? "none") != "none")
                throw new InvalidDataException("This visit supports no-feed exit only.");
        }
        routines.Add(new(new("w101.pet.dance", "Pet Dance", "Pet Games", "dance", "wizard101",
            dance is null ? "Preparation only · live visit runtime not connected" : "Test candidate · exact visit evidence required",
            dance is not null, true, [new("level", "Level", "text", false, "1"),
                new("snacks", "Snack policy", "choice:none", false, "none"),
                new("maxEnergy", "Maximum energy for this visit", "text", false, "0")],
            "Play one verified visit through the shared owner, specialist and no-feed Idle exit."),
            ValidateDance, (card, facts) =>
            {
                ValidateDance(card);
                if (danceBlock?.Invoke(card, facts) is { } reason) throw new InvalidOperationException(reason);
                return dance?.Invoke(card, facts) ?? throw new InvalidOperationException("No trusted Dance visit runtime is connected.");
            }, danceBlock));
        void OptionalPetGame(string id, string title, string icon, string description, params JobOption[] options) =>
            routines.Add(new(new(id, title, "Pet Games", icon, "wizard101",
                petGame is null ? "Not connected to the deck · preparation only" : "Unified Pet Pavilion runtime connected · live qualification required",
                petGame is not null, true, options, description),
                _ => { }, (card, facts) =>
                {
                    if (petGameBlock?.Invoke(card, facts) is { } reason) throw new InvalidOperationException(reason);
                    return petGame?.Invoke(card, facts) ?? throw new InvalidOperationException("This card has no qualified deck adapter.");
                }, petGameBlock));
        OptionalPetGame("w101.pet.maze", "Pet Maze", "paw", "Maze training.", new JobOption("snacks", "Snack policy", "choice:none,suggest", false, "none"));
        OptionalPetGame("w101.pet.cannon", "Pet Cannon", "fire", "Cannon training.", new JobOption("snacks", "Snack policy", "choice:none,suggest", false, "none"));
        OptionalPetGame("w101.pet.dropping", "Gobbler Drop", "paw", "Catch the falling food.", new JobOption("snacks", "Snack policy", "choice:none,suggest", false, "none"));
        void FairgroundsCard(W101FairgroundsGame game, string icon, string scope, string description,
            Action<JobCardSpec> validate, params JobOption[] options) =>
            routines.Add(new(new(FairgroundsPrefix + game.Id, game.Name, "Minigames", icon, "wizard101",
                fairgrounds is null ? "Preparation only · live Fairgrounds runtime not connected" : scope,
                fairgrounds is not null, true, options, description), validate, (card, facts) =>
                {
                    validate(card);
                    if (fairgroundsBlock?.Invoke(card, facts) is { } reason) throw new InvalidOperationException(reason);
                    return fairgrounds?.Invoke(card, facts) ?? throw new InvalidOperationException("No trusted Fairgrounds visit runtime is connected.");
                }, fairgroundsBlock));
        foreach (var (game, icon) in new[] { (W101FairgroundsGame.SorceryStones, "stones"),
            (W101FairgroundsGame.HotShots, "fire"), (W101FairgroundsGame.ChooChooZoo, "train") })
            FairgroundsCard(game, icon, "Instructions capture", "Open the named instructions, save evidence, close the panel and verify native Idle.", _ => { });
        // Games with a routine player: instructions capture, or play N rounds through the shared routine graphs
        // (round entry -> player -> rewards -> PLAY! or close -> verified Idle).
        foreach (var (game, icon) in new[] { (W101FairgroundsGame.SkullRiders, "skull"), (W101FairgroundsGame.DoodleDoug, "shovel") })
            FairgroundsCard(game, icon, "Instructions capture or routine play (test candidate)",
                "Capture the instructions, or play 1–5 rounds through the routine graphs; every path ends at verified native Idle.",
                ValidateRoutinePlay, new("mode", "Visit mode", "choice:instructions,play", false, "instructions"),
                new("rounds", "Rounds to play (1–5)", "text", false, "1"));
        FairgroundsCard(W101FairgroundsGame.DuelingDiego, "sword", "Gameplay capture", "Record the opening board and verify the return to native Idle.", _ => { });
        FairgroundsCard(W101FairgroundsGame.Conjuration, "cards", "Preview capture or configured full game",
            "Record a preview or use a selected matcher profile to play. Both modes verify the return to native Idle.", card =>
            {
                var mode = card.Settings?.GetValueOrDefault("mode") ?? "preview";
                if (mode is not ("preview" or "full-game")) throw new InvalidDataException("Choose preview or full-game mode.");
                var profile = card.Settings?.GetValueOrDefault("matchProfile");
                var level = card.Settings?.GetValueOrDefault("stopLevel");
                if (mode == "full-game" && string.IsNullOrWhiteSpace(profile))
                    throw new InvalidDataException("Select a Conjuration matcher profile for Full game.");
                if (!string.IsNullOrWhiteSpace(level) && (mode != "full-game" ||
                    !int.TryParse(level, out var stop) || !W101FairgroundsRuntime.SupportsConjurationStopLevel(stop)))
                    throw new InvalidDataException("A stop level from 2 to 5 requires Full game.");
            }, new("mode", "Visit mode", "choice:preview,full-game", false, "preview"),
            new("matchProfile", "Matcher profile", "file"), new("stopLevel", "Optional stop level (2–5)", "text"));
        void ValidateRoutinePlay(JobCardSpec card)
        {
            if (RoutinePlayMode(card) is not ("instructions" or "play")) throw new InvalidDataException("Choose instructions or play mode.");
            _ = RoutinePlayRounds(card);
        }
        void ValidatePotionMotion(JobCardSpec card)
        {
            var mode = PotionMotionMode(card);
            if (mode is not ("refill-potions" or "target-score" or "full-game"))
                throw new InvalidDataException("Choose refill-potions, target-score or full-game for refill mode.");
            if (!int.TryParse(card.Settings?.GetValueOrDefault("targetScore", "1000") ?? "1000", out var targetScore) || targetScore is < 100 or > 1000000)
                throw new InvalidDataException("Target score must be 100–1,000,000.");
            _ = PotionMotionTimeout(card);
        }
        FairgroundsCard(W101FairgroundsGame.PotionMotion, "potion", "Full game candidate · fresh visit evidence required",
            "Play Potion Motion through its natural result, then verify Rewards, kiosk exit and native Idle. Refill and target-score modes are pending verification.",
            ValidatePotionMotion, new("refillMode", "Visit mode", "choice:full-game,refill-potions,target-score", false, "full-game"),
            new("targetScore", "Target score (100–1,000,000)", "text", false, "1000"),
            new("timeoutSeconds", "Optional test timeout (30–300 seconds)", "text"));
        void BoundModule(string id, string title, string kind, string icon, string description, params JobOption[] options)
        {
            string? Ready(JobCardSpec card, JobFacts? facts) =>
                kind == "native-idle" && (card.Settings?.GetValueOrDefault("method") ?? "native-idle") != "native-idle"
                    ? "Only native Idle entry is bound here; movement methods remain preparation-only."
                    : w101Modules?.Readiness(kind, card, facts) ?? (w101Modules is null ? "No qualified W101 module runtime is connected." : null);
            routines.Add(new(new(id, title, "W101 Operations", icon, "wizard101",
                w101Modules is null ? "W101 binding prepared · live runtime not connected" : "Trusted W101 module adapter · current readiness checks required",
                w101Modules is not null, true, options, description),
                card => ValidateW101ModuleCard(card, kind), (card, facts) =>
                {
                    ValidateW101ModuleCard(card, kind);
                    if (Ready(card, facts) is { } reason) throw new InvalidOperationException(reason);
                    return w101Modules!.Prepare(kind, card, facts);
                }, Ready));
        }
        BoundModule("w101.interact", "Interact", "sigil", "quest", "Interact with the selected verified prompt using X; verify the expected response. No walking or automatic dialogue advancement.",
            new("prompt", "Expected prompt text", "text", true), new("timeoutSeconds", "Time limit (seconds)", "text", false, "30"));
        BoundModule("w101.menu", "Game Menu", "menu", "cards", "Open the recognized game options menu from verified outside context. Arbitrary menu clicks, shops and dialogue are excluded.",
            new("action", "Menu action", "choice:open-menu", false, "open-menu"), new("timeoutSeconds", "Time limit (seconds)", "text", false, "30"));
        BoundModule("w101.auto-idle", "Auto-Idle", "native-idle", "idle", "Enter verified native Idle through the game menu. Wake/resume and automatic between-run scheduling are separate operations.",
            new("method", "Method", "choice:native-idle,spin,step,routine", false, "native-idle"), new("timeoutSeconds", "Time limit (seconds)", "text", false, "30"));
        routines.Add(W101InspectCurrentWizard.Card(inspectCurrentWizard, inspectionEvidence));
        routines.Add(new(new(W101TravelCard.Id, "Travel", "W101 Operations", "replay", "wizard101",
            "Bounded World Gate selection — live qualification required", travel is not null, true,
            [new("destination", "Destination world", "text", true, "Zafaria"),
                new("returnHome", "Return Home afterward", "choice:true,false", false, "true"),
                new("maximumHomeWaitSeconds", "Home cooldown wait limit (seconds)", "text", false, "60"),
                new("maximumPages", "World menu page limit", "text", false, "8"),
                new("captureHomeCooldown", "Observe Home cooldown after return", "choice:true,false", false, "false")],
            "Start at a World Gate. Verify the selected world, travel, optionally wait for Home availability, return and enter Idle. Home return currently requires starting at your house gate."),
            card => W101TravelCard.Options(card), travel ?? ((_, _) => throw new InvalidOperationException("No travel adapter connected."))));
        routines.Add(new(new("w101.character-switch", "Switch Wizard", "W101 Operations", "cards", "wizard101",
            characterSwitch is null ? "Not connected to the deck · preparation only" : "Connected wizard switcher · live verification required",
            characterSwitch is not null, true,
            [new("wizardName", "Exact wizard name", "text", true),
                new("school", "School", "text", true), new("level", "Level", "text", true),
                new("houseProfile", "Wizard house profile", "text", true)],
            "Return to character selection, verify the configured wizard after loading, associate its house profile, and verify native Idle."),
            _ => { }, (card, facts) =>
            {
                if (characterSwitchBlock?.Invoke(card, facts) is { } reason) throw new InvalidOperationException(reason);
                return characterSwitch?.Invoke(card, facts) ?? throw new InvalidOperationException("This card has no qualified deck adapter.");
            }, characterSwitchBlock));
        void RoutineModule(string id, string title, string category, string icon, string description,
            Func<JobCardSpec, JobFacts?, PreparedDeckJob>? adapter, Func<JobCardSpec, JobFacts?, string?>? block,
            params JobOption[] options) =>
            routines.Add(new(new(id, title, category, icon, "wizard101",
                adapter is null ? "Preparation only · live adapter not connected" : "Connected routine · verified receipts required",
                adapter is not null, true, options, description),
                _ => { }, (card, facts) =>
                {
                    if (block?.Invoke(card, facts) is { } reason) throw new InvalidOperationException(reason);
                    return adapter?.Invoke(card, facts) ?? throw new InvalidOperationException($"No trusted runtime connected for {id}.");
                }, block));

        RoutineModule("w101.potions", "Potions", "Maintenance", "potion",
            "Click the HUD potion flask to restore health and mana to full when either falls below the configured threshold. Live qualification required.",
            potions, potionsBlock,
            new("healthThreshold", "Health percent threshold (0-100)", "text", false, "50"),
            new("manaThreshold", "Mana percent threshold (0-100)", "text", false, "50"));
        RoutineModule("w101.inventory", "Inventory", "Maintenance", "cards", "Protected-item selling and restocking; not enabled by this card.",
            inventory, inventoryBlock);
        RoutineModule("w101.farming", "Farming", "Farming", "shovel", "Resource-aware collection and farming. Configure allowed areas and targets.",
            farming, farmingBlock);
        RoutineModule("w101.autopilot", "Whole-Game Autopilot", "Autopilot", "quest",
            "Closed-loop Questing, Auto-Battle, Silver Chests, Fishing, Fairgrounds, Inventory Cleanup, and Safe-Hub Autopilot backed by Rust autopilot.evaluate-tick.",
            autopilot, autopilotBlock,
            new("maxTicks", "Max autopilot ticks (1-128)", "text", false, "16"),
            new("timeoutSeconds", "Autopilot timeout (seconds)", "text", false, "180"),
            new("enableSideActivities", "Enable Silver Chest / Fishing / Fairgrounds", "choice:true,false", false, "true"));
        RoutineModule("w101.daily-circuit", "Multi-Wizard Daily Circuit", "Autopilot", "shovel",
            "Execute multi-wizard UKP Wilt-Revive & shared-bank Amber daily sweep under calibrated garden canary vision.",
            dailyCircuit, dailyCircuitBlock,
            new("requestFile", "Daily circuit JSON request (optional)", "file"),
            new("wiltElderThreshold", "Wilt Elder threshold (0.5-0.98)", "text", false, "0.80"),
            new("timeoutSeconds", "Circuit timeout (seconds)", "text", false, "120"));
        RoutineModule("w101.fishing", "Acoustic Fishing", "Side Activities", "water",
            "Arm hotbar lure, lead-cast on visible fish, strike on <150ms Goertzel WASAPI splash cue, and hard-block Crown Shop prompts.",
            fishing, fishingBlock,
            new("maxFish", "Maximum fish per session (1-30)", "text", false, "4"),
            new("lureEnergyCost", "Lure energy cost", "text", false, "3"),
            new("lureSlotIndex", "Lure hotbar slot (0-9)", "text", false, "0"),
            new("preferredSchool", "Preferred school filter (optional)", "text", false, ""),
            new("timeoutSeconds", "Fishing timeout (seconds)", "text", false, "90"));
        RoutineModule("w101.silver-chest", "Silver Chest Solver", "Side Activities", "cards",
            "Solve Shock-A-Lock circuits and Catch-A-Key silver chests using calibrated live board extraction and Rust chest.solve.",
            silverChest, silverChestBlock,
            new("maxSteps", "Maximum solver steps (1-64)", "text", false, "12"),
            new("maxFailures", "Retry failure cap (1-5)", "text", false, "2"),
            new("timeoutSeconds", "Chest timeout (seconds)", "text", false, "45"));
        RoutineModule("w101.fairgrounds.unified", "Fairgrounds Unified Player", "Autopilot", "cards",
            "Run any of the 8 Fairgrounds mini-games via live calibrated vision + Rust minigame.evaluate with automatic reward dismiss.",
            unifiedFairgrounds, unifiedFairgroundsBlock,
            new("game", "Mini-game", "choice:PotionMotion,Conjuration,SorceryStones,ChooChooZoo,DuelingDiego,DoodleDug,SkullRiders,HotShots", false, "PotionMotion"),
            new("maxSteps", "Maximum steps (1-400)", "text", false, "64"),
            new("timeoutSeconds", "Timeout (seconds)", "text", false, "120"));
        RoutineModule("w101.safe-harbor", "Safe Harbor", "Safety", "shield",
            "Prepare a retreat or a native port to a verified sanctuary before Idle. Runtime qualification pending.",
            null, null,
            new("escapeMethod", "Escape method", "choice:retreat,home,commons", false, "retreat"),
            new("allowHomePort", "Allow teleport home", "choice:true,false", false, "false"),
            new("allowCommonsPort", "Allow teleport Commons", "choice:true,false", false, "false"));
        void ValidateBattle(JobCardSpec card)
        {
            if (!int.TryParse(card.Settings?.GetValueOrDefault("maxTurns", "6") ?? "6", out var turns) || turns is < 1 or > 12)
                throw new InvalidDataException("Maximum turns must be 1–12.");
            if (!int.TryParse(card.Settings?.GetValueOrDefault("timeoutSeconds", "180") ?? "180", out var timeout) || timeout is < 1 or > 600)
                throw new InvalidDataException("Battle timeout must be 1–600 seconds.");
            var mode = card.Settings?.GetValueOrDefault("planMode", "mcts") ?? "mcts";
            if (mode == "rust-replay" && string.IsNullOrWhiteSpace(card.Settings?.GetValueOrDefault("recording")))
                throw new InvalidDataException("Choose a saved encounter or observer folder.");
            if (mode is not ("mcts" or "pass" or "rust-replay" or "rescue"))
                throw new InvalidDataException("Choose mcts, pass, rust-replay, or rescue for planner mode.");
        }
        routines.Add(new(new("w101.battle", "Battle", "Combat", "sword", "wizard101",
            battle is null ? "Preparation only · live combat runtime not connected" : "Verified combat specialist · admitted turns and receipts required",
            battle is not null, true, [
                new("maxTurns", "Maximum turns (1–12)", "text", false, "6"),
                new("timeoutSeconds", "Battle timeout (seconds)", "text", false, "180"),
                new("planMode", "Planner mode", "choice:mcts,pass,rust-replay,rescue", false, "mcts"),
                new("recording", "Saved encounter or observer folder", "text")
            ],
            "Participate in a verified combat battle under the single scheduler/input owner. Evaluates turns and verifies battle outcome and cleanup."),
            ValidateBattle, (card, facts) =>
            {
                ValidateBattle(card);
                if (W101BattleCardReplay.Selected(card)) return W101BattleCardReplay.Prepare(card);
                if (battleBlock?.Invoke(card, facts) is { } reason) throw new InvalidOperationException(reason);
                return battle?.Invoke(card, facts) ?? throw new InvalidOperationException("No trusted Battle runtime is connected.");
            }, (card, facts) => W101BattleCardReplay.Selected(card) ? W101BattleCardReplay.Block(card) : battleBlock?.Invoke(card, facts), ReadOnlyMode: W101BattleCardReplay.Selected));
        routines.AddRange(W101GoalCards.Create(routines.Select(routine => routine.Info).ToArray()));
        return routines.ToArray();
    }
    private static void ValidateCombatReview(JobCardSpec card)
    {
        string[] required = (card.Settings?.GetValueOrDefault("mode") ?? "turn") switch
        {
            "turn" => ["workspace", "castFile", "openingFile"],
            "party-hand" => ["workspace", "handFile", "bindingFile", "globeFile"],
            _ => throw new InvalidDataException("Choose a turn or party-hand review.")
        };
        foreach (var key in required)
            if (string.IsNullOrWhiteSpace(card.Settings?.GetValueOrDefault(key)))
                throw new InvalidDataException($"Combat Review requires {key}.");
    }

    internal static JobCardSpec NewCard(JobRoutineInfo info) => new(Guid.NewGuid().ToString("N"), info.Id, info.Title,
        Settings: info.Options.ToDictionary(o => o.Name, o => o.Default ?? ""));
    internal static JobDeckDocument Initial(IEnumerable<JobRoutine> routines) => new("My Routine Deck", "wizard101",
        routines.Select(r => NewCard(r.Info)).ToArray());

    private static void ValidateW101ModuleCard(JobCardSpec card, string kind)
    {
        if (!int.TryParse(card.Settings?.GetValueOrDefault("timeoutSeconds") ?? "30", out var seconds) || seconds is < 1 or > 60)
            throw new InvalidDataException("W101 module cards require a 1–60 second limit.");
        if (kind == "sigil" && (string.IsNullOrWhiteSpace(card.Settings?.GetValueOrDefault("prompt")) || card.Settings!["prompt"].Length > 160))
            throw new InvalidDataException("Choose the exact expected interaction prompt (up to 160 characters).");
        if (kind == "menu" && (card.Settings?.GetValueOrDefault("action") ?? "open-menu") != "open-menu")
            throw new InvalidDataException("Only the verified game-menu opening route is supported.");
    }

    private static void ValidateModuleCard(JobCardSpec card)
    {
        var settings = card.Settings;
        var mode = settings?.GetValueOrDefault("mode") ?? "offline-replay";
        if (mode is not ("offline-replay" or "screen-review") ||
            !int.TryParse(settings?.GetValueOrDefault("timeoutSeconds") ?? "60", out var timeout) || timeout is < 1 or > 300)
            throw new InvalidDataException("Choose a supported offline evidence mode and a 1–300 second review limit.");
        if (string.IsNullOrWhiteSpace(settings?.GetValueOrDefault("sessionFile")) ||
            mode == "offline-replay" && string.IsNullOrWhiteSpace(settings?.GetValueOrDefault("bundleFile")))
            throw new InvalidDataException("Choose a saved session, plus its module bundle for labelled replay.");
        if (mode == "screen-review" && !string.IsNullOrWhiteSpace(settings?.GetValueOrDefault("bundleFile")))
            throw new InvalidDataException("Screen review uses the bundle pinned by its manifest; clear the separate bundle field.");
    }

    private static PreparedDeckJob PrepareModuleCard(JobCardSpec card, string kind)
    {
        ValidateModuleCard(card);
        var settings = card.Settings!;
        var timeout = int.Parse(settings.GetValueOrDefault("timeoutSeconds") ?? "60");
        return (settings.GetValueOrDefault("mode") ?? "offline-replay") == "screen-review"
            ? ModuleJobAdapter.PrepareOffline(settings["sessionFile"], kind, timeout)
            : ModuleJobAdapter.PrepareReplay(settings["bundleFile"], settings["sessionFile"], kind, timeout);
    }

    internal static string? QuestBlock(JobCardSpec card, JobFacts? facts)
    {
        if (QuestMode(card) == "selected-conversation") return null;
        if (facts?.Values.GetValueOrDefault("dialogue").ValueKind == JsonValueKind.True) return null;
        var objective = facts?.Values.GetValueOrDefault("quest.objective");
        var intent = W101QuestIntent.Parse(objective is { ValueKind: JsonValueKind.String } text ? text.GetString() : null);
        return intent.IsRecognized ? $"Quest auto-filled: {intent.Target} in {intent.Area}. Required {string.Join(", ", intent.ExecutionNeeds)} adapter is not yet qualified for this deck." :
            "Waiting for a recognized active objective or an open selected conversation.";
    }

    internal static string QuestMode(JobCardSpec card) => card.Settings?.GetValueOrDefault("mode") ??
        (!string.IsNullOrWhiteSpace(card.Settings?.GetValueOrDefault("selectionFile")) ? "selected-conversation" : "active-objective");

    private static PreparedDeckJob PrepareReplay(JobCardSpec card, JobFacts? facts)
    {
        var graphPath = Path.GetFullPath(card.Settings!["graphFile"]);
        var sessionPath = Path.GetFullPath(card.Settings["sessionFile"]);
        var graph = GameExperiments.BoundedBytes(graphPath, 65536);
        var manifest = GameExperiments.BoundedBytes(sessionPath, 65536);
        using var doc = JsonDocument.Parse(manifest);
        var eventsName = doc.RootElement.GetProperty("events_file").GetString();
        if (string.IsNullOrWhiteSpace(eventsName) || eventsName is "." or ".." || eventsName.IndexOfAny(['/', '\\', ':']) >= 0 ||
            eventsName is "graph.json" or "session.json" or "replay.json") throw new InvalidDataException("Invalid saved events filename.");
        var eventsPath = Path.Combine(Path.GetDirectoryName(sessionPath)!, eventsName);
        var events = GameExperiments.BoundedBytes(eventsPath, 16 * 1024 * 1024);
        var request = new OperationRequest(Guid.NewGuid().ToString("N"), "deck.review.routine", "1", 60, false, "saved-session",
            new Dictionary<string, string> { [graphPath] = RoutineReplay.Digest(graph), [sessionPath] = RoutineReplay.Digest(manifest), [eventsPath] = RoutineReplay.Digest(events) });
        return new(request, (context, token) =>
        {
            token.ThrowIfCancellationRequested();
            var folder = Path.Combine(context.Directory, "replay-inputs"); Directory.CreateDirectory(folder);
            File.WriteAllBytes(Path.Combine(folder, "graph.json"), graph);
            File.WriteAllBytes(Path.Combine(folder, "session.json"), manifest);
            File.WriteAllBytes(Path.Combine(folder, eventsName), events);
            var report = Path.Combine(context.Directory, "replay.json");
            var complete = RoutineReplay.Run(Path.Combine(folder, "graph.json"), Path.Combine(folder, "session.json"), report);
            return Task.FromResult(new OperationOutcome(complete ? OperationState.Completed : OperationState.Failed,
                complete ? "Saved routine replay completed. No live inputs were sent." : "Saved replay did not complete; inspect evidence.", [report]));
        });
    }
}
