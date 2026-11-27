using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Challenger-driven qualification over saved ORB/tracker detections. No native
/// capture, client, process read or input.</summary>
public class DetectionQualificationServiceTests
{
    private const string Build = "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960";

    private static string Saved(string sources, long at = 100, string value = "Creeper") =>
        "{\"schemaVersion\":1,\"detections\":[" + string.Join(",",
            sources.Split('|').Select(source =>
                $"{{\"label\":\"{value}\",\"source\":\"{source}\",\"dependencies\":[\"{source}-exemplar\"],"
                + $"\"frameId\":\"f0\",\"buildSha256\":\"{Build}\",\"confidence\":0.9,\"observedAtMs\":{at}}}")) + "]}";

    private static string Write(string json)
    {
        var path = Path.Combine(Path.GetTempPath(), "detection-" + Guid.NewGuid().ToString("N") + ".json");
        File.WriteAllText(path, json);
        return path;
    }

    private static FactSpec Spec(long maxAge = 1000) => new("enemy.test", maxAge, 5000);

    [Fact]
    public void TwoIndependentChannels_Corroborate()
    {
        var path = Write(Saved("orb+ransac|temporal-tracker"));
        try
        {
            var candidates = DetectionQualificationService.ReadSaved(path, Build, Spec().Fact);
            Assert.Equal(2, candidates.Count);
            var verdict = DetectionQualificationService.Qualify(candidates, Spec(), 200,
                new W101RecognitionChallenger(), "f0", Build);
            Assert.True(verdict.Qualified);
            Assert.Equal(RecognitionStatus.Corroborated, verdict.Verdict!.Status);
            Assert.Equal(2, verdict.Candidates);
        }
        finally { File.Delete(path); }
    }

    [Fact]
    public void OneChannel_RemainsUnverified()
    {
        var path = Write(Saved("orb+ransac"));
        try
        {
            var verdict = DetectionQualificationService.Qualify(
                DetectionQualificationService.ReadSaved(path, Build, Spec().Fact), Spec(), 200,
                new W101RecognitionChallenger(), "f0", Build);
            Assert.False(verdict.Qualified);
            Assert.Equal(RecognitionStatus.Unverified, verdict.Verdict!.Status);
        }
        finally { File.Delete(path); }
    }

    [Fact]
    public void StaleAndForeignBuild_FailClosed()
    {
        var stale = Write(Saved("orb+ransac|temporal-tracker", at: 0));
        try
        {
            var verdict = DetectionQualificationService.Qualify(
                DetectionQualificationService.ReadSaved(stale, Build, Spec().Fact), Spec(maxAge: 50), 1000,
                new W101RecognitionChallenger(), "f0", Build);
            Assert.False(verdict.Qualified);
        }
        finally { File.Delete(stale); }
        var foreign = Write(Saved("orb+ransac").Replace(Build, new string('b', 64)));
        try { Assert.Throws<InvalidDataException>(() => DetectionQualificationService.ReadSaved(foreign, Build, Spec().Fact)); }
        finally { File.Delete(foreign); }
    }
}
