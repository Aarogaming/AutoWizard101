using System;
using System.Runtime.InteropServices;

namespace ProjectMaelstrom.Utilities
{
    /// <summary>
    /// P/Invoke bridge to the native Rust <c>maelstrom_ffi.dll</c> runtime.
    /// </summary>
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

        public static MaelstromRustBridge CreateLive(string targetTitle = "WizardGraphicalClient", bool safeMode = false) =>
            new(maelstrom_create_live(targetTitle, safeMode ? 1 : 0));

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

        public void Dispose()
        {
            if (_handle != IntPtr.Zero)
            {
                maelstrom_destroy(_handle);
                _handle = IntPtr.Zero;
            }
        }
    }
}
