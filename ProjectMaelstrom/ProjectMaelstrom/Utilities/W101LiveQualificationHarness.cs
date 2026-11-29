using System.Text.Json;

namespace ProjectMaelstrom.Utilities;

internal sealed record W101QualificationCheckResult(
    string Name,
    bool Ok,
    string Detail);

internal sealed record W101QualificationPreflightReport(
    long CheckedUtcTicks,
    bool ReadyForLiveQualification,
    W101ReaderCalib? Calibration,
    IReadOnlyList<W101QualificationCheckResult> Checks,
    IReadOnlyList<W101QualificationGateSpec> Gates);

internal sealed record W101QualificationGateSpec(
    string GateId,
    string WorkstreamId,
    string Domain,
    IReadOnlyList<string> Preconditions,
    IReadOnlyList<string> PassCriteria,
    string SuggestedDeckCardId);

/// <summary>
/// Step 3 preparation harness: runs zero-input pre-flight validation of native Rust FFI bindings,
/// calibration schemas (<c>games/w101/calib.json</c> + <c>hud-calib.json</c>), Windows OCR readiness,
/// WASAPI loopback availability for <see cref="W101AcousticSplashListener"/>, and exact target window
/// pinning, emitting structured qualification gate specs for live runs against <c>WizardGraphicalClient</c>.
/// </summary>
internal static class W101LiveQualificationHarness
{
    internal static IReadOnlyList<W101QualificationGateSpec> BuildQualificationGates() =>
    [
        new(
            GateId: "W101-DANCE-VISIT-02",
            WorkstreamId: "W101-DANCE",
            Domain: "Pet Pavilion Dance",
            Preconditions: ["Outside Pet Pavilion Dance sigil", "Energy >= 10", "Window focused & native Idle confirmed"],
            PassCriteria: ["Completes round", "No-snack exit confirmed", "Returns cleanly to verified native Idle"],
            SuggestedDeckCardId: "w101.pet.dance"),
        new(
            GateId: "W101-FISHING-LIVE-01",
            WorkstreamId: "W101-DANCE",
            Domain: "Acoustic WASAPI Fishing & Silver Chest",
            Preconditions: ["Facing Commons pond", "Windows loopback audio active"],
            PassCriteria: ["Arms lure", "Goertzel detects splash <150ms", "Catches fish on Spacebar or bails cleanly on Crown prompt"],
            SuggestedDeckCardId: "w101.fishing"),
        new(
            GateId: "W101-GARDENING-LIVE-01",
            WorkstreamId: "W101-GARDENING",
            Domain: "68-Plot UKP Canary & Multi-Wizard Circuit",
            Preconditions: ["Standing at garden center anchor facing synced canary plot", "Wilt-Revive >=80% & >=0.90-conf enabled"],
            PassCriteria: ["Canary confidence >= 0.90", "Tend/Harvest + Energy gear equip + SwitchWizardSlot verified"],
            SuggestedDeckCardId: "w101.daily-circuit"),
        new(
            GateId: "W101-NAVIGATION-01",
            WorkstreamId: "W101-NAVIGATION",
            Domain: "Overworld Walkable Connector & World Gate",
            Preconditions: ["Commons baseline pose confirmed", "calib.json pose bounds validated"],
            PassCriteria: ["Measured W pulse + yaw bounds advance cleanly without wall stall"],
            SuggestedDeckCardId: "w101.travel"),
        new(
            GateId: "W101-COMBAT-QUALIFY-11",
            WorkstreamId: "W101-COMBAT",
            Domain: "End-to-End Combat & Quest Loop",
            Preconditions: ["Equipped combat deck synced to hub", "Solo encounter on Unicorn Way"],
            PassCriteria: ["Live BGRA hand inspection", "Turn + utility/aux selection", "Clean Victory return", "Quest increment observed"],
            SuggestedDeckCardId: "w101.autopilot"),
    ];

    internal static W101QualificationPreflightReport RunPreflight(
        string repoRoot,
        WizwalkerTarget? target = null,
        Func<bool>? probeLoopbackAvailable = null)
    {
        var checks = new List<W101QualificationCheckResult>();
        W101ReaderCalib? calib = null;

        try
        {
            calib = W101LiveFrameObservers.LoadReaderCalib(repoRoot, "w101");
            checks.Add(new(
                "calib.json",
                calib is not null,
                calib is null
                    ? "Missing games/w101/calib.json"
                    : $"Valid layout_id={calib.LayoutId ?? "(default)"}, pose_gain={calib.PoseGain}"));
        }
        catch (Exception ex)
        {
            checks.Add(new("calib.json", false, ex.Message));
        }

        string hudPath = Path.Combine(repoRoot, "games", "w101", "hud-calib.json");
        bool hudExists = File.Exists(hudPath);
        checks.Add(new(
            "hud-calib.json",
            hudExists,
            hudExists ? $"Loaded {hudPath}" : $"Missing {hudPath}"));

        bool rustOk = false;
        string rustDetail;
        try
        {
            using var bridge = new MaelstromRustBridge();
            rustOk = bridge.IsCreated;
            rustDetail = rustOk ? "MaelstromRustBridge initialized" : "MaelstromRustBridge handle not created";
        }
        catch (Exception ex)
        {
            rustDetail = $"{ex.GetType().Name}: {ex.Message}";
        }
        checks.Add(new("rust-ffi-bridge", rustOk, rustDetail));

        checks.Add(new(
            "windows-ocr",
            MaelstromVision.IsOcrAvailable,
            MaelstromVision.IsOcrAvailable ? "Windows.Media.Ocr engine ready" : "English OCR engine unavailable"));

        bool audioOk = false;
        string audioDetail;
        try
        {
            audioOk = probeLoopbackAvailable?.Invoke() ?? ProbeWasapiLoopback();
            audioDetail = audioOk ? "WASAPI loopback capture device available" : "No active WASAPI loopback device detected";
        }
        catch (Exception ex)
        {
            audioDetail = $"{ex.GetType().Name}: {ex.Message}";
        }
        checks.Add(new("wasapi-loopback", audioOk, audioDetail));

        if (target is not null)
        {
            bool targetValid = target.Handle > 0 &&
                               target.ProcessId > 0 &&
                               target.StartedUtcTicks > 0 &&
                               target.ProcessName == "WizardGraphicalClient" &&
                               target.IsCurrent();
            checks.Add(new(
                "w101-target-pin",
                targetValid,
                targetValid ? $"Pinned PID={target.ProcessId} Handle={target.Handle}" : "WizardGraphicalClient target not current/valid"));
        }

        return new W101QualificationPreflightReport(
            CheckedUtcTicks: DateTime.UtcNow.Ticks,
            ReadyForLiveQualification: checks.All(c => c.Ok),
            Calibration: calib,
            Checks: checks,
            Gates: BuildQualificationGates());
    }

    private static bool ProbeWasapiLoopback()
    {
        using var capture = new NAudio.Wave.WasapiLoopbackCapture();
        return capture.WaveFormat is not null;
    }

    internal static string SerializeReport(W101QualificationPreflightReport report) =>
        JsonSerializer.Serialize(report, new JsonSerializerOptions(JsonSerializerDefaults.Web) { WriteIndented = true });
}
