namespace ProjectMaelstrom.Utilities;

internal static class W101PotionMotionPanels
{
    internal const string Instructions = "PotionMotionInstructions";
    internal const string Board = "PotionMotionBoard";
    internal const string Scores = "PotionMotionScores";
    internal const string Rewards = "PotionMotionRewards";
    internal const string SelectControl = "fairgrounds.selector.potion-motion";
    internal const string PlayControl = "fairgrounds.potion-motion.play";
    internal const string CloseControl = "fairgrounds.potion-motion.close";
    internal const string RewardControl = "fairgrounds.potion-motion.continue-rewards";

    internal static bool IsPanel(string scene) => scene is Instructions or Board or Scores or Rewards;

    internal static RectangleF? FindHighScoresClose(Bitmap image, PetDanceMenuWord[] words, W101FairgroundsGame? game = null)
    {
        var width = image.Width;
        var height = image.Height;
        var header = RectangleF.FromLTRB(width * .40f, height * .38f, width * .60f, height * .51f);
        var title = PetDancePostGameClassifier.UniquePhrase(words,
            (game ?? W101FairgroundsGame.PotionMotion).Name.ToUpperInvariant().Split(' '), header);
        var scores = PetDancePostGameClassifier.UniquePhrase(words, ["HIGH", "SCORES"], header);
        if (title is null || scores is null || title.Value.Bottom >= scores.Value.Top) return null;

        // The retained scores panel places its close disc on the shared play
        // footer. Independently confirm its red X in that narrow strip.
        var footer = new RectangleF(width * .48f, height * .75f, width * .04f, height * .026f);
        return FindClose(image, footer);
    }

    internal static ModuleVisualRecognition? Recognize(Bitmap image, ModuleVisualFrame frame, PetDanceMenuWord[] words)
    {
        var width = image.Width;
        var height = image.Height;
        var titleRegion = new RectangleF(width * .32f, height * .15f, width * .36f, height * .46f);
        if (PetDancePostGameClassifier.UniquePhrase(words, ["POTION", "MOTION"], titleRegion) is not { } title)
            return null;
        var footer = RectangleF.FromLTRB(width * .30f, title.Bottom + height * .12f, width * .69f, height * .86f);
        var level = PetDancePostGameClassifier.UniquePhrase(words, ["LEVEL"], footer);
        var scores = PetDancePostGameClassifier.UniquePhrase(words, ["SCORES"], footer);
        var highScores = PetDancePostGameClassifier.UniquePhrase(words, ["HIGH", "SCORES"],
            RectangleF.FromLTRB(width * .32f, title.Bottom, width * .68f, title.Bottom + height * .16f));
        var play = PetDancePostGameClassifier.UniquePhrase(words, ["PLAY"], footer);

        bool OnSameRow(RectangleF first, RectangleF second) =>
            Math.Abs(first.Top + first.Height / 2 - second.Top - second.Height / 2) <= Math.Max(first.Height, second.Height);
        ModuleVisualRecognition Panel(string scene, params ModuleVisualControl[] controls) =>
            new(frame, scene, controls, [], "potion-motion-title-and-footer");

        if (play is { } button && (scores is { } scoreButton && OnSameRow(button, scoreButton) || highScores is not null))
        {
            var controls = new List<ModuleVisualControl>();
            if (highScores is null && W101ConjurationInstructions.HasPlayAppearance(image, button))
                controls.Add(new(PlayControl, button));
            if (FindClose(image, button) is { } close)
                controls.Add(new(CloseControl, close));
            return Panel(highScores is null ? Instructions : Scores, controls.ToArray());
        }
        if (level is { } levelWord && words.Any(word => OnSameRow(word.Bounds, levelWord) &&
            word.Bounds.Left >= width * .34f && word.Bounds.Right <= width * .67f &&
            int.TryParse(word.Text, out _)))
            return FindClose(image, levelWord) is { } close ? Panel(Board, new ModuleVisualControl(CloseControl, close)) : Panel(Board);
        return null;
    }

    private static RectangleF? FindClose(Bitmap image, RectangleF footer)
    {
        var y = footer.Top + footer.Height / 2;
        var width = image.Width;
        var region = Rectangle.FromLTRB((int)(width * .65f), (int)(y - width * .03f),
            (int)(width * .80f), (int)(y + width * .03f));
        return W101FairgroundsClose.FindInRegion(image, region, y, width * .14f, shadedArtwork: true);
    }
}
