using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Runtime.Versioning;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Threading;
using Microsoft.Win32;
using Files = System.IO.Path;

// Without this, WPF behaves as it did in .NET 4.0, which cannot make a child window transparent.
[assembly: TargetFramework(".NETFramework,Version=v4.8")]

// Draws Battery Hub's levels on the taskbar, left of the tray, as a child window of the taskbar. Windows
// then moves it, hides it and covers it together with the taskbar. It relies on how the taskbar is
// built (Shell_TrayWnd and TrayNotifyWnd), which a Windows update can change.
// Battery Hub starts it and feeds it (src/main/taskbar.js).
namespace TaskbarStrip
{
    class Strip
    {
        // Outlines on a 16x16 grid.
        internal static readonly Dictionary<string, string> Icons = new Dictionary<string, string>
        {
            { "headset", "M2,11 V8 A6,6 0 0 1 14,8 V11 M2,9.5 H5 V14 H3.5 A1.5,1.5 0 0 1 2,12.5 Z M14,9.5 H11 V14 H12.5 A1.5,1.5 0 0 0 14,12.5 Z" },
            { "mouse", "M8,1.5 A4.5,4.5 0 0 1 12.5,6 V10 A4.5,4.5 0 0 1 3.5,10 V6 A4.5,4.5 0 0 1 8,1.5 Z M8,1.5 V6" },
            { "keyboard", "M1.5,4 H14.5 V12 H1.5 Z M4,6.5 H5 M7.5,6.5 H8.5 M11,6.5 H12 M5,9.5 H11" },
            { "controller", "M5,4.5 H11 A3.5,3.5 0 0 1 11,11.5 H5 A3.5,3.5 0 0 1 5,4.5 Z M4,8 H7 M5.5,6.5 V9.5 M10.5,8 H11.5" },
            { "battery", "M1.5,5 H13 V11 H1.5 Z M14.5,7 V9" }
        };
        internal const string Bolt = "M5,0 L1,7 H4 L3,12 L7,5 H4 Z";

        readonly StackPanel panel = new StackPanel { Orientation = Orientation.Horizontal, Background = new SolidColorBrush(Color.FromArgb(1, 0, 0, 0)) };
        readonly Dictionary<string, Cell> cells = new Dictionary<string, Cell>();
        readonly DispatcherTimer timer = new DispatcherTimer { Interval = Tick };
        List<Item> items = new List<Item>();
        HwndSource window;
        IntPtr taskbar;
        TextWriter replies;
        MenuItem openItem, quitItem;
        int? trayEdge;
        bool visible, closing, light;
        WinEventProc onMove;

        bool Start()
        {
            taskbar = FindWindow("Shell_TrayWnd", null);
            if (taskbar == IntPtr.Zero) return false;

            var settings = new HwndSourceParameters("Battery Hub taskbar levels")
            {
                ParentWindow = taskbar,
                WindowStyle = WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
                ExtendedWindowStyle = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                UsesPerPixelTransparency = true,
                Width = 1,
                Height = 1
            };
            window = new HwndSource(settings);
            // A canvas lets the panel take its natural width, whatever size the window is at the moment.
            var root = new Canvas();
            root.Children.Add(panel);
            window.RootVisual = root;
            // Explorer restarting destroys the taskbar and this window with it. Battery Hub starts a new one.
            window.Disposed += (s, e) => Application.Current.Shutdown();

            panel.Opacity = 0; // fades in once it has a place
            panel.MouseLeftButtonUp += (s, e) => Reply("open");
            panel.ContextMenu = BuildMenu();

            // Told the moment the taskbar moves, so the fade starts with it.
            onMove = (hook, evt, moved, obj, child, thread, time) => { if (obj == 0 && moved == taskbar) Refresh(); };
            int explorer;
            GetWindowThreadProcessId(taskbar, out explorer);
            SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, IntPtr.Zero, onMove, (uint)explorer, 0, 0);
            timer.Tick += (s, e) => Refresh();
            timer.Start();
            return true;
        }

        void Refresh()
        {
            if (closing || window.IsDisposed) return;
            bool nowLight = TaskbarIsLight();
            if (nowLight != light)
            {
                light = nowLight;
                Draw(items, light, false);
            }
            Place();
        }

        // One line from Battery Hub: the devices to show and the menu's words.
        void Receive(string line)
        {
            var message = new JavaScriptSerializer().Deserialize<Message>(line);
            if (message == null || message.items == null || closing) return;
            openItem.Header = message.open;
            quitItem.Header = message.quit;
            items = message.items;
            Draw(items, light, SystemParameters.ClientAreaAnimation);
            Refresh();
        }

        class Message
        {
            public List<Item> items { get; set; }
            public string open { get; set; }
            public string quit { get; set; }
        }

        void Reply(string word)
        {
            if (replies != null) replies.WriteLine(word);
        }

        // Stdin closing means Battery Hub turned the readout off, quit or crashed.
        void Listen()
        {
            var reader = new Thread(() =>
            {
                var input = new StreamReader(Console.OpenStandardInput(), new UTF8Encoding(false));
                for (string line = input.ReadLine(); line != null; line = input.ReadLine())
                {
                    string copy = line;
                    Application.Current.Dispatcher.BeginInvoke(new Action(() => Receive(copy)));
                }
                Application.Current.Dispatcher.BeginInvoke(new Action(Exit));
            });
            reader.IsBackground = true;
            reader.Start();
        }

        // Updates the cells in place, so only what changed moves.
        void Draw(List<Item> list, bool lightTaskbar, bool animate)
        {
            foreach (string id in cells.Keys.Except(list.Select(i => i.Id)).ToList())
            {
                Cell gone = cells[id];
                cells.Remove(id);
                gone.Leave(animate, () => panel.Children.Remove(gone));
            }
            for (int index = 0; index < list.Count; index++)
            {
                Item item = list[index];
                Cell cell;
                bool added = !cells.TryGetValue(item.Id, out cell);
                if (added) cells[item.Id] = cell = new Cell();
                cell.Show(item, lightTaskbar, animate && !added);
                if (panel.Children.IndexOf(cell) != index)
                {
                    panel.Children.Remove(cell);
                    panel.Children.Insert(Math.Min(index, panel.Children.Count), cell);
                }
                if (added && animate) cell.Enter();
            }
        }

        // Positions are inside the taskbar, so Windows carries the window along when the taskbar moves.
        void Place()
        {
            IntPtr tray = FindWindowEx(taskbar, IntPtr.Zero, "TrayNotifyWnd", null);
            Box bar, notify, own;
            if (tray == IntPtr.Zero || !GetWindowRect(taskbar, out bar) || !GetWindowRect(tray, out notify) || !GetWindowRect(window.Handle, out own)) return;

            // The right edge glides when the tray changes width.
            int edge = trayEdge.HasValue && SystemParameters.ClientAreaAnimation ? Core.Glide(trayEdge.Value, notify.Left) : notify.Left;
            trayEdge = edge;

            double scale = window.CompositionTarget.TransformToDevice.M11;
            panel.UpdateLayout();
            int width = Math.Max(1, (int)Math.Ceiling(panel.ActualWidth * scale));
            int height = bar.Bottom - bar.Top;
            Canvas.SetTop(panel, Math.Max(0, (height / scale - panel.ActualHeight) / 2));

            Box at = Core.Place(bar, edge, width, 4);
            // Above the taskbar's own content, or it would be painted over.
            bool covered = GetWindow(window.Handle, GW_HWNDPREV) != IntPtr.Zero;
            if (covered || at.Left != own.Left || at.Top != own.Top || width != own.Right - own.Left || height != own.Bottom - own.Top)
                SetWindowPos(window.Handle, HWND_TOP, at.Left - bar.Left, at.Top - bar.Top, width, height, SWP_NOACTIVATE);

            var bounds = System.Windows.Forms.Screen.FromHandle(taskbar).Bounds;
            SetVisible(items.Count > 0 && Core.TaskbarRaised(bar, new Box(bounds.Left, bounds.Top, bounds.Right, bounds.Bottom)));
        }

        // Comes in quickly, as the taskbar appears at once, and goes out over about the time the taskbar
        // takes to leave.
        void SetVisible(bool show)
        {
            if (show == visible) return;
            visible = show;
            if (!show) foreach (Cell cell in cells.Values) cell.HideTip();
            Cell.Animate(panel, UIElement.OpacityProperty, show ? 1 : 0, show ? 160 : 320, SystemParameters.ClientAreaAnimation);
        }

        static bool TaskbarIsLight()
        {
            object value = Registry.GetValue(@"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "SystemUsesLightTheme", 0);
            return value is int && (int)value == 1;
        }

        ContextMenu BuildMenu()
        {
            var menu = new ContextMenu();
            openItem = new MenuItem { Header = "Open Battery Hub" };
            openItem.Click += (s, e) => Reply("open");
            quitItem = new MenuItem { Header = "Quit Battery Hub" };
            quitItem.Click += (s, e) => Reply("quit");
            menu.Items.Add(openItem);
            menu.Items.Add(new Separator());
            menu.Items.Add(quitItem);
            return menu;
        }

        // Fades out before closing.
        void Exit()
        {
            closing = true;
            timer.Stop();
            SetVisible(false);
            var close = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(350) };
            close.Tick += (s, e) => Application.Current.Shutdown();
            close.Start();
        }

        static void Log(Exception error)
        {
            try { File.WriteAllText(Files.Combine(Files.GetTempPath(), "battery-hub-taskbar.log"), DateTime.Now + " " + error); }
            catch (IOException) { }
        }

        [STAThread]
        static int Main()
        {
            var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
            // Log and carry on: a readout that vanishes is worse than one missed update.
            app.DispatcherUnhandledException += (s, e) =>
            {
                Log(e.Exception);
                e.Handled = true;
            };
            var strip = new Strip { light = TaskbarIsLight() };
            strip.replies = new StreamWriter(Console.OpenStandardOutput(), new UTF8Encoding(false)) { AutoFlush = true };
            try
            {
                if (!strip.Start()) return 1;
            }
            catch (System.ComponentModel.Win32Exception error)
            {
                Log(error);
                return 1;
            }
            strip.Listen();
            app.Run();
            return 0;
        }

        const int WS_CHILD = 0x40000000, WS_VISIBLE = 0x10000000, WS_CLIPSIBLINGS = 0x04000000;
        const int WS_EX_TOOLWINDOW = 0x80, WS_EX_NOACTIVATE = 0x08000000;
        const uint SWP_NOACTIVATE = 0x10, GW_HWNDPREV = 3, EVENT_OBJECT_LOCATIONCHANGE = 0x800B;
        static readonly IntPtr HWND_TOP = IntPtr.Zero;
        static readonly TimeSpan Tick = TimeSpan.FromMilliseconds(30);

        delegate void WinEventProc(IntPtr hook, uint evt, IntPtr window, int obj, int child, uint thread, uint time);
        [DllImport("user32.dll")] static extern IntPtr SetWinEventHook(uint min, uint max, IntPtr module, WinEventProc proc, uint process, uint thread, uint flags);
        [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr window, uint command);
        [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out int process);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string className, string title);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string className, string title);
        [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Box box);
        [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int width, int height, uint flags);
    }
}
