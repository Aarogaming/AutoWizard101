using System.Runtime.CompilerServices;

namespace ProjectMaelstrom.Tests;

/// <summary>Finds the repository root for tests that read repository files, independent of where the test
/// assembly was built (builds go to another folder whenever a running Maelstrom locks bin/Release).
/// Order: MAELSTROM_REPO_ROOT, then up from the test output, then up from this source file's compile-time path.</summary>
internal static class TestRepository
{
    private static readonly Lazy<string> RootPath = new(() => Find());

    internal static string Root => RootPath.Value;

    internal static string Combine(params string[] parts) => Path.Combine([Root, .. parts]);

    private static string Find([CallerFilePath] string source = "")
    {
        static bool IsRoot(string directory) =>
            File.Exists(Path.Combine(directory, "AGENTS.md")) && Directory.Exists(Path.Combine(directory, "ProjectMaelstrom"));

        var configured = Environment.GetEnvironmentVariable("MAELSTROM_REPO_ROOT");
        if (!string.IsNullOrEmpty(configured) && IsRoot(configured)) return configured;
        foreach (var start in new[] { AppContext.BaseDirectory, Path.GetDirectoryName(source) ?? "" })
            for (var directory = string.IsNullOrEmpty(start) ? null : new DirectoryInfo(start); directory is not null; directory = directory.Parent)
                if (IsRoot(directory.FullName)) return directory.FullName;
        throw new DirectoryNotFoundException("Repository root not found; set MAELSTROM_REPO_ROOT.");
    }
}
