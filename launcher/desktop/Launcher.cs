// Windows entry point. Keep Chromium under launcher/ so existing updaters can install the entire application.
using System;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Text.RegularExpressions;
using System.Windows.Forms;
[assembly: AssemblyTitle("Cognac Launcher")]
[assembly: AssemblyProduct("Cognac Engine")]
[assembly: AssemblyVersion("@VERSION@.0")]
[assembly: AssemblyInformationalVersion("@VERSION@")]
internal static class Launcher {
    [STAThread]
    static int Main(string[] args) {
        try {
            string root = AppDomain.CurrentDomain.BaseDirectory;
            string exe = Path.Combine(root, @"launcher\desktop\CognacUI.exe");
            string options = "";
            for (int i = 0; i < args.Length; i++) {
                switch (args[i]) {
                    case "--play": options += " --play"; break;
                    case "--no-run": options += " --no-run"; break;
                    case "--settings-dir": case "--runtime": case "--repo":
                        options += " " + args[i] + " ";
                        string value = Path.GetFullPath(args[++i]);
                        options += "\"" + Regex.Replace(value, @"(\\+)$", "$1$1") + "\"";
                        break;
                    default: throw new ArgumentException("Unknown option: " + args[i]);
                }
            }
            var start = new ProcessStartInfo(exe, options) { WorkingDirectory = root, UseShellExecute = false };
            start.EnvironmentVariables["COGNAC_DESKTOP_PID"] = Process.GetCurrentProcess().Id.ToString();
            start.EnvironmentVariables.Remove("ELECTRON_RUN_AS_NODE");
            start.EnvironmentVariables.Remove("NODE_OPTIONS");
            using (Process process = Process.Start(start)) {
                process.WaitForExit();
                return process.ExitCode;
            }
        } catch (Exception error) {
            MessageBox.Show(error.Message, "Cognac Launcher", MessageBoxButtons.OK, MessageBoxIcon.Error);
            return 1;
        }
    }
}
