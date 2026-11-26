using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom.Tests;

public sealed class W101PrimitiveCatalogTests
{
    private const string Valid = """
    { "schemaVersion": 1, "gameId": "wizard101", "primitives": [
      { "id": "w101.escape", "key": "ESCAPE", "description": "Escape.", "requires": { "loading": false }, "expectChanged": ["nativeIdle", "menu"] } ] }
    """;

    private static string RepoRoot()
    {
        var directory = new DirectoryInfo(AppContext.BaseDirectory);
        while (directory != null && !File.Exists(Path.Combine(directory.FullName, "games", "w101", "primitives.json"))) directory = directory.Parent;
        return directory?.FullName ?? throw new InvalidOperationException("Repository root not found.");
    }

    [Fact]
    public void ShippedCatalogLoadsAndUsesOnlyBoundKeys()
    {
        var catalog = W101PrimitiveCatalog.Load(W101PrimitiveCatalog.DefaultPath(RepoRoot()));
        Assert.NotEmpty(catalog);
        Assert.All(catalog, p => Assert.Contains(p.Key, W101PrimitiveCatalog.Keys));
        Assert.Equal("ESCAPE", W101PrimitiveCatalog.Find(catalog, "w101.escape").Key);
        Assert.All(catalog, p => Assert.True(W101PrimitiveOperation.IsCatalogAction(W101PrimitiveOperation.ToAction(p))));
    }

    [Theory]
    [InlineData("\"key\": \"ESCAPE\"", "\"key\": \"W\"")]                       // no addressed binding
    [InlineData("\"loading\": false", "\"health\": false")]                     // unknown state
    [InlineData("\"loading\": false", "\"loading\": \"no\"")]                   // non-boolean requirement
    [InlineData("[\"nativeIdle\", \"menu\"]", "[]")]                           // nothing to verify
    [InlineData("[\"nativeIdle\", \"menu\"]", "[\"menu\", \"menu\"]")]         // duplicate expectation
    [InlineData("\"id\": \"w101.escape\"", "\"id\": \"Bad Id\"")]               // id pattern
    [InlineData("\"schemaVersion\": 1", "\"schemaVersion\": 2")]
    [InlineData("\"gameId\": \"wizard101\"", "\"gameId\": \"dodge\"")]
    [InlineData("\"description\": \"Escape.\"", "\"description\": \"Escape.\", \"script\": \"x\"")] // unknown property
    [InlineData("\"description\": \"Escape.\"", "\"description\": \"Escape.\", \"key\": \"X\"")]    // duplicate property
    public void InvalidCatalogsAreRefused(string find, string replace)
    {
        Assert.Contains(find, Valid);
        Assert.ThrowsAny<Exception>(() => W101PrimitiveCatalog.Parse(Valid.Replace(find, replace)));
    }

    [Fact]
    public void DuplicateIdsAndUnknownLookupsAreRefused()
    {
        var entry = """{ "id": "w101.escape", "key": "ESCAPE", "description": "Escape.", "requires": {}, "expectChanged": ["menu"] }""";
        Assert.Throws<InvalidDataException>(() => W101PrimitiveCatalog.Parse(
            $$"""{ "schemaVersion": 1, "gameId": "wizard101", "primitives": [ {{entry}}, {{entry}} ] }"""));
        var catalog = W101PrimitiveCatalog.Parse(Valid);
        Assert.Throws<InvalidDataException>(() => W101PrimitiveCatalog.Find(catalog, "w101.teleport"));
    }

    [Fact]
    public void OnlyTheCatalogActionShapeIsAdmitted()
    {
        var primitive = W101PrimitiveCatalog.Parse(Valid)[0];
        var action = W101PrimitiveOperation.ToAction(primitive);
        Assert.True(W101PrimitiveOperation.IsCatalogAction(action));
        Assert.False(W101PrimitiveOperation.IsCatalogAction(action with { DurationMs = 300 }));
        Assert.False(W101PrimitiveOperation.IsCatalogAction(action with { Key = "W" }));
        Assert.False(W101PrimitiveOperation.IsCatalogAction(action with { Kind = "verified-control-click" }));
        Assert.False(W101PrimitiveOperation.IsCatalogAction(action with { ControlId = "w101.interaction" }));
    }

    [Fact]
    public void RequirementsAndExpectedChangesAreEvaluatedOnObservedStates()
    {
        var primitive = W101PrimitiveCatalog.Parse(Valid)[0];
        var idle = new Dictionary<string, bool?> { ["loading"] = false, ["nativeIdle"] = true, ["menu"] = false };
        var awake = new Dictionary<string, bool?> { ["loading"] = false, ["nativeIdle"] = false, ["menu"] = false };
        var loading = new Dictionary<string, bool?> { ["loading"] = true, ["nativeIdle"] = true, ["menu"] = false };
        var unknown = new Dictionary<string, bool?> { ["loading"] = false, ["nativeIdle"] = null, ["menu"] = null };
        Assert.True(W101PrimitiveOperation.RequirementsMet(primitive, idle));
        Assert.False(W101PrimitiveOperation.RequirementsMet(primitive, loading));
        Assert.False(W101PrimitiveOperation.RequirementsMet(primitive, new Dictionary<string, bool?>()));
        Assert.True(W101PrimitiveOperation.EffectObserved(primitive, idle, awake));
        Assert.False(W101PrimitiveOperation.EffectObserved(primitive, idle, idle));
        Assert.False(W101PrimitiveOperation.EffectObserved(primitive, idle, unknown)); // an unreadable state is not a change
    }

    [Fact]
    public void CliAcceptsPrimitiveOnlyWithItsOptIns()
    {
        var root = Path.GetTempPath();
        string[] args = ["--cli", "primitive", "--auto-attach-w101", "--workspace", root, "--enable-client-observation", "--enable-ui-tree",
            "--enable-module-actions", "--action", "w101.escape", "--output", Path.Combine(root, Guid.NewGuid().ToString("N") + ".json")];
        var options = MaelstromCli.Parse(args, root);
        Assert.Equal("primitive", options.Command);
        Assert.Equal("w101.escape", options.PrimitiveAction);
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args.Where(a => a != "--enable-module-actions")], root));
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse([.. args.Take(args.Length - 4), "--output", Path.Combine(root, "x.json")], root));
        string[] other = ["--cli", "module-observe", "--auto-attach-w101", "--workspace", root, "--enable-client-observation", "--enable-ui-tree",
            "--action", "w101.escape", "--output", Path.Combine(root, "y.json")];
        Assert.Throws<ArgumentException>(() => MaelstromCli.Parse(other, root));
    }
}
