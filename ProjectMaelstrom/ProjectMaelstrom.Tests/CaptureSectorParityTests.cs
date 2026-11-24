using System.Text.Json;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class CaptureSectorParityTests
{
    [Fact]
    public void NativeSectorBoundsAndProfileUnionsMatchTheSharedFixture()
    {
        using var fixture = OpenFixture();
        var root = fixture.RootElement;
        Assert.Equal(1, root.GetProperty("schema_version").GetInt32());
        var layouts = root.GetProperty("cases").EnumerateArray().ToArray();
        Assert.NotEmpty(layouts);

        foreach (var layout in layouts)
        {
            var dimensions = layout.GetProperty("size");
            var size = new Size(dimensions[0].GetInt32(), dimensions[1].GetInt32());
            var sectors = layout.GetProperty("sectors").EnumerateArray().Select(RectangleFromEdges);
            Assert.Equal(sectors, Enumerable.Range(1, 9).Select(sector => ScreenSearchGrid.Sector(size, sector)));

            var profiles = layout.GetProperty("profile_regions");
            Assert.Equal(Enum.GetValues<CaptureSectorProfile>().Length, profiles.EnumerateObject().Count());
            foreach (var profile in Enum.GetValues<CaptureSectorProfile>())
            {
                var expected = profiles.GetProperty(profile.ToString()).EnumerateArray().Select(RectangleFromEdges);
                var actual = ScreenSearchGrid.Regions(size, ScreenSearchGrid.Profile(profile));
                Assert.Equal(expected, actual);
            }
        }
    }

    [Fact]
    public void NativeCadenceMatchesTheSharedFixture()
    {
        using var fixture = OpenFixture();
        var cases = fixture.RootElement.GetProperty("cadence").GetProperty("cases").EnumerateArray().ToArray();
        Assert.NotEmpty(cases);
        foreach (var example in cases)
        {
            var sampler = new CaptureFrameRate(example.GetProperty("rate_hz").GetDouble());
            var delivered = example.GetProperty("source_us").EnumerateArray()
                .Select((timestamp, index) => (Milliseconds: timestamp.GetInt64() / 1000d, Index: index))
                .Where(frame => sampler.Take(frame.Milliseconds))
                .Select(frame => frame.Index)
                .ToArray();
            var expected = example.GetProperty("delivered_indices").EnumerateArray().Select(index => index.GetInt32());
            Assert.True(expected.SequenceEqual(delivered),
                $"Unexpected delivery indices for {example.GetProperty("name").GetString()}: {string.Join(", ", delivered)}");
        }
    }

    private static JsonDocument OpenFixture()
    {
        var path = Path.Combine(AppContext.BaseDirectory, "TestData", "Capture", "capture_sector_parity_v1.json");
        return JsonDocument.Parse(File.ReadAllBytes(path));
    }

    private static Rectangle RectangleFromEdges(JsonElement edges) => Rectangle.FromLTRB(
        edges[0].GetInt32(), edges[1].GetInt32(), edges[2].GetInt32(), edges[3].GetInt32());
}
