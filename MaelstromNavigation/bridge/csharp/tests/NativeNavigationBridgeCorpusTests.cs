using System.Globalization;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

/// <summary>C# host parity over the saved waypoint corpus; no input, capture or game access.</summary>
public sealed class NativeNavigationBridgeCorpusTests
{
    private const string Corpus = "ProjectMaelstrom/ProjectMaelstrom.Tests/TestData/RustParity/waypoint-observations-v1.tsv";

    private static double Number(string value) => double.Parse(value, CultureInfo.InvariantCulture);

    [Fact]
    public void SavedCorpusAgreesWithNativeBridgeOrReportsNativeAbsentConsistently()
    {
        var lines = File.ReadAllLines(TestRepository.Combine(Corpus.Split('/')));
        var savedCase = lines.First(line => line.StartsWith("case\t", StringComparison.Ordinal)).Split('\t');
        var invalidObservation = lines.First(line => line.StartsWith("obs\tNaN\t", StringComparison.Ordinal)).Split('\t');
        var validObservation = lines.First(line => line.StartsWith("obs\t0\t0\t0\t0\t", StringComparison.Ordinal)).Split('\t');

        var destination = new PathPoint(Number(savedCase[2]), Number(savedCase[3]), Number(savedCase[4]), 25);
        var validRoute = new[] { new PathPoint(0, 0, 0, 25), destination };
        var invalidRoute = new[]
        {
            new PathPoint(Number(invalidObservation[1]), Number(invalidObservation[2]), Number(invalidObservation[3]), 25),
            destination,
        };

        var valid = NativeNavigationBridge.ValidateWaypoints(validRoute);
        var invalid = NativeNavigationBridge.ValidateWaypoints(invalidRoute);
        var heading = NativeNavigationBridge.ResolveHeading(
            Number(validObservation[4]),
            new[]
            {
                new DirectionInfluence("saved-corpus", Number(validObservation[4]), 1.0, 1.0, "saved-waypoint-observations"),
            });

        if (valid is null)
        {
            Assert.Null(invalid);
            Assert.Null(heading);
            return;
        }

        Assert.True(valid.Value);
        Assert.False(invalid!.Value);
        Assert.True(heading.HasValue && double.IsFinite(heading.Value));
        Assert.InRange(Math.Abs(heading.Value - Number(validObservation[4])), 0.0, 1e-6 + Math.Abs(Number(validObservation[10])));
    }
}
