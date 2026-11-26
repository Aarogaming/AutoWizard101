namespace ProjectMaelstrom.Utilities;

/// <summary>Scene-only recognition of the game's centered inactivity dialog.</summary>
internal static class W101DisconnectDialog
{
    internal const string Scene = "Disconnected";
    internal const string VisibleFact = "wizard101.inactivity-disconnect-visible";

    internal static bool IsVisible(PetDanceMenuText text)
    {
        _ = PetDancePostGameClassifier.Classify(text, out var words);
        return IsVisible(text.ImageSize, words);
    }

    internal static bool IsVisible(Size size, PetDanceMenuWord[] words)
    {
        var panel = new RectangleF(size.Width * .33f, size.Height * .37f, size.Width * .34f, size.Height * .29f);
        if (PetDancePostGameClassifier.UniquePhrase(words, ["DISCONNECTED", "DUE", "TO", "INACTIVITY"], panel) is not { } message)
            return false;
        var heading = PetDancePostGameClassifier.UniquePhrase(words, ["ATTENTION"], panel);
        if (heading is { } title && title.Bottom < message.Top && title.Left < message.Right && title.Right > message.Left)
            return true;
        var reconnect = PetDancePostGameClassifier.UniquePhrase(words, ["RECONNECT"], panel);
        var quit = PetDancePostGameClassifier.UniquePhrase(words, ["QUIT"], panel);
        return reconnect is { } left && quit is { } right && left.Top > message.Bottom && right.Top > message.Bottom &&
            left.Right < right.Left && Math.Abs(left.Top - right.Top) < Math.Max(left.Height, right.Height);
    }
}
