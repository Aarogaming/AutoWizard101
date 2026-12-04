using System;
using System.Runtime.InteropServices;

namespace ProjectMaelstrom.Utilities
{
    [StructLayout(LayoutKind.Sequential)]
    public struct MaelstromHotTelemetry
    {
        public ulong Sequence;
        public double TimestampMs;
        public double HealthRatio;
        public double ManaRatio;
        public double EnergyRegenPerMin;
        public double EnergyEtaFullSec;
        public double HomeCooldownSec;
        public double CommonsCooldownSec;
        public double SigilRemainingSec;
        public uint Potions;
        public uint TriggeredCount;
        public uint Flags;
        public uint RecommendedTickMs;
        public ulong ReflexSkips;

        public bool InCombat => (Flags & (1u << 0)) != 0;
        public bool RecoveryActive => (Flags & (1u << 1)) != 0;
        public bool HomeTeleportReady => (Flags & (1u << 2)) != 0;
        public bool CommonsTeleportReady => (Flags & (1u << 3)) != 0;
        public bool SigilActive => (Flags & (1u << 4)) != 0;
        public bool IsClean => (Flags & (1u << 5)) != 0;
    }

    /// <summary>
    /// P/Invoke bridge to the native Rust <c>maelstrom_ffi.dll</c> runtime.
    /// </summary>
    [StructLayout(LayoutKind.Sequential)]
    public struct MaelstromTemplateMatch
    {
        public int Found;
        public int X;
        public int Y;
        public int Width;
        public int Height;
        public double Scale;
        public double Confidence;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct MaelstromHandSlotObservation
    {
        public uint SlotIndex;
        public int IsOccupied;
        public int IsCastable;
        public int IsEnchanted;
        public float MeanLuma;
        public float MeanChroma;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct MaelstromInventoryLockObservation
    {
        public uint SlotIndex;
        public int IsLocked;
        public float GoldRatio;
        public float MeanLuma;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct MaelstromMultiRadixSummary
    {
        public ulong TickSeq;
        public ulong RwDirtyMask;
        public uint RoDirtyCells;
        public byte HaarPeakTile;
        public byte HaarActiveTiles;
        public ushort Reserved;
        public ulong RoHypervisorPacked;
        public ulong RwSlots0To3Packed;
    }

    public sealed class MaelstromRustBridge : IDisposable
    {
        private const string DllName = "maelstrom_ffi.dll";
        private IntPtr _handle;

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_create_offline();

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_create_live(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string targetTitle,
            int safeMode);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_execute_cli(
            IntPtr handle,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string cmd,
            double nowMs);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern int maelstrom_tick_and_is_clean(IntPtr handle, double nowMs);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_validate_memory(
            IntPtr handle,
            double nowMs,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string sampleJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_broadcast_snapshot(IntPtr handle);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_route_to(
            IntPtr handle,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string destinationX,
            double nowMs);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_safe_stop(
            IntPtr handle,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string reason,
            double nowMs);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_resolve_direction(
            IntPtr handle,
            double goalHeading,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string influencesJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_score_latest_episode(IntPtr handle);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_smooth_speed_profile(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string waypointsJson,
            int samplesPerSegment,
            double maxVelocity,
            double maxAngularVelocity,
            double linearAccel,
            double linearDecel);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_qualify_episodes_ab(
            IntPtr handle,
            uint baselineVersion,
            uint candidateVersion,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string candidateProfileJson,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string baselineEpisodesJson,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string candidateEpisodesJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_dump_flight_recorder(
            IntPtr handle,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string tag);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_vote_sensor_channels(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string memoryState,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string visualState);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_ingest_ui_tree(
            IntPtr handle,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string snapshotJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_poll_triggered_outputs(
            IntPtr handle,
            int drain);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_w101_timer_event(
            IntPtr handle,
            double nowMs,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string eventKind,
            double valueA,
            double valueB);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern int maelstrom_read_hot_telemetry(
            IntPtr handle,
            out MaelstromHotTelemetry telemetry);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern int maelstrom_find_template_bgra(
            byte[] frameBgra,
            uint frameW,
            uint frameH,
            byte[] tplBgra,
            uint tplW,
            uint tplH,
            double minConfidence,
            out MaelstromTemplateMatch match);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern uint maelstrom_inspect_combat_hand_bgra(
            byte[] frameBgra,
            uint frameW,
            uint frameH,
            float[] slotRectsXywh,
            uint slotCount,
            [Out] MaelstromHandSlotObservation[] outSlots);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_evaluate_combat_turn_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_evaluate_combat_options_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_plan_deck_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_plan_amber_spellements_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_evaluate_progression_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_plan_inventory_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_default_combat_knowledge_pack_json();

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_evaluate_combat_aux_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_default_world_topology_pack_json();

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_plan_navigation_leg_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_distill_topology_anchor_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_evaluate_dungeon_instance_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_distill_combat_encounter_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_evaluate_side_activity_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_step_dispatch_supervisor_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_solve_silver_chest_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_solve_potion_motion_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_evaluate_fishing_step_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_evaluate_pet_game_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_evaluate_minigame_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_plan_garden_circle_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_plan_daily_circuit_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_evaluate_autopilot_tick_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_plan_estate_tapestry_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_classify_world_prompt_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_knowledge_lookup_entity_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string indexJson,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string entityName);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern int maelstrom_decision_record_validate_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string recordJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_detect_fishing_splash_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern int maelstrom_detect_fishing_splash_pcm_f32(
            float[] samples,
            nuint sampleCount,
            double sampleRateHz,
            double nowMs,
            out double outConfidence,
            out double outSnrRatio);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_distill_demonstration_json(
            [MarshalAs(UnmanagedType.LPUTF8Str)] string requestJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern long maelstrom_data_publish_domain_json(
            IntPtr handle,
            uint topicBit,
            [MarshalAs(UnmanagedType.LPUTF8Str)] string domainJson);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern IntPtr maelstrom_data_snapshot_domains_json(
            IntPtr handle,
            uint topicMask);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern void maelstrom_free_string(IntPtr ptr);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern void maelstrom_destroy(IntPtr handle);

        public MaelstromRustBridge()
        {
            _handle = maelstrom_create_offline();
        }

        private MaelstromRustBridge(IntPtr handle)
        {
            _handle = handle;
        }

        public static MaelstromRustBridge CreateOffline() => new();

        /// <summary>
        /// Quarantined: C# <see cref="OperationScheduler"/> + <see cref="GameInputLease"/> is the sole
        /// live input authority. Calling <c>CreateLive</c> without explicit quarantine override throws
        /// <see cref="InvalidOperationException"/> so Rust cannot create a second live input owner.
        /// </summary>
        public static MaelstromRustBridge CreateLive(
            string targetTitle = "WizardGraphicalClient",
            bool safeMode = false,
            bool allowQuarantinedLiveBridge = false)
        {
            if (!allowQuarantinedLiveBridge)
            {
                throw new InvalidOperationException(
                    "MaelstromRustBridge.CreateLive is quarantined: live actuation must run through C# OperationScheduler and GameInputLease.");
            }
            return new(maelstrom_create_live(targetTitle, safeMode ? 1 : 0));
        }

        public bool IsCreated => _handle != IntPtr.Zero;

        public string ExecuteCli(string command, double nowMs)
        {
            if (_handle == IntPtr.Zero || string.IsNullOrEmpty(command))
            {
                return string.Empty;
            }

            return ReadAndFreeUtf8(maelstrom_execute_cli(_handle, command, nowMs));
        }

        public string ValidateMemory(double nowMs, string sampleJson)
        {
            if (_handle == IntPtr.Zero || string.IsNullOrEmpty(sampleJson))
            {
                return string.Empty;
            }

            return ReadAndFreeUtf8(maelstrom_validate_memory(_handle, nowMs, sampleJson));
        }

        public string BroadcastSnapshot()
        {
            if (_handle == IntPtr.Zero)
            {
                return string.Empty;
            }

            return ReadAndFreeUtf8(maelstrom_broadcast_snapshot(_handle));
        }

        public string RouteTo(string destinationX, double nowMs)
        {
            if (_handle == IntPtr.Zero || string.IsNullOrWhiteSpace(destinationX))
            {
                return string.Empty;
            }

            return ReadAndFreeUtf8(maelstrom_route_to(_handle, destinationX, nowMs));
        }

        public string SafeStop(string reason, double nowMs)
        {
            if (_handle == IntPtr.Zero)
            {
                return string.Empty;
            }

            return ReadAndFreeUtf8(maelstrom_safe_stop(_handle, reason ?? "safe-stop", nowMs));
        }

        public string ResolveDirection(double goalHeading, string influencesJson = "[]")
        {
            if (_handle == IntPtr.Zero)
            {
                return string.Empty;
            }

            return ReadAndFreeUtf8(maelstrom_resolve_direction(_handle, goalHeading, influencesJson ?? "[]"));
        }

        public string ScoreLatestEpisode()
        {
            if (_handle == IntPtr.Zero)
            {
                return string.Empty;
            }

            return ReadAndFreeUtf8(maelstrom_score_latest_episode(_handle));
        }

        public static string SmoothSpeedProfile(
            string waypointsJson,
            int samplesPerSegment = 8,
            double maxVelocity = 25.0,
            double maxAngularVelocity = 3.0,
            double linearAccel = 50.0,
            double linearDecel = 60.0)
        {
            if (string.IsNullOrWhiteSpace(waypointsJson))
            {
                return "[]";
            }

            return ReadAndFreeUtf8(maelstrom_smooth_speed_profile(
                waypointsJson,
                samplesPerSegment,
                maxVelocity,
                maxAngularVelocity,
                linearAccel,
                linearDecel));
        }

        public string QualifyEpisodesAb(
            uint baselineVersion,
            uint candidateVersion,
            string baselineEpisodesJson,
            string candidateEpisodesJson,
            string candidateProfileJson = "")
        {
            if (_handle == IntPtr.Zero ||
                string.IsNullOrWhiteSpace(baselineEpisodesJson) ||
                string.IsNullOrWhiteSpace(candidateEpisodesJson))
            {
                return string.Empty;
            }

            return ReadAndFreeUtf8(maelstrom_qualify_episodes_ab(
                _handle,
                baselineVersion,
                candidateVersion,
                candidateProfileJson ?? string.Empty,
                baselineEpisodesJson,
                candidateEpisodesJson));
        }

        public string DumpFlightRecorder(string tag = "host-dump")
        {
            if (_handle == IntPtr.Zero)
            {
                return "[]";
            }

            return ReadAndFreeUtf8(maelstrom_dump_flight_recorder(_handle, tag ?? "host-dump"));
        }

        public static string VoteSensorChannels(string memoryState, string visualState) =>
            ReadAndFreeUtf8(maelstrom_vote_sensor_channels(memoryState ?? "Unknown", visualState ?? "Unknown"));

        public string IngestUiTree(string snapshotJson)
        {
            if (_handle == IntPtr.Zero || string.IsNullOrWhiteSpace(snapshotJson))
            {
                return string.Empty;
            }

            return ReadAndFreeUtf8(maelstrom_ingest_ui_tree(_handle, snapshotJson));
        }

        public string PollTriggeredOutputs(bool drain = false)
        {
            if (_handle == IntPtr.Zero)
            {
                return "[]";
            }

            return ReadAndFreeUtf8(maelstrom_poll_triggered_outputs(_handle, drain ? 1 : 0));
        }

        public string NotifyW101TimerEvent(double nowMs, string eventKind, double valueA = 0, double valueB = 0)
        {
            if (_handle == IntPtr.Zero)
            {
                return "{}";
            }

            return ReadAndFreeUtf8(maelstrom_w101_timer_event(_handle, nowMs, eventKind ?? "snapshot", valueA, valueB));
        }

        public string GetW101TimersSnapshot(double nowMs) =>
            NotifyW101TimerEvent(nowMs, "snapshot");

        public bool ReadHotTelemetry(out MaelstromHotTelemetry telemetry)
        {
            if (_handle == IntPtr.Zero)
            {
                telemetry = default;
                return false;
            }

            return maelstrom_read_hot_telemetry(_handle, out telemetry) == 1;
        }

        private static string ReadAndFreeUtf8(IntPtr ptr)
        {
            if (ptr == IntPtr.Zero)
            {
                return string.Empty;
            }

            try
            {
                return Marshal.PtrToStringUTF8(ptr) ?? string.Empty;
            }
            finally
            {
                maelstrom_free_string(ptr);
            }
        }

        public bool TickAndIsClean(double nowMs)
        {
            if (_handle == IntPtr.Zero)
            {
                return false;
            }

            return maelstrom_tick_and_is_clean(_handle, nowMs) == 1;
        }

        public static bool TryFindTemplateBgra(
            byte[] frameBgra,
            int frameW,
            int frameH,
            byte[] tplBgra,
            int tplW,
            int tplH,
            double minConfidence,
            out MaelstromTemplateMatch match)
        {
            match = default;
            if (frameBgra is null || tplBgra is null || frameW < 4 || frameH < 4 || tplW < 4 || tplH < 4)
                return false;
            long expectedFrame = (long)frameW * frameH * 4L;
            long expectedTpl = (long)tplW * tplH * 4L;
            if (frameBgra.Length < expectedFrame || tplBgra.Length < expectedTpl)
                return false;
            try
            {
                return maelstrom_find_template_bgra(
                    frameBgra, (uint)frameW, (uint)frameH,
                    tplBgra, (uint)tplW, (uint)tplH,
                    minConfidence, out match) == 1 && match.Found == 1;
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return false;
            }
        }

        public static MaelstromHandSlotObservation[] InspectCombatHandSlots(
            byte[] frameBgra,
            int frameW,
            int frameH,
            float[] slotRectsXywh)
        {
            if (frameBgra is null || slotRectsXywh is null || frameW <= 0 || frameH <= 0 ||
                slotRectsXywh.Length < 4 || slotRectsXywh.Length % 4 != 0)
                return [];
            if (frameBgra.Length < (long)frameW * frameH * 4L)
                return [];
            int count = Math.Min(16, slotRectsXywh.Length / 4);
            var output = new MaelstromHandSlotObservation[count];
            try
            {
                uint written = maelstrom_inspect_combat_hand_bgra(
                    frameBgra, (uint)frameW, (uint)frameH,
                    slotRectsXywh, (uint)count, output);
                return written == count ? output : output.Take((int)written).ToArray();
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return [];
            }
        }

        public static string EvaluateCombatTurnJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_evaluate_combat_turn_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string EvaluateCombatOptionsJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_evaluate_combat_options_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string PlanDeckJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_plan_deck_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string PlanAmberSpellementsJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_plan_amber_spellements_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string EvaluateProgressionJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_evaluate_progression_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string PlanInventoryJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_plan_inventory_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string DefaultCombatKnowledgePackJson()
        {
            try
            {
                return ReadAndFreeUtf8(maelstrom_default_combat_knowledge_pack_json());
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string EvaluateCombatAuxJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_evaluate_combat_aux_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string DefaultWorldTopologyPackJson()
        {
            try
            {
                return ReadAndFreeUtf8(maelstrom_default_world_topology_pack_json());
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string PlanNavigationLegJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_plan_navigation_leg_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string DistillTopologyAnchorJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_distill_topology_anchor_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string EvaluateDungeonInstanceJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_evaluate_dungeon_instance_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string DistillCombatEncounterJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_distill_combat_encounter_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string EvaluateSideActivityJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_evaluate_side_activity_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string StepDispatchSupervisorJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_step_dispatch_supervisor_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string SolveSilverChestJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_solve_silver_chest_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string SolvePotionMotionJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_solve_potion_motion_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string EvaluateFishingStepJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_evaluate_fishing_step_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string EvaluatePetGameJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_evaluate_pet_game_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string EvaluateMinigameJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_evaluate_minigame_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string PlanGardenCircleJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_plan_garden_circle_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string PlanDailyCircuitJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_plan_daily_circuit_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string EvaluateAutopilotTickJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_evaluate_autopilot_tick_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string PlanEstateTapestryJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_plan_estate_tapestry_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string ClassifyWorldPromptJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_classify_world_prompt_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static string LookupKnowledgeEntityJson(string indexJson, string entityName)
        {
            if (string.IsNullOrWhiteSpace(indexJson) || string.IsNullOrWhiteSpace(entityName))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_knowledge_lookup_entity_json(indexJson, entityName));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static bool ValidateDecisionRecordJson(string recordJson)
        {
            if (string.IsNullOrWhiteSpace(recordJson))
            {
                return false;
            }

            try
            {
                return maelstrom_decision_record_validate_json(recordJson) == 1;
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return false;
            }
        }

        public static string DetectFishingSplashJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_detect_fishing_splash_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public static bool TryDetectFishingSplashPcm32(
            float[] samples,
            double sampleRateHz,
            double nowMs,
            out double confidence,
            out double snrRatio)
        {
            confidence = 0.0;
            snrRatio = 0.0;
            if (samples is null || samples.Length < 64 || sampleRateHz <= 0.0)
            {
                return false;
            }

            try
            {
                return maelstrom_detect_fishing_splash_pcm_f32(
                    samples,
                    (nuint)samples.Length,
                    sampleRateHz,
                    nowMs,
                    out confidence,
                    out snrRatio) == 1;
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return false;
            }
        }

        public static string DistillDemonstrationJson(string requestJson)
        {
            if (string.IsNullOrWhiteSpace(requestJson))
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_distill_demonstration_json(requestJson));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        public long PublishDataDomainJson(uint topicBit, string domainJson)
        {
            if (_handle == IntPtr.Zero || string.IsNullOrWhiteSpace(domainJson))
            {
                return -1;
            }

            try
            {
                return maelstrom_data_publish_domain_json(_handle, topicBit, domainJson);
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return -1;
            }
        }

        public string SnapshotDataDomainsJson(uint topicMask = 0x3Fu)
        {
            if (_handle == IntPtr.Zero)
            {
                return string.Empty;
            }

            try
            {
                return ReadAndFreeUtf8(maelstrom_data_snapshot_domains_json(_handle, topicMask));
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return string.Empty;
            }
        }

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern uint maelstrom_inspect_inventory_locks_bgra(
            byte[] frameBgra,
            uint frameW,
            uint frameH,
            float[] slotRectsXywh,
            uint slotCount,
            [Out] MaelstromInventoryLockObservation[] outSlots);

        public static MaelstromInventoryLockObservation[] InspectInventorySlotLocks(
            byte[] frameBgra,
            int frameW,
            int frameH,
            float[] slotRectsXywh)
        {
            if (frameBgra is null || slotRectsXywh is null || frameW <= 0 || frameH <= 0 ||
                slotRectsXywh.Length < 4 || slotRectsXywh.Length % 4 != 0)
                return [];
            if (frameBgra.Length < (long)frameW * frameH * 4L)
                return [];
            int count = Math.Min(32, slotRectsXywh.Length / 4);
            var output = new MaelstromInventoryLockObservation[count];
            try
            {
                uint written = maelstrom_inspect_inventory_locks_bgra(
                    frameBgra, (uint)frameW, (uint)frameH,
                    slotRectsXywh, (uint)count, output);
                return written == count ? output : output.Take((int)written).ToArray();
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return [];
            }
        }

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern int maelstrom_propose_multi_radix_rw_slot(
            IntPtr handle,
            uint slotIndex,
            ushort word);

        [DllImport(DllName, CallingConvention = CallingConvention.Cdecl)]
        private static extern int maelstrom_read_multi_radix_summary(
            IntPtr handle,
            out MaelstromMultiRadixSummary outSummary);

        public bool TryProposeMultiRadixRwSlot(uint slotIndex, ushort word)
        {
            if (_handle == IntPtr.Zero)
            {
                return false;
            }

            try
            {
                return maelstrom_propose_multi_radix_rw_slot(_handle, slotIndex, word) != 0;
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return false;
            }
        }

        public bool TryReadMultiRadixSummary(out MaelstromMultiRadixSummary summary)
        {
            summary = default;
            if (_handle == IntPtr.Zero)
            {
                return false;
            }

            try
            {
                return maelstrom_read_multi_radix_summary(_handle, out summary) != 0;
            }
            catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException)
            {
                return false;
            }
        }

        ~MaelstromRustBridge()
        {
            Dispose(disposing: false);
        }

        public void Dispose()
        {
            Dispose(disposing: true);
            GC.SuppressFinalize(this);
        }

        private void Dispose(bool disposing)
        {
            IntPtr h = Interlocked.Exchange(ref _handle, IntPtr.Zero);
            if (h != IntPtr.Zero)
            {
                try { maelstrom_destroy(h); }
                catch (Exception ex) when (ex is DllNotFoundException or EntryPointNotFoundException) { }
            }
        }
    }
}
