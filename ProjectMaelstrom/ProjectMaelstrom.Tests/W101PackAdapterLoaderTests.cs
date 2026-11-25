using ProjectMaelstrom.Utilities;
using Xunit;

namespace ProjectMaelstrom.Tests;

public class W101PackAdapterLoaderTests : IDisposable
{
    private readonly string _directory = Path.Combine(Path.GetTempPath(), "maelstrom-pack-" + Guid.NewGuid().ToString("N"));

    public W101PackAdapterLoaderTests() => Directory.CreateDirectory(_directory);

    public void Dispose() => Directory.Delete(_directory, recursive: true);

    private string Write(string json)
    {
        var path = Path.Combine(_directory, Guid.NewGuid().ToString("N") + ".json");
        File.WriteAllText(path, json);
        return path;
    }

    private static string Pack(string actions, string version = "2") =>
        "{\"schema_version\":" + version + ",\"actions\":" + actions + "}";

    private const string Good = "{\"id\":\"walk\",\"title\":\"Walk\",\"key\":\"W\",\"duration_ms\":50}";

    [Fact]
    public void ValidActions_AreParsed()
    {
        var actions = W101PackAdapterLoader.ParseActions(Write(Pack("[" + Good +
            ",{\"id\":\"turn.left\",\"title\":\"Turn\",\"key\":\"A_1\",\"duration_ms\":1000}]")));
        Assert.Equal(2, actions.Count);
        Assert.Equal(new PackBoundAction("walk", "W", 50), actions[0]);
        Assert.Equal(new PackBoundAction("turn.left", "A_1", 1000), actions[1]);
    }

    [Fact]
    public void PackWithoutActions_IsEmpty_NotAnError() =>
        Assert.Empty(W101PackAdapterLoader.ParseActions(Write("{\"schema_version\":1}")));

    [Theory]
    [InlineData("[{\"id\":\"walk\",\"title\":\"Walk\",\"key\":\"w\",\"duration_ms\":50}]")]
    [InlineData("[{\"id\":\"walk\",\"title\":\"Walk\",\"key\":\"\",\"duration_ms\":50}]")]
    [InlineData("[{\"id\":\"walk\",\"title\":\"Walk\",\"key\":\"W\",\"duration_ms\":0}]")]
    [InlineData("[{\"id\":\"walk\",\"title\":\"Walk\",\"key\":\"W\",\"duration_ms\":1001}]")]
    [InlineData("[{\"id\":\"walk\",\"title\":\"Walk\",\"key\":\"W\",\"duration_ms\":50.5}]")]
    [InlineData("[{\"id\":\"walk\",\"title\":\"Walk\",\"key\":\"W\",\"duration_ms\":\"50\"}]")]
    [InlineData("[{\"id\":\"Walk\",\"title\":\"Walk\",\"key\":\"W\",\"duration_ms\":50}]")]
    [InlineData("[{\"id\":\"walk\",\"title\":\"   \",\"key\":\"W\",\"duration_ms\":50}]")]
    [InlineData("[{\"id\":\"walk\",\"title\":\"Walk\",\"key\":\"W\"}]")]
    [InlineData("[{\"id\":\"walk\",\"title\":\"Walk\",\"key\":\"W\",\"duration_ms\":50,\"x\":1}]")]
    [InlineData("[{\"id\":7,\"title\":\"Walk\",\"key\":\"W\",\"duration_ms\":50}]")]
    [InlineData("[1]")]
    [InlineData("{}")]
    public void MalformedActions_AreRejected_NotSkipped(string actions) =>
        Assert.Throws<InvalidDataException>(() => W101PackAdapterLoader.ParseActions(Write(Pack(actions))));

    [Fact]
    public void DuplicateIds_AreRejected() =>
        Assert.Throws<InvalidDataException>(() => W101PackAdapterLoader.ParseActions(Write(Pack("[" + Good + "," + Good + "]"))));

    [Fact]
    public void OverlongKeyAndTitle_AreRejected()
    {
        var key = new string('A', 33);
        Assert.Throws<InvalidDataException>(() => W101PackAdapterLoader.ParseActions(Write(Pack(
            "[{\"id\":\"a\",\"title\":\"T\",\"key\":\"" + key + "\",\"duration_ms\":5}]"))));
        var title = new string('t', 121);
        Assert.Throws<InvalidDataException>(() => W101PackAdapterLoader.ParseActions(Write(Pack(
            "[{\"id\":\"a\",\"title\":\"" + title + "\",\"key\":\"A\",\"duration_ms\":5}]"))));
    }

    [Fact]
    public void ActionsRequireSchemaVersion2()
    {
        Assert.Throws<InvalidDataException>(() => W101PackAdapterLoader.ParseActions(Write(Pack("[" + Good + "]", "1"))));
        Assert.Throws<InvalidDataException>(() => W101PackAdapterLoader.ParseActions(Write("{\"actions\":[" + Good + "]}")));
        Assert.Throws<InvalidDataException>(() => W101PackAdapterLoader.ParseActions(Write(Pack("[" + Good + "]", "\"2\""))));
    }

    [Fact]
    public void ActionCountLimit_IsEnforcedAtTheBoundary()
    {
        static string Many(int count) => "[" + string.Join(",", Enumerable.Range(0, count).Select(i =>
            "{\"id\":\"a" + i + "\",\"title\":\"T\",\"key\":\"A\",\"duration_ms\":5}")) + "]";
        Assert.Throws<InvalidDataException>(() =>
            W101PackAdapterLoader.ParseActions(Write(Pack(Many(W101PackAdapterLoader.MaximumActions + 1)))));
        Assert.Equal(W101PackAdapterLoader.MaximumActions,
            W101PackAdapterLoader.ParseActions(Write(Pack(Many(W101PackAdapterLoader.MaximumActions)))).Count);
    }

    [Fact]
    public void RootThatIsNotAnObject_IsRejected() =>
        Assert.Throws<InvalidDataException>(() => W101PackAdapterLoader.ParseActions(Write("[]")));

    [Fact]
    public void OversizedPack_IsRejected_BeforeParsing()
    {
        var path = Write("{\"schema_version\":1,\"pad\":\"" + new string('x', W101PackAdapterLoader.MaximumPackBytes) + "\"}");
        Assert.Throws<InvalidDataException>(() => W101PackAdapterLoader.ParseActions(path));
    }

    [Fact]
    public void BlankPathAndMissingFile_AreRejected()
    {
        Assert.Throws<ArgumentException>(() => W101PackAdapterLoader.ParseActions(" "));
        Assert.Throws<FileNotFoundException>(() => W101PackAdapterLoader.ParseActions(Path.Combine(_directory, "missing.json")));
    }

    [Fact]
    public void Bind_ValidatesBeforeTouchingTheAdapter()
    {
        // An unattached adapter throws InvalidOperationException from adapter.Actions. A malformed pack must
        // fail on validation first, with InvalidDataException.
        var adapter = new W101Adapter(_directory, _directory);
        Assert.Throws<InvalidDataException>(() => W101PackAdapterLoader.Bind(
            Write(Pack("[{\"id\":\"walk\",\"title\":\"Walk\",\"key\":\"w\",\"duration_ms\":50}]")), adapter));
        Assert.Throws<ArgumentNullException>(() => W101PackAdapterLoader.Bind(Write(Pack("[]")), null!));
    }
}
