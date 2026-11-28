using System.Text.Json;
using ProjectMaelstrom.Data;
using ProjectMaelstrom.Onboarding;
using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class MaelstromCategorizedDataServiceTests : IDisposable
{
    private readonly string _tempDir = Path.Combine(
        Path.GetTempPath(),
        "maelstrom-data-service-" + Guid.NewGuid().ToString("N"));

    public MaelstromCategorizedDataServiceTests()
    {
        Directory.CreateDirectory(_tempDir);
    }

    [Fact]
    public void DefaultDataHubSeedsW101CombatKnowledgeAndWorldTopologyPacks()
    {
        using var hub = new MaelstromDataHub();
        var borrow = hub.Borrow();

        Assert.NotNull(borrow.CombatKnowledgePackJson);
        Assert.Contains("Aeon of Atavus", borrow.CombatKnowledgePackJson);

        Assert.NotNull(borrow.WorldTopologyPackJson);
        Assert.Contains("WALLARU_HOPE_SPRINGS", borrow.WorldTopologyPackJson);

        Assert.NotNull(borrow.KnowledgeDomain);
        Assert.True(borrow.KnowledgeDomain!.Revision >= 1);
        Assert.True(borrow.KnowledgeDomain.AnchorCount > 0);
        Assert.Equal("wizard101", borrow.KnowledgeDomain.GameId);
        Assert.Equal(borrow.CombatKnowledgePackJson, borrow.KnowledgeDomain.CombatKnowledgeJson);
        Assert.Equal(borrow.WorldTopologyPackJson, borrow.KnowledgeDomain.WorldTopologyJson);
    }

    [Fact]
    public void SubscribeTopicsFiltersDeliveriesByBitmaskAndStopsOnDispose()
    {
        using var hub = new MaelstromDataHub(seedDefaultW101Packs: false);

        var intentEvents = new List<DataServiceEvent>();
        var contextGovEvents = new List<DataServiceEvent>();

        var intentSub = hub.SubscribeTopics(DataTopic.Intent, ev => intentEvents.Add(ev));
        using var contextGovSub = hub.SubscribeTopics(
            DataTopic.Context | DataTopic.Governance,
            ev => contextGovEvents.Add(ev));

        hub.PublishResources(r => r with
        {
            WizardLevel = 42,
            WizardSchool = "Storm",
            EnergyCurrent = 88,
        });
        hub.PublishActions(a => a with
        {
            ActiveActionKind = "CastSpell",
            InputLeaseHeld = true,
        });

        Assert.Empty(intentEvents);
        Assert.Empty(contextGovEvents);

        hub.PublishIntent(i => i with
        {
            ActiveQuestZone = "UNICORN_WAY",
            ActiveQuestTarget = "Lady Oriel",
        });

        Assert.Single(intentEvents);
        Assert.Equal(DataTopic.Intent, intentEvents[0].ChangedTopics);
        Assert.Equal("Lady Oriel", intentEvents[0].Borrow.IntentDomain?.ActiveQuestTarget);
        Assert.Empty(contextGovEvents);

        hub.PublishContext(c => c with
        {
            Grounded = true,
            Zone = "COMMONS",
        });
        hub.PublishGovernance(g => g with
        {
            OperatingMode = "Safe",
            MayDispatch = false,
        });

        Assert.Single(intentEvents);
        Assert.Equal(2, contextGovEvents.Count);
        Assert.Equal(DataTopic.Context, contextGovEvents[0].ChangedTopics);
        Assert.Equal("COMMONS", contextGovEvents[0].Borrow.ContextDomain?.Zone);
        Assert.Equal(DataTopic.Governance, contextGovEvents[1].ChangedTopics);
        Assert.Equal("Safe", contextGovEvents[1].Borrow.GovernanceDomain?.OperatingMode);

        intentSub.Dispose();
        hub.PublishIntent(i => i with { ActiveQuestTarget = "Ceren Nightchant" });

        Assert.Single(intentEvents);
    }

    [Fact]
    public void SaveAndLoadPackRoundTripsSynthesizedCardsTopologyAndCombatKnowledge()
    {
        string packDir = Path.Combine(_tempDir, "pack-roundtrip");
        var anchors = new ContextAnchorRegistry();

        const string combatJson = """{"pack_id":"w101.custom.combat","version":3,"boss_profiles":[]}""";
        const string topologyJson = """{"pack_id":"w101.custom.topo","version":2,"zones":[],"links":[],"anchors":[{"anchor_id":"a1","name":"Merle Ambrose","zone":"COMMONS"}]}""";
        const string cardsJson = """{"pack_id":"w101.custom.cards","cards":[{"id":"card-1","title":"Farm Commons"}]}""";

        var saved = OnboardingRegistry.SavePack(
            packDir,
            "wizard101",
            anchors,
            combatKnowledgeJson: combatJson,
            worldTopologyJson: topologyJson,
            synthesizedCardsJson: cardsJson);

        Assert.Equal("combat_knowledge.json", saved.CombatKnowledgeFile);
        Assert.Equal("world_topology.json", saved.WorldTopologyFile);
        Assert.Equal("synthesized_cards.json", saved.SynthesizedCardsFile);
        Assert.True(File.Exists(Path.Combine(packDir, "synthesized_cards.json")));

        using var reloadedHub = new MaelstromDataHub(seedDefaultW101Packs: false);
        var loaded = OnboardingRegistry.LoadPack(packDir, new ContextAnchorRegistry(), reloadedHub);

        Assert.NotNull(loaded);
        Assert.Equal("synthesized_cards.json", loaded!.SynthesizedCardsFile);

        var borrow = reloadedHub.Borrow();
        Assert.Equal(combatJson, borrow.CombatKnowledgePackJson);
        Assert.Equal(topologyJson, borrow.WorldTopologyPackJson);
        Assert.Equal(cardsJson, borrow.SynthesizedCardsJson);
        Assert.NotNull(borrow.KnowledgeDomain);
        Assert.Equal(combatJson, borrow.KnowledgeDomain!.CombatKnowledgeJson);
        Assert.Equal(topologyJson, borrow.KnowledgeDomain.WorldTopologyJson);
        Assert.Equal(cardsJson, borrow.KnowledgeDomain.SynthesizedCardsJson);
        Assert.Equal(1, borrow.KnowledgeDomain.AnchorCount);
    }

    [Fact]
    public void BidirectionalRustBridgeSyncPublishesIntentAndPullsResources()
    {
        using var bridge = MaelstromRustBridge.CreateOffline();
        Assert.True(bridge.IsCreated);

        using var hub = new MaelstromDataHub(bridge: bridge);

        hub.PublishIntent(i => i with
        {
            ProgressionStage = "Arc2CelestiaToKhrysalis",
            ActiveQuestObjective = "Defeat Malistaire",
            ActiveQuestZone = "DRAGONSPYRE_GREAT_SPYRE",
            TargetDeckTag = "BossFeint",
        });

        string rustSnapshotJson = bridge.SnapshotDataDomainsJson((uint)DataTopic.Intent);
        Assert.False(string.IsNullOrWhiteSpace(rustSnapshotJson));
        Assert.Contains("Defeat Malistaire", rustSnapshotJson);
        Assert.Contains("DRAGONSPYRE_GREAT_SPYRE", rustSnapshotJson);
        Assert.Contains("BossFeint", rustSnapshotJson);

        var nextResources = new DataResourcesSnapshot(
            Revision: 42,
            WizardSchool: "Death",
            WizardLevel: 170,
            HealthRatio: 0.85,
            ManaRatio: 0.90,
            EnergyCurrent: 124,
            EnergyMax: 130,
            Potions: 4,
            GoldCurrent: 350_000,
            GoldMax: 500_000,
            BackpackUsed: 45,
            BackpackMax: 80,
            HasFeintTrained: true,
            HasSkyIronHasta: true,
            ActiveDeckTag: "BossFeint",
            ActiveDeckCardCount: 14);

        string resourcesJson = JsonSerializer.Serialize(nextResources, MaelstromDataHub.DataDomainJsonOptions);
        long publishedRev = bridge.PublishDataDomainJson((uint)DataTopic.Resources, resourcesJson);
        Assert.True(publishedRev >= 42);

        var pulledBorrow = hub.PullFromRustDataServer();
        Assert.NotNull(pulledBorrow.ResourcesDomain);
        Assert.Equal(42, pulledBorrow.ResourcesDomain!.Revision);
        Assert.Equal("Death", pulledBorrow.ResourcesDomain.WizardSchool);
        Assert.Equal(170, pulledBorrow.ResourcesDomain.WizardLevel);
        Assert.Equal(124, pulledBorrow.ResourcesDomain.EnergyCurrent);
        Assert.Equal(350_000, pulledBorrow.ResourcesDomain.GoldCurrent);
        Assert.True(pulledBorrow.ResourcesDomain.HasFeintTrained);
    }

    public void Dispose()
    {
        if (Directory.Exists(_tempDir))
        {
            Directory.Delete(_tempDir, recursive: true);
        }
    }
}
