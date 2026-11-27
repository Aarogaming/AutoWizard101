namespace ProjectMaelstrom.Utilities;

internal sealed record W101FairgroundsGame(string Id, string Name, string ScenePrefix)
{
    internal static readonly W101FairgroundsGame PotionMotion = new("potion-motion", "Potion Motion", "PotionMotion");
    internal static readonly W101FairgroundsGame Conjuration = new("conjuration", "Conjuration", "Conjuration");
    internal static readonly W101FairgroundsGame SorceryStones = new("sorcery-stones", "Sorcery Stones", "SorceryStones");
    internal static readonly W101FairgroundsGame ChooChooZoo = new("choo-choo-zoo", "Choo-Choo Zoo", "ChooChooZoo");
    internal static readonly W101FairgroundsGame DuelingDiego = new("dueling-diego", "Dueling Diego", "DuelingDiego");
    internal static readonly W101FairgroundsGame DoodleDoug = new("doodle-doug", "Doodle Doug", "DoodleDoug");
    internal static readonly W101FairgroundsGame SkullRiders = new("skull-riders", "Skull Riders", "SkullRiders");
    internal static readonly W101FairgroundsGame HotShots = new("hot-shots", "Hot Shots", "HotShots");

    internal static W101FairgroundsGame? ForInspection(string id) => id switch
    {
        "sorcery-stones" => SorceryStones,
        "choo-choo-zoo" => ChooChooZoo,
        "doodle-doug" => DoodleDoug,
        "skull-riders" => SkullRiders,
        "hot-shots" => HotShots,
        _ => null
    };

    /// <summary>Games the routine host can play (inspection games plus migrated proven players).</summary>
    internal static W101FairgroundsGame? ForPlay(string id) => id switch { "potion-motion" => PotionMotion, "conjuration" => Conjuration, "dueling-diego" => DuelingDiego, _ => ForInspection(id) };

    internal string Instructions => ScenePrefix + "Instructions";
    internal string Board => ScenePrefix + "Board";
    internal string Scores => ScenePrefix + "Scores";
    internal string Rewards => ScenePrefix + "Rewards";

    internal ModuleAction Select => Click($"select-{Id}", $"fairgrounds.selector.{Id}");
    internal ModuleAction Play => Click($"play-{Id}", $"fairgrounds.{Id}.play");
    internal ModuleAction Close => Click($"close-{Id}", $"fairgrounds.{Id}.close");
    internal ModuleAction NextPage => Click($"next-page-{Id}", $"fairgrounds.{Id}.next-page");
    internal ModuleAction ContinueRewards => Click($"continue-{Id}-rewards", $"fairgrounds.{Id}.continue-rewards");

    private static ModuleAction Click(string action, string control) =>
        new($"fairgrounds.{action}", "verified-control-click", null, 80, control);
}
