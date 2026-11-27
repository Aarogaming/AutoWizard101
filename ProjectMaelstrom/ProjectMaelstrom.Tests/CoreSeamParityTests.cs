using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Onboarding;
using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

/// <summary>Read-only parity checks for the shared core-seam fixture. No production wiring or live work.</summary>
public sealed class CoreSeamParityTests
{
    private static JsonElement Fixture()
    {
        using var document = JsonDocument.Parse(
            File.ReadAllText(TestRepository.Combine("tools", "fixtures", "core_seam_parity_v1.json")));
        return document.RootElement.Clone();
    }

    [Fact]
    public void DataBorrowContractMatchesSharedFixture()
    {
        var expected = Fixture().GetProperty("dataBorrow");
        long ToTicks(double ms) => (long)(ms * TimeSpan.TicksPerMillisecond);
        var borrow = new DataBorrow(
            Sequence: expected.GetProperty("sequence").GetInt64(),
            TransitionEpoch: expected.GetProperty("transitionEpoch").GetInt64(),
            ObservedUtcTicks: ToTicks(expected.GetProperty("observedMs").GetDouble()),
            MaxStalenessMs: expected.GetProperty("maxStalenessMs").GetInt32(),
            Loading: expected.GetProperty("loading").GetBoolean(),
            Grounded: expected.GetProperty("grounded").GetBoolean(),
            Location: expected.GetProperty("location").GetString(),
            MetaTags: Array.Empty<string>(),
            LatestVision: null,
            LatestFacts: null);

        long now = ToTicks(expected.GetProperty("nowMs").GetDouble());
        long epoch = borrow.TransitionEpoch;
        long staleEpoch = expected.GetProperty("staleEpoch").GetInt64();
        long staleNow = now + TimeSpan.FromMilliseconds(borrow.MaxStalenessMs + 1.0).Ticks;

        Assert.Equal(expected.GetProperty("canActFresh").GetBoolean(), borrow.CanAct(now, epoch));
        Assert.Equal(expected.GetProperty("canActStaleEpoch").GetBoolean(), borrow.CanAct(now, staleEpoch));
        Assert.Equal(expected.GetProperty("canActStaleTime").GetBoolean(), borrow.CanAct(staleNow, epoch));
        var loading = borrow with { Loading = true };
        Assert.Equal(expected.GetProperty("canActLoading").GetBoolean(), loading.CanAct(now, epoch));
    }

    [Fact]
    public void JobDeckContractMatchesSharedIpcLine()
    {
        var line = Fixture().GetProperty("ipcLine");
        var request = new JobDeckRequest(line.GetProperty("command").GetString()!, JsonSerializer.SerializeToElement(new { }));
        Assert.Equal("borrow", request.Command);

        var reply = new JobDeckReply(true);
        using var serialized = JsonDocument.Parse(
            JsonSerializer.Serialize(reply, new JsonSerializerOptions(JsonSerializerDefaults.Web)));
        Assert.Equal(line.GetProperty("schemaVersion").GetInt32(), serialized.RootElement.GetProperty("schemaVersion").GetInt32());
        Assert.Equal(line.GetProperty("ok").GetBoolean(), serialized.RootElement.GetProperty("ok").GetBoolean());
    }

    [Fact]
    public void PackManifestShapeMatchesSharedFixture()
    {
        var expected = Fixture().GetProperty("packManifest");
        var directory = Path.Combine(Path.GetTempPath(), "maelstrom-core-parity-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(directory);
        try
        {
            using var anchors = new ContextAnchorRegistry();
            var manifest = OnboardingRegistry.SavePack(directory, expected.GetProperty("gameId").GetString()!, anchors);
            using var saved = JsonDocument.Parse(File.ReadAllText(Path.Combine(directory, "pack.json")));
            var actual = saved.RootElement;
            Assert.Equal(expected.GetProperty("schemaVersion").GetInt32(), actual.GetProperty("schemaVersion").GetInt32());
            Assert.Equal(expected.GetProperty("gameId").GetString(), actual.GetProperty("gameId").GetString());
            Assert.Empty(actual.GetProperty("routes").EnumerateArray());
            Assert.Empty(actual.GetProperty("anchors").EnumerateArray());
            Assert.Empty(actual.GetProperty("capabilityNames").EnumerateArray());
            Assert.NotNull(manifest);
        }
        finally
        {
            if (Directory.Exists(directory)) Directory.Delete(directory, true);
        }
    }
}
