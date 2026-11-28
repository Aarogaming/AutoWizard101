using ProjectMaelstrom.Utilities;

namespace ProjectMaelstrom;

internal static class Program
{
    /// <summary>
    ///  The main entry point for the application.
    /// </summary>
    [STAThread]
    static void Main(string[] args)
    {
        if (args.Length > 0 && args[0] == "--cli")
        {
            // Match captured physical pixels to Win32 client/screen coordinates.
            // CLI returns before the GUI's ApplicationConfiguration.Initialize,
            // so it must establish DPI awareness before creating any windows.
            Application.SetHighDpiMode(HighDpiMode.PerMonitorV2);
            using var cancellation = new CancellationTokenSource();
            ConsoleCancelEventHandler stop = (_, e) => { e.Cancel = true; cancellation.Cancel(); };
            Console.CancelKeyPress += stop;
            try { Environment.ExitCode = MaelstromCli.RunAsync(args, Console.Error, cancellation.Token).GetAwaiter().GetResult(); }
            finally { Console.CancelKeyPress -= stop; }
            return;
        }

        if (ProgramHarnessRouter.TryRunPreBootstrap(args))
        {
            return;
        }

        DevMode.EnsureInitialized();
        if (ProgramHarnessRouter.TryRunPostDevInit(args))
        {
            return;
        }

        AppBootstrap.Initialize();
        Directory.CreateDirectory(Path.Combine(WorkshopHost.DataRoot(AppContext.BaseDirectory), "screenshots"));

        if (DevMode.IsEnabled)
        {
            AppDomain.CurrentDomain.UnhandledException += (_, evt) =>
            {
                try { Logger.LogError("[DevMode] Unhandled exception", evt.ExceptionObject as Exception); }
                catch { /* ignore */ }
            };
            Application.ThreadException += (_, evt) =>
            {
                try { Logger.LogError("[DevMode] UI thread exception", evt.Exception); }
                catch { /* ignore */ }
            };
        }

        ThemeManager.SetModeFromString(Properties.Settings.Default["THEME_MODE"]?.ToString());
        ApplicationConfiguration.Initialize();

        if (ProgramHarnessRouter.TryRunPostBootstrap(args))
        {
            return;
        }

        if (args.Length > 0 && args[0] == "--tools")
            Application.Run(new ToolCenterForm());
        else if (args.Contains("--legacy"))
            Application.Run(new Main());
        else
            Application.Run(new MaelstromHomeForm());

        ApplicationJobDeck.StopAsync().GetAwaiter().GetResult();
        ApplicationOperations.StopAllAsync().GetAwaiter().GetResult();
    }
}
