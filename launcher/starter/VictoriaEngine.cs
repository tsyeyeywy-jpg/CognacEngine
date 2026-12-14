// VictoriaEngine.exe: the starter of the portable package.
//
// Runs the bundled Python (python\python.exe, beside this file) with the launcher's server
// (launcher\victora\server.py), passing every argument on. Nothing is looked up on PATH: the package brings its own
// Python. The server's output (stdout and stderr) goes to logs\launcher-start.log (or, when the package folder is
// read-only, %LOCALAPPDATA%\VictoriaEngine\logs\launcher-start.log). When the server cannot start, or ends with an
// error, a window shows the exit code, the last lines it wrote and where the whole log is.
//
// Built with the C# compiler of the .NET Framework that is part of Windows (see tools\build_release.py):
//   csc /nologo /target:winexe /optimize+ /win32icon:victora.ico /out:VictoriaEngine.exe VictoriaEngine.cs
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Windows.Forms;

[assembly: System.Reflection.AssemblyTitle("VictoriaEngine Launcher")]
[assembly: System.Reflection.AssemblyProduct("VictoriaEngine")]
[assembly: System.Reflection.AssemblyVersion("1.3.0.0")]
[assembly: System.Reflection.AssemblyFileVersion("1.3.0.0")]

internal static class Starter
{
    private const string Title = "VictoriaEngine";
    private static readonly object Gate = new object();
    private static readonly Queue<string> Tail = new Queue<string>();
    private static StreamWriter log;

    [STAThread]
    private static int Main(string[] args)
    {
        string root = AppDomain.CurrentDomain.BaseDirectory.TrimEnd('\\');
        string python = Path.Combine(root, "python", "python.exe");
        string server = Path.Combine(root, "launcher", "victora", "server.py");
        if (!File.Exists(python))
        {
            return Fail("The bundled Python is missing:\n" + python +
                        "\n\nThe package was extracted only partly, or an antivirus removed files. Extract the whole zip again.", 2);
        }
        if (!File.Exists(server))
        {
            return Fail("The launcher's files are missing:\n" + server + "\n\nExtract the whole zip again.", 2);
        }

        string logPath = OpenLog(root);
        StringBuilder line = new StringBuilder("-X utf8 -I ");
        line.Append(Quote(server));
        foreach (string arg in args)
        {
            line.Append(' ').Append(Quote(arg));
        }

        ProcessStartInfo info = new ProcessStartInfo(python, line.ToString());
        info.WorkingDirectory = root;
        info.UseShellExecute = false;
        info.CreateNoWindow = true;
        info.RedirectStandardOutput = true;
        info.RedirectStandardError = true;
        info.StandardOutputEncoding = Encoding.UTF8;
        info.StandardErrorEncoding = Encoding.UTF8;

        Process process = new Process();
        process.StartInfo = info;
        process.OutputDataReceived += delegate(object sender, DataReceivedEventArgs e) { Take(e.Data, false); };
        process.ErrorDataReceived += delegate(object sender, DataReceivedEventArgs e) { Take(e.Data, true); };
        Write("> " + Quote(python) + " " + info.Arguments);
        try
        {
            process.Start();
        }
        catch (Exception err)
        {
            return Fail("Windows could not start the bundled Python:\n" + python + "\n\n" + err.Message, 3);
        }
        process.BeginOutputReadLine();
        process.BeginErrorReadLine();
        process.WaitForExit();
        int code = process.ExitCode;
        Write("< exit code " + code);
        lock (Gate)
        {
            if (log != null)
            {
                log.Flush();
            }
        }
        if (code != 0)
        {
            string lines;
            lock (Gate)
            {
                lines = string.Join("\n", Tail.ToArray());
            }
            if (lines.Length == 0)
            {
                lines = "(it wrote nothing)";
            }
            Fail("The launcher ended with exit code " + code + ".\n\nIts last lines:\n" + lines +
                 "\n\nThe whole output: " + (logPath ?? "(no log could be written)"), code);
        }
        return code;
    }

    private static string OpenLog(string root)
    {
        string[] folders = {
            Path.Combine(root, "logs"),
            Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "VictoriaEngine", "logs"),
        };
        foreach (string folder in folders)
        {
            try
            {
                Directory.CreateDirectory(folder);
                string path = Path.Combine(folder, "launcher-start.log");
                log = new StreamWriter(path, false, new UTF8Encoding(false));
                log.AutoFlush = true;
                return path;
            }
            catch (Exception)
            {
                log = null;
            }
        }
        return null;
    }

    private static void Take(string text, bool error)
    {
        if (text == null)
        {
            return;
        }
        Write((error ? "! " : "  ") + text);
        if (error)
        {
            lock (Gate)
            {
                Tail.Enqueue(text.Length > 300 ? text.Substring(0, 300) + "…" : text);
                while (Tail.Count > 12)
                {
                    Tail.Dequeue();
                }
            }
        }
    }

    private static void Write(string text)
    {
        lock (Gate)
        {
            if (log != null)
            {
                try
                {
                    log.WriteLine(DateTime.Now.ToString("HH:mm:ss") + " " + text);
                }
                catch (IOException)
                {
                }
            }
        }
    }

    private static int Fail(string text, int code)
    {
        Write("! " + text.Replace("\n", " "));
        MessageBox.Show("VictoriaEngine could not start the launcher.\n\n" + text, Title, MessageBoxButtons.OK,
                        MessageBoxIcon.Error);
        return code;
    }

    // One argument for CommandLineToArgvW (the rules Python's own command line follows).
    private static string Quote(string arg)
    {
        if (arg.Length > 0 && arg.IndexOfAny(new[] { ' ', '\t', '"' }) < 0)
        {
            return arg;
        }
        StringBuilder sb = new StringBuilder("\"");
        int slashes = 0;
        foreach (char c in arg)
        {
            if (c == '\\')
            {
                slashes++;
                continue;
            }
            if (c == '"')
            {
                sb.Append('\\', slashes * 2 + 1).Append('"');
            }
            else
            {
                sb.Append('\\', slashes).Append(c);
            }
            slashes = 0;
        }
        sb.Append('\\', slashes * 2).Append('"');
        return sb.ToString();
    }
}
