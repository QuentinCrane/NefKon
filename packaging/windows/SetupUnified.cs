using Microsoft.Win32;
using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Markup;
using System.Windows.Media.Animation;
using System.Windows.Media.Imaging;
using Forms = System.Windows.Forms;

internal static class Setup
{
    const string Key = @"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Uninstall\NefKon";
    static readonly Assembly Self = Assembly.GetExecutingAssembly();
    static Window window;
    static bool busy, installed, updating, isolated;
    static string target;

    static T Find<T>(string name) where T : class { return (T)window.FindName(name); }
    static BitmapImage Picture(string name)
    {
        using (var file = Self.GetManifestResourceStream(name))
        {
            var image = new BitmapImage();
            image.BeginInit();
            image.CacheOption = BitmapCacheOption.OnLoad;
            image.StreamSource = file;
            image.EndInit();
            image.Freeze();
            return image;
        }
    }

    // NSIS owns file replacement, shortcuts, registration and uninstall.
    // Both interactive and unattended installs run the same embedded package.
    static int Install(string path)
    {
        if (String.IsNullOrWhiteSpace(path) || !Path.IsPathRooted(path) || path.Length > 220 ||
            path.IndexOfAny(Path.GetInvalidPathChars()) >= 0 || path.IndexOfAny(new[] {'*','?'}) >= 0)
            return 10;
        string full = Path.GetFullPath(path);
        if (full.Length <= Path.GetPathRoot(path).Length || File.Exists(full) ||
            !String.Equals(full, path, StringComparison.OrdinalIgnoreCase))
            return 10;
        string dir = Path.Combine(Path.GetTempPath(), "NefKon-" + Guid.NewGuid().ToString("N"));
        string engine = Path.Combine(dir, "install.exe");
        Directory.CreateDirectory(dir);
        try
        {
            using (var input = Self.GetManifestResourceStream("package"))
            using (var output = new FileStream(engine, FileMode.CreateNew, FileAccess.Write, FileShare.None))
                input.CopyTo(output);
            var start = new ProcessStartInfo(engine, "/S " + (isolated ? "/ISOLATED " : "") + "/D=" + full) {
                WorkingDirectory = dir, UseShellExecute = false, CreateNoWindow = true
            };
            using (var proc = Process.Start(start))
            {
                proc.WaitForExit();
                return proc.ExitCode;
            }
        }
        finally
        {
            try { File.Delete(engine); Directory.Delete(dir); }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
        }
    }

    static string Message(int code)
    {
        switch (code)
        {
            case 10: return "请选择安装文件夹。";
            case 11: return "请选择空文件夹。";
            case 12: return "请在原安装位置更新。";
            case 14: return "请选择空文件夹。";
            case 17: return "请退出 NefKon 后重试。";
            case 32: return "请退出 NefKon 后重试。";
            default: return "安装失败，请检查磁盘空间和写入权限。";
        }
    }

    static string Destination(string input)
    {
        string path = input.Trim().Replace('/', '\\').TrimEnd('\\');
        if (path.Length == 2 && path[1] == ':' &&
            "ABCDEFGHIJKLMNOPQRSTUVWXYZ".IndexOf(Char.ToUpperInvariant(path[0])) >= 0)
            return path + @"\NefKon";
        return path;
    }

    static void Browse(object sender, RoutedEventArgs args)
    {
        var box = Find<TextBox>("Folder");
        using (var dialog = new Forms.FolderBrowserDialog())
        {
            dialog.Description = "选择安装位置";
            dialog.SelectedPath = box.Text;
            if (dialog.ShowDialog() == Forms.DialogResult.OK)
                box.Text = Destination(dialog.SelectedPath);
        }
    }

    static void ShowState(bool running, bool done)
    {
        busy = running;
        installed = done;
        Find<Button>("CloseWindow").IsEnabled = !running;
        Find<Button>("Primary").Visibility = running ? Visibility.Hidden : Visibility.Visible;
        Find<Grid>("Track").Visibility = running ? Visibility.Visible : Visibility.Collapsed;
        Find<FrameworkElement>("Check").Visibility = done ? Visibility.Visible : Visibility.Collapsed;
        Find<StackPanel>("Destination").Visibility = running || done ? Visibility.Collapsed : Visibility.Visible;
        Find<StackPanel>("Status").Visibility = running || done ? Visibility.Visible : Visibility.Collapsed;
        string operation = updating ? "更新" : "安装";
        Find<TextBlock>("Heading").Text = done ? operation + "完成" : "正在" + operation;
        if (done) Find<TextBlock>("ActionText").Text = "启动 NefKon";
        var sweep = Find<System.Windows.Media.TranslateTransform>("Sweep");
        sweep.BeginAnimation(System.Windows.Media.TranslateTransform.XProperty, running ?
            new DoubleAnimation(-196, 648, TimeSpan.FromSeconds(1.15)) { RepeatBehavior = RepeatBehavior.Forever } : null);
    }

    static async void Action(object sender, RoutedEventArgs args)
    {
        if (busy) return;
        if (installed)
        {
            try
            {
                Process.Start(new ProcessStartInfo(Path.Combine(target, "nefkon.exe")) {
                    WorkingDirectory = target, UseShellExecute = false
                });
                window.Close();
            }
            catch (Exception) { Find<TextBlock>("Heading").Text = "请从开始菜单打开 NefKon"; }
            return;
        }
        target = Destination(Find<TextBox>("Folder").Text);
        ShowState(true, false);
        int code;
        try { code = await Task.Run(() => Install(target)); }
        catch (Exception) { code = 1; }
        ShowState(false, code == 0);
        if (code != 0) Find<TextBlock>("Error").Text = Message(code);
    }

    internal static Window Create(string location, bool upgrade)
    {
        using (var xaml = Self.GetManifestResourceStream("layout"))
            window = (Window)XamlReader.Load(xaml);
        window.Width = Math.Min(window.Width, SystemParameters.WorkArea.Width);
        window.Height = Math.Min(window.Height, SystemParameters.WorkArea.Height);
        window.Icon = Picture("mark");
        Find<Image>("Mark").Source = window.Icon;
        Find<Image>("Grade").Source = Picture("grade");
        Find<TextBlock>("Version").Text = "v" + Self.GetName().Version.ToString(3);
        Find<TextBlock>("Size").Text = "    ·    " + ((SetupInfo.KiB + 1023) / 1024) + " MB";
        updating = upgrade;
        var folder = Find<TextBox>("Folder");
        folder.Text = Destination(location);
        if (!upgrade)
            folder.LostKeyboardFocus += delegate { folder.Text = Destination(folder.Text); };
        folder.IsReadOnly = upgrade;
        if (upgrade)
        {
            Find<Button>("Browse").Visibility = Visibility.Collapsed;
            Find<TextBlock>("ActionText").Text = "更新 NefKon";
        }
        Find<Grid>("Header").MouseLeftButtonDown += delegate {
            if (Mouse.LeftButton == MouseButtonState.Pressed) window.DragMove();
        };
        Find<Button>("CloseWindow").Click += delegate { window.Close(); };
        Find<Button>("Minimize").Click += delegate { window.WindowState = WindowState.Minimized; };
        Find<Button>("Browse").Click += Browse;
        Find<Button>("Primary").Click += Action;
        window.Closing += (s,e) => e.Cancel = busy;
        window.KeyDown += (s,e) => { if (!busy && e.Key == System.Windows.Input.Key.Escape) window.Close(); };
        return window;
    }

    [STAThread]
    static int Main(string[] args)
    {
        bool silent = args.Any(x => String.Equals(x, "/S", StringComparison.OrdinalIgnoreCase));
        try
        {
            using (var mutex = new Mutex(false, @"Local\NefKonInstaller"))
            {
                try { if (!mutex.WaitOne(0)) return 1618; }
                catch (AbandonedMutexException) { }
                isolated = args.Any(x => String.Equals(x, "/ISOLATED", StringComparison.OrdinalIgnoreCase));
                string old = isolated ? null : Registry.GetValue(Key, "InstallLocation", null) as string;
                if (!isolated && old == null)
                    foreach (string legacy in new[] { "-public", "-private", "Preview" })
                    {
                        string candidate = Registry.GetValue(Key + legacy, "InstallLocation", null) as string;
                        if (candidate != null && File.Exists(Path.Combine(candidate, "nefkon.exe"))) { old = candidate; break; }
                    }
                if (old != null && !File.Exists(Path.Combine(old, "nefkon.exe"))) old = null;
                string path = old ?? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
                    "Programs", "NefKon");
                // NSIS accepts unquoted paths including spaces when /D is the last argument.
                int dest = Array.FindIndex(args, x => x.StartsWith("/D=", StringComparison.OrdinalIgnoreCase));
                if (dest >= 0) path = String.Join(" ", args.Skip(dest)).Substring(3);
                if (isolated && (!Path.IsPathRooted(path) || !Path.GetFileName(path.TrimEnd('\\')).StartsWith("NefKon-edition-test-", StringComparison.OrdinalIgnoreCase))) return 11;
                if (silent) return Install(Destination(path));
                Create(old ?? path, old != null).ShowDialog();
                return installed ? 0 : 1;
            }
        }
        catch (Exception)
        {
            if (!silent) MessageBox.Show("无法打开安装程序。", "NefKon", MessageBoxButton.OK, MessageBoxImage.Error);
            return 1;
        }
    }
}
