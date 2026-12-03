using System.Text.Json.Serialization;

namespace ProjectMaelstrom.Data;

[Flags]
internal enum DataTopic : uint
{
    None = 0,
    Context = 1u << 0,
    Knowledge = 1u << 1,
    Intent = 1u << 2,
    Resources = 1u << 3,
    Actions = 1u << 4,
    Governance = 1u << 5,
    All = 0x3Fu,
}

internal sealed record DataContextSnapshot(
    [property: JsonPropertyName("revision")] long Revision = 0,
    [property: JsonPropertyName("transition_epoch")] long TransitionEpoch = 1,
    [property: JsonPropertyName("observed_ms")] double ObservedMs = 0.0,
    [property: JsonPropertyName("loading")] bool Loading = false,
    [property: JsonPropertyName("grounded")] bool Grounded = false,
    [property: JsonPropertyName("zone")] string Zone = "Unknown",
    [property: JsonPropertyName("position")] double[]? Position = null,
    [property: JsonPropertyName("yaw_rad")] double YawRad = 0.0,
    [property: JsonPropertyName("in_combat")] bool InCombat = false,
    [property: JsonPropertyName("in_dungeon_instance")] bool InDungeonInstance = false,
    [property: JsonPropertyName("dialogue_open")] bool DialogueOpen = false,
    [property: JsonPropertyName("tutorial_active")] bool TutorialActive = false,
    [property: JsonPropertyName("tutorial_prompt_id")] string? TutorialPromptId = null,
    [property: JsonPropertyName("active_ui_prompt")] string? ActiveUiPrompt = null,
    [property: JsonPropertyName("silver_chest_open")] bool SilverChestOpen = false,
    [property: JsonPropertyName("fishing_pond_active")] bool FishingPondActive = false,
    [property: JsonPropertyName("meta_tags")] IReadOnlyList<string>? MetaTags = null,
    [property: JsonPropertyName("sensor_vote_state")] string? SensorVoteState = null,
    [property: JsonPropertyName("replay_namespace")] string? ReplayNamespace = null,
    [property: JsonPropertyName("recorded_observation_json")] string? RecordedObservationJson = null);

internal sealed record DataKnowledgeSnapshot(
    [property: JsonPropertyName("revision")] long Revision = 0,
    [property: JsonPropertyName("game_id")] string GameId = "wizard101",
    [property: JsonPropertyName("pack_version")] int PackVersion = 1,
    [property: JsonPropertyName("world_topology_json")] string? WorldTopologyJson = null,
    [property: JsonPropertyName("combat_knowledge_json")] string? CombatKnowledgeJson = null,
    [property: JsonPropertyName("synthesized_cards_json")] string? SynthesizedCardsJson = null,
    [property: JsonPropertyName("anchor_count")] int AnchorCount = 0,
    [property: JsonPropertyName("distilled_anchors")] IReadOnlyList<string>? DistilledAnchors = null,
    [property: JsonPropertyName("distilled_encounters")] IReadOnlyList<string>? DistilledEncounters = null);

internal sealed record DataIntentSnapshot(
    [property: JsonPropertyName("revision")] long Revision = 0,
    [property: JsonPropertyName("progression_stage")] string ProgressionStage = "Arc1WizardCityToDragonspyre",
    [property: JsonPropertyName("active_quest_objective")] string? ActiveQuestObjective = null,
    [property: JsonPropertyName("active_quest_zone")] string? ActiveQuestZone = null,
    [property: JsonPropertyName("active_quest_target")] string? ActiveQuestTarget = null,
    [property: JsonPropertyName("active_quest_action")] string? ActiveQuestAction = null,
    [property: JsonPropertyName("active_milestone")] string? ActiveMilestone = null,
    [property: JsonPropertyName("target_deck_tag")] string TargetDeckTag = "MobAoE",
    [property: JsonPropertyName("target_enemy_school")] string? TargetEnemySchool = null,
    [property: JsonPropertyName("in_maintenance_detour")] bool InMaintenanceDetour = false,
    [property: JsonPropertyName("detour_origin_zone")] string? DetourOriginZone = null,
    [property: JsonPropertyName("detour_origin_xyz")] double[]? DetourOriginXyz = null,
    [property: JsonPropertyName("detour_mark_placed")] bool DetourMarkPlaced = false,
    [property: JsonPropertyName("detour_reason")] string? DetourReason = null,
    [property: JsonPropertyName("active_dungeon_name")] string? ActiveDungeonName = null,
    [property: JsonPropertyName("current_dungeon_floor")] int CurrentDungeonFloor = 0,
    [property: JsonPropertyName("total_dungeon_floors")] int TotalDungeonFloors = 1,
    [property: JsonPropertyName("current_dungeon_floor_cleared")] bool CurrentDungeonFloorCleared = false,
    [property: JsonPropertyName("blocked_navigation_edges")] IReadOnlyList<string[]>? BlockedNavigationEdges = null,
    [property: JsonPropertyName("consecutive_nav_stalls")] int ConsecutiveNavStalls = 0);

internal sealed record DataObservedVitalsSnapshot(
    [property: JsonPropertyName("health_ratio")] double? HealthRatio = null,
    [property: JsonPropertyName("mana_ratio")] double? ManaRatio = null,
    [property: JsonPropertyName("energy_ratio")] double? EnergyRatio = null,
    // When each gauge was last read (UTC ticks). 0 = age unknown, which consumers treat as unread.
    [property: JsonPropertyName("health_observed_utc_ticks")] long HealthObservedUtcTicks = 0,
    [property: JsonPropertyName("mana_observed_utc_ticks")] long ManaObservedUtcTicks = 0);

internal sealed record DataResourcesSnapshot(
    [property: JsonPropertyName("revision")] long Revision = 0,
    [property: JsonPropertyName("wizard_school")] string WizardSchool = "Fire",
    [property: JsonPropertyName("wizard_level")] int WizardLevel = 1,
    [property: JsonPropertyName("health_ratio")] double HealthRatio = 1.0,
    [property: JsonPropertyName("mana_ratio")] double ManaRatio = 1.0,
    [property: JsonPropertyName("observed_vitals")] DataObservedVitalsSnapshot? ObservedVitals = null,
    [property: JsonPropertyName("energy_current")] int EnergyCurrent = 0,
    [property: JsonPropertyName("energy_max")] int EnergyMax = 100,
    [property: JsonPropertyName("potions")] int Potions = 0,
    [property: JsonPropertyName("gold_current")] int GoldCurrent = 0,
    [property: JsonPropertyName("gold_max")] int GoldMax = 50_000,
    [property: JsonPropertyName("backpack_used")] int BackpackUsed = 0,
    [property: JsonPropertyName("backpack_max")] int BackpackMax = 80,
    [property: JsonPropertyName("gear_damage_bonus")] double GearDamageBonus = 0.0,
    [property: JsonPropertyName("resist_percent")] double ResistPercent = 0.0,
    [property: JsonPropertyName("pierce_percent")] double PiercePercent = 0.0,
    [property: JsonPropertyName("critical_rating")] double CriticalRating = 0.0,
    [property: JsonPropertyName("has_feint_trained")] bool HasFeintTrained = false,
    [property: JsonPropertyName("has_sky_iron_hasta")] bool HasSkyIronHasta = false,
    [property: JsonPropertyName("highest_sun_enchant_bonus")] int HighestSunEnchantBonus = 0,
    [property: JsonPropertyName("completed_milestones")] IReadOnlyList<string>? CompletedMilestones = null,
    [property: JsonPropertyName("home_teleport_ready")] bool HomeTeleportReady = true,
    [property: JsonPropertyName("commons_teleport_ready")] bool CommonsTeleportReady = true,
    [property: JsonPropertyName("sigil_remaining_sec")] double SigilRemainingSec = 0.0,
    [property: JsonPropertyName("active_deck_tag")] string ActiveDeckTag = "MobAoE",
    [property: JsonPropertyName("active_deck_card_count")] int ActiveDeckCardCount = 0);

internal sealed record DataActionsSnapshot(
    [property: JsonPropertyName("revision")] long Revision = 0,
    [property: JsonPropertyName("registered_capabilities")] IReadOnlyList<string>? RegisteredCapabilities = null,
    [property: JsonPropertyName("active_operation_id")] string? ActiveOperationId = null,
    [property: JsonPropertyName("active_action_kind")] string? ActiveActionKind = null,
    [property: JsonPropertyName("active_proposal_id")] string? ActiveProposalId = null,
    [property: JsonPropertyName("active_target_id")] string? ActiveTargetId = null,
    [property: JsonPropertyName("input_lease_held")] bool InputLeaseHeld = false,
    [property: JsonPropertyName("held_keys")] IReadOnlyList<uint>? HeldKeys = null,
    [property: JsonPropertyName("held_buttons")] IReadOnlyList<byte>? HeldButtons = null,
    [property: JsonPropertyName("latches_clean")] bool LatchesClean = true,
    [property: JsonPropertyName("last_receipt_id")] string? LastReceiptId = null,
    [property: JsonPropertyName("last_receipt_action")] string? LastReceiptAction = null,
    [property: JsonPropertyName("last_receipt_accepted")] bool LastReceiptAccepted = false,
    [property: JsonPropertyName("last_receipt_released")] bool LastReceiptReleased = false,
    [property: JsonPropertyName("last_receipt_summary")] string? LastReceiptSummary = null);

internal sealed record DataGovernanceSnapshot(
    [property: JsonPropertyName("revision")] long Revision = 0,
    [property: JsonPropertyName("operating_mode")] string OperatingMode = "Normal",
    [property: JsonPropertyName("dispatch_state")] string DispatchState = "Idle",
    [property: JsonPropertyName("pause_trigger")] string PauseTrigger = "None",
    [property: JsonPropertyName("may_dispatch")] bool MayDispatch = false,
    [property: JsonPropertyName("explicit_latch")] bool ExplicitLatch = false,
    [property: JsonPropertyName("quiet_elapsed_ms")] double QuietElapsedMs = 0.0,
    [property: JsonPropertyName("countdown_remaining_ms")] double CountdownRemainingMs = 0.0,
    [property: JsonPropertyName("recovery_required")] bool RecoveryRequired = false,
    [property: JsonPropertyName("recovery_phase")] string RecoveryPhase = "IdleVerified",
    [property: JsonPropertyName("crown_prompts_blocked")] int CrownPromptsBlocked = 0,
    [property: JsonPropertyName("snack_feeding_authorized")] bool SnackFeedingAuthorized = false,
    [property: JsonPropertyName("allow_backend_memory_reads")] bool AllowBackendMemoryReads = true,
    [property: JsonPropertyName("allow_backend_hooks")] bool AllowBackendHooks = true);

internal sealed record DataServiceEvent(
    long Sequence,
    DataTopic ChangedTopics,
    DataBorrow Borrow);
