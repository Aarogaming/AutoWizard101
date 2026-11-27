using Xunit;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

/// <summary>Native world-registry reader tests: saved JSON only, candidate prompts stay
/// unverified, no client/capture/input.</summary>
public class WorldRegistryReaderTests
{
    private const string Build = "12fe6958c6b4b993856bdadca1a631263666d57c561d373c748360e43c92b960";
    private const string Zone = "WizardCity/WC_Streets/Interiors/WC_PET_Park";

    private static NavigationIdentity Identity() => new("zone", "instance", "variant",
        new string('a', 64), "pose", "input", "profile");

    private static string RegistryDocument(string build = Build, string qualification = "candidate") =>
        $$"""
        {
          "schemaVersion": 1,
          "buildSha256": "{{build}}",
          "entries": {
            "world.alias.pet": {"value": {"alias": "Pet Dance", "zone": "{{Zone}}"},
                                "qualification": "{{qualification}}", "buildSha256": "{{build}}"},
            "world.prompt.dance": {"value": {"text": "Dance Game", "destinationZone": "{{Zone}}"},
                                   "qualification": "{{qualification}}", "buildSha256": "{{build}}"},
            "world.prompt.foreign": {"value": {"text": "X", "destinationZone": "{{Zone}}"},
                                     "qualification": "candidate", "buildSha256": "other"}
          }
        }
        """;

    [Fact]
    public void PromptBecomesUnverifiedDestinationWithAliases()
    {
        var path = Path.Combine(Path.GetTempPath(), "world-reader-" + Guid.NewGuid().ToString("N") + ".json");
        try
        {
            File.WriteAllText(path, RegistryDocument());
            var view = WorldRegistryReader.Read(path, Build, Identity());
            Assert.Equal(3, view.Entries);
            Assert.Empty(view.Reasons);
            var destination = Assert.Single(view.Destinations);
            Assert.Equal("Dance Game", destination.RequiredPrompt);
            Assert.False(destination.PromptVerified);
            Assert.Equal(Zone, destination.DestinationZone);
            Assert.Contains("Pet Dance", destination.Aliases);
        }
        finally { File.Delete(path); }
    }

    [Fact]
    public void BuildMismatchReportedAndForeignEntryIgnored()
    {
        var path = Path.Combine(Path.GetTempPath(), "world-reader-" + Guid.NewGuid().ToString("N") + ".json");
        try
        {
            File.WriteAllText(path, RegistryDocument(build: "other"));
            var view = WorldRegistryReader.Read(path, Build, Identity());
            Assert.Contains("registry-build-mismatch", view.Reasons);
            Assert.Empty(view.Destinations);
        }
        finally { File.Delete(path); }
    }

    [Fact]
    public void UnqualifiedPromptNeverBecomesDestination()
    {
        var path = Path.Combine(Path.GetTempPath(), "world-reader-" + Guid.NewGuid().ToString("N") + ".json");
        try
        {
            File.WriteAllText(path, RegistryDocument(qualification: "unknown"));
            Assert.Empty(WorldRegistryReader.Read(path, Build, Identity()).Destinations);
        }
        finally { File.Delete(path); }
    }
}
