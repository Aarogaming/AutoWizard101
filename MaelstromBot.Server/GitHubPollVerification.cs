using Dapper;
using Microsoft.Data.Sqlite;

namespace MaelstromBot.Server;

/// <summary>Offline check of the production poller against a temporary database.</summary>
internal static class GitHubPollVerification
{
    internal static async Task<int> RunAsync()
    {
        var database = Path.GetTempFileName();
        try
        {
            var connectionString = new SqliteConnectionStringBuilder
            { DataSource = database, Pooling = false, DefaultTimeout = 5 }.ToString();
            using var owner = new SqliteConnection(connectionString);
            owner.Execute("""
                CREATE TABLE jobs (id TEXT PRIMARY KEY, source_sha TEXT, github_delivery TEXT,
                    status TEXT, created_utc TEXT, updated_utc TEXT, payload TEXT);
                """);
            using var budget = new CancellationTokenSource(TimeSpan.FromSeconds(10));
            var start = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var workers = Enumerable.Range(0, 6).Select(async _ =>
            {
                await start.Task;
                using var connection = new SqliteConnection(connectionString);
                return await GitHubPoller.TryEnqueueAsync(connection, "fixture-sha", budget.Token);
            }).ToArray();
            start.SetResult();
            var results = await Task.WhenAll(workers);
            if (results.Count(id => id is not null) != 1 ||
                owner.QuerySingle<int>("SELECT COUNT(*) FROM jobs WHERE status='queued'") != 1)
                throw new InvalidDataException("A concurrent poll enqueued the same SHA more than once.");
            owner.Execute("UPDATE jobs SET status='complete'");
            if (await GitHubPoller.TryEnqueueAsync(owner, "fixture-sha", budget.Token) is not null ||
                owner.QuerySingle<string>("SELECT status FROM jobs") != "complete")
                throw new InvalidDataException("A duplicate poll altered the existing job.");

            var standard = TimeSpan.FromSeconds(300);
            for (var index = 0; index <= 100; index++)
            {
                var sample = index / 100d;
                var delay = GitHubPoller.PollDelay(300, sample);
                var pair = GitHubPoller.PollDelay(300, 1 - sample);
                if (delay < TimeSpan.FromSeconds(270) || delay > TimeSpan.FromSeconds(330) ||
                    Math.Abs((delay + pair - standard * 2).Ticks) > 1)
                    throw new InvalidDataException("The poll delay exceeded its per-cycle or paired drift bounds.");
            }
            Console.WriteLine("GitHub poll contracts passed: one queued job, duplicate preserves status, and jitter within 10%.");
            return 0;
        }
        catch (Exception error)
        {
            Console.Error.WriteLine(error.Message);
            return 1;
        }
        finally { File.Delete(database); }
    }
}
