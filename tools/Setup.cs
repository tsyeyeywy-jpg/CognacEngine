// Windows x64, .NET Framework. No elevation and no edits to an existing installation.
using System;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Security.Cryptography;
using System.Windows.Forms;
using System.Drawing;
using System.Threading.Tasks;

[assembly: AssemblyTitle("Cognac Engine Setup")]
[assembly: AssemblyVersion("@VERSION@.0")]

class Setup {
    const string Version = "@VERSION@";
    const string Expected = "@SHA@";

    static string Install(string target) {
        string dest = Path.GetFullPath(target);
        if (Directory.Exists(dest) || File.Exists(dest))
            throw new IOException("Папка уже существует. Выберите другую папку, чтобы сохранить текущую установку.");
        string stage = dest + ".install-" + Guid.NewGuid().ToString("N");
        Directory.CreateDirectory(stage);
        try {
            using (Stream payload = Assembly.GetExecutingAssembly().GetManifestResourceStream("launcher.zip"))
            using (SHA256 hash = SHA256.Create()) {
                string actual = BitConverter.ToString(hash.ComputeHash(payload)).Replace("-", "");
                if (!String.Equals(Expected, actual, StringComparison.OrdinalIgnoreCase))
                    throw new InvalidDataException("Повреждён архив лаунчера.");
                payload.Position = 0;
                using (ZipArchive zip = new ZipArchive(payload, ZipArchiveMode.Read)) {
                    foreach (var entry in zip.Entries) {
                        string name = entry.FullName;
                        if (!name.StartsWith("Cognac/", StringComparison.Ordinal) || name.Contains(":") ||
                            name.Contains("\\") || name.Contains("..") || name.EndsWith("/"))
                            throw new InvalidDataException("Недопустимое имя файла в архиве.");
                        string file = Path.GetFullPath(Path.Combine(stage, name.Substring(7)));
                        if (!file.StartsWith(stage + "\\", StringComparison.OrdinalIgnoreCase))
                            throw new InvalidDataException("Недопустимый путь в архиве.");
                        Directory.CreateDirectory(Path.GetDirectoryName(file));
                        using (FileStream output = File.Open(file, FileMode.CreateNew, FileAccess.Write))
                        using (Stream source = entry.Open()) source.CopyTo(output);
                    }
                }
            }
            if (!File.Exists(Path.Combine(stage,"CognacLauncher.exe")) ||
                !File.Exists(Path.Combine(stage,@"launcher\cognac\pipe.py")))
                throw new InvalidDataException("Не хватает файлов лаунчера.");
            Directory.Move(stage, dest);
            return Path.Combine(dest,"CognacLauncher.exe");
        } finally {
            if (Directory.Exists(stage)) Directory.Delete(stage, true);
        }
    }

    [STAThread]
    static int Main(string[] args) {
        if (args.Length == 2 && args[0]=="--extract-only") {
            try { Install(args[1]); return 0; } catch(Exception e) { Console.Error.WriteLine(e.Message); return 1; }
        }
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        var window = new Form { Text="Cognac Engine   /   Установка", StartPosition=FormStartPosition.CenterScreen,
            ClientSize=new Size(568,256), FormBorderStyle=FormBorderStyle.FixedDialog, MaximizeBox=false,
            Font=new Font("Segoe UI",10), AutoScaleMode=AutoScaleMode.Font,
            BackColor=Color.FromArgb(17,18,22), ForeColor=Color.WhiteSmoke,
            Icon=Icon.ExtractAssociatedIcon(Application.ExecutablePath) };
        var path = new TextBox {Left=24, Top=106, Width=427,
            Text=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"Programs","Cognac-"+Version)};
        var browse = new Button {Left=460,Top=104,Width=84,Height=30,FlatStyle=FlatStyle.Flat,Text="Обзор…"};
        var run = new CheckBox {Left=24,Top=150,Width=455, Text="Открыть лаунчер после установки", Checked=true};
        var start = new Button {Left=394,Top=197,Width=150,Height=35,BackColor=Color.FromArgb(212,52,33),FlatStyle=FlatStyle.Flat,Text="Установить"};
        var status = new Label {Left=24,Top=204,Width=365,Text="Windows x64   ·   Установка в новую папку"};
        window.Controls.AddRange(new Control[] {
            new Label{Left=21,Top=19,Width=520,Height=38,Text="Cognac Desktop   "+Version,Font=new Font("Segoe UI",17,FontStyle.Bold)},
            new Label{Left=22,Top=63,Width=532,Height=32,Text="@EDITION@"=="City included" ? "Cognac Desktop и City. После установки выберите папку с файлами игры." : "Cognac Desktop. Сборку City можно установить в разделе «Версии»."},
            path,browse,run,start,status });
        browse.Click += delegate {
            using(var picker = new FolderBrowserDialog {Description="Выберите расположение для папки Cognac-"+Version}) {
                if (picker.ShowDialog(window)==DialogResult.OK) path.Text=Path.Combine(picker.SelectedPath,"Cognac-"+Version);
            }
        };
        bool busy=false;
        window.FormClosing += (s,e)=>{ if (busy) e.Cancel=true; };
        start.Click += async delegate {
            string dir=path.Text.Trim();
            busy=true;
            path.Enabled=browse.Enabled=start.Enabled=run.Enabled=false;
            status.Text="Проверка и распаковка…";
            try {
                string exe=await Task.Run(()=>Install(dir));
                busy=false;
                try {
                    var launch = new ProcessStartInfo(run.Checked ? exe : Path.GetDirectoryName(exe)) {
                        UseShellExecute=true,WorkingDirectory=Path.GetDirectoryName(exe)};
                    Process.Start(launch);
                } catch(Exception) { MessageBox.Show(window, "Лаунчер установлен в "+dir); }
                window.Close();
            } catch (Exception e) {
                busy=false;
                path.Enabled=browse.Enabled=start.Enabled=run.Enabled=true;
                status.Text="Установка не выполнена";
                MessageBox.Show(window,e.Message,window.Text,MessageBoxButtons.OK,MessageBoxIcon.Warning);
            }
        };
        start.FlatAppearance.BorderSize=0;
        browse.FlatAppearance.BorderColor=Color.DimGray;
        window.AcceptButton=start;
        Application.Run(window);
        return 0;
    }
}
