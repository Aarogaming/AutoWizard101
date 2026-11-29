using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101MinigameResultReaderTests
{
    [Fact]
    public void HostReaderAcceptsOnlyCompleteFreshEventsForTheSelectedGame()
    {
        var directory = Directory.CreateTempSubdirectory("maelstrom-minigame-result-");
        var path = Path.Combine(directory.FullName, "WizardClient.log");
        try
        {
            File.WriteAllText(path, "Post-Minigame Interface loaded for Dueling_Diego with score = 263\n");
            var targetCurrent = true;
            using var reader = Assert.IsType<W101MinigameResultReader>(
                W101MinigameResultReader.Open(path, W101FairgroundsGame.DuelingDiego, () => targetCurrent));
            Assert.Null(reader.Read());

            File.AppendAllText(path, "Post-Minigame Interface loaded for Soblocks with score = 1200\n" +
                "Post-Minigame Interface loaded for Dueling_Diego with score = -1\n" +
                "Post-Minigame Interface loaded for Dueling_Diego with score = 17");
            Assert.Null(reader.Read());
            File.AppendAllText(path, "7\n");
            Assert.Equal(new W101HostMinigameResult("dueling-diego", 177), reader.Read());
            Assert.Null(W101MinigameResultReader.ResultControl(W101FairgroundsGame.DuelingDiego, null, true));

            File.AppendAllText(path, "Post-Minigame Interface loaded for Dueling_Diego with score = 178\n");
            Assert.Null(reader.Read());
            targetCurrent = false;
            Assert.Null(reader.Read());
        }
        finally { File.Delete(path); directory.Delete(); }
    }
}
