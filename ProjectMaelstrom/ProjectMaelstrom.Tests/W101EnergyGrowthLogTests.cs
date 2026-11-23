using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101EnergyGrowthLogTests
{
    private static string TempPath() => Path.Combine(Path.GetTempPath(), "maelstrom-energy-growth-" + Guid.NewGuid().ToString("N") + ".jsonl");

    [Fact]
    public void AppendsAndReadsBackAnEnergySample()
    {
        var path = TempPath();
        try
        {
            var sample = new W101EnergyGrowthSample(DateTime.UtcNow.Ticks, EnergyCurrent: 40, EnergyMax: 120, EnergyPercent: 33.3);
            W101EnergyGrowthLog.Append(path, sample);
            var all = W101EnergyGrowthLog.ReadAll(path);
            var read = Assert.Single(all);
            Assert.Equal(sample.ObservedUtcTicks, read.ObservedUtcTicks);
            Assert.Equal(40, read.EnergyCurrent);
            Assert.Equal(120, read.EnergyMax);
            Assert.Equal(33.3, read.EnergyPercent);
        }
        finally { File.Delete(path); }
    }

    [Fact]
    public void AppendsAndReadsBackAGrowthStageSample()
    {
        var path = TempPath();
        try
        {
            var sample = new W101EnergyGrowthSample(DateTime.UtcNow.Ticks, PlantId: "bed-3-slot-12", GrowthStage: "elder plant");
            W101EnergyGrowthLog.Append(path, sample);
            var read = Assert.Single(W101EnergyGrowthLog.ReadAll(path));
            Assert.Equal("bed-3-slot-12", read.PlantId);
            Assert.Equal("elder plant", read.GrowthStage);
        }
        finally { File.Delete(path); }
    }

    [Fact]
    public void AppendsMultipleLinesInOrder()
    {
        var path = TempPath();
        try
        {
            for (var i = 0; i < 5; i++)
                W101EnergyGrowthLog.Append(path, new(DateTime.UtcNow.Ticks + i, EnergyCurrent: i));
            var all = W101EnergyGrowthLog.ReadAll(path);
            Assert.Equal(5, all.Count);
            for (var i = 0; i < 5; i++) Assert.Equal(i, all[i].EnergyCurrent);
        }
        finally { File.Delete(path); }
    }

    [Theory]
    [InlineData(0)]
    [InlineData(-1)]
    public void RejectsNonPositiveTimestamp(long ticks) =>
        Assert.Throws<InvalidDataException>(() => W101EnergyGrowthLog.Append(TempPath(), new(ticks, EnergyCurrent: 10)));

    [Fact]
    public void RejectsASampleWithNoObservedFields() =>
        Assert.Throws<InvalidDataException>(() => W101EnergyGrowthLog.Append(TempPath(), new(DateTime.UtcNow.Ticks)));

    [Theory]
    [InlineData(double.NaN, null, null)]
    [InlineData(double.PositiveInfinity, null, null)]
    [InlineData(-1.0, null, null)]
    [InlineData(null, 0.0, null)]
    [InlineData(null, -5.0, null)]
    [InlineData(null, null, 101.0)]
    [InlineData(null, null, -1.0)]
    [InlineData(50.0, 10.0, null)]
    public void RejectsInvalidEnergyValues(double? current, double? max, double? percent) =>
        Assert.Throws<InvalidDataException>(() => W101EnergyGrowthLog.Append(TempPath(),
            new(DateTime.UtcNow.Ticks, current, max, percent)));

    [Fact]
    public void RejectsAnUnofficialGrowthStageName() =>
        Assert.Throws<InvalidDataException>(() => W101EnergyGrowthLog.Append(TempPath(),
            new(DateTime.UtcNow.Ticks, GrowthStage: "budding")));

    [Theory]
    [InlineData("seed")]
    [InlineData("seedling")]
    [InlineData("young plant")]
    [InlineData("mature plant")]
    [InlineData("elder plant")]
    public void AcceptsEachOfficialGrowthStageName(string stage)
    {
        var path = TempPath();
        try
        {
            W101EnergyGrowthLog.Append(path, new(DateTime.UtcNow.Ticks, GrowthStage: stage));
            Assert.Equal(stage, Assert.Single(W101EnergyGrowthLog.ReadAll(path)).GrowthStage);
        }
        finally { File.Delete(path); }
    }

    [Fact]
    public void RejectsAnOverlongPlantId() =>
        Assert.Throws<InvalidDataException>(() => W101EnergyGrowthLog.Append(TempPath(),
            new(DateTime.UtcNow.Ticks, EnergyCurrent: 1, PlantId: new string('a', 129))));

    [Fact]
    public void ReadAllToleratesAMalformedTrailingLine()
    {
        var path = TempPath();
        try
        {
            W101EnergyGrowthLog.Append(path, new(DateTime.UtcNow.Ticks, EnergyCurrent: 5));
            File.AppendAllText(path, "{not valid json\n");
            var all = W101EnergyGrowthLog.ReadAll(path);
            Assert.Single(all);
        }
        finally { File.Delete(path); }
    }

    [Fact]
    public void ReadAllReturnsEmptyForAMissingFile() =>
        Assert.Empty(W101EnergyGrowthLog.ReadAll(TempPath()));

    [Fact]
    public void AppendCreatesTheDirectoryIfMissing()
    {
        var directory = Path.Combine(Path.GetTempPath(), "maelstrom-energy-growth-dir-" + Guid.NewGuid().ToString("N"));
        var path = Path.Combine(directory, "log.jsonl");
        try
        {
            W101EnergyGrowthLog.Append(path, new(DateTime.UtcNow.Ticks, EnergyCurrent: 1));
            Assert.True(File.Exists(path));
        }
        finally { Directory.Delete(directory, recursive: true); }
    }
}
