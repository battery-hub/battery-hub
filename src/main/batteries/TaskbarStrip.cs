// Draws Battery Hub's strip on the taskbar itself, just left of the notification area, the way
// TrafficMonitor draws its speed readout there: one chip per device, the device's tray picture and
// its battery level.
//
// Windows has no API for this. The strip is a window of this program made a child of the taskbar
// (Shell_TrayWnd): on Windows 11 the taskbar stays above every other window, so an overlay would be
// hidden behind it, and an Electron window can't be used either (Chromium misplaces its own inner
// windows once its window is inside another program's). The chips are drawn here with per-pixel
// transparency (a layered child window, Windows 8 and later; see TaskbarStrip.manifest).
//
// Every second the place is worked out afresh: the left edge of the notification area, then past any
// window another program put there (TrafficMonitor's readout and the like), so nothing is covered and,
// with nothing else there, the strip sits right next to the tray. Explorer restarting takes the strip
// with it; this program then ends with code 3 and the app starts it again.
//
// The app writes on stdin:
//   root <dir>                       the folder holding tray\ and tray-light\ (the tray pictures)
//   style <size> <pill> <icon> <color> <where>   small|medium|large, 0|1 three times, tray|left
//   items                            then one line per device, then "end":
//   dev<TAB>file<TAB>text<TAB>tone<TAB>name    tone: ok, warn, bad, off or charging
//   end
//   quit
// and reads on stdout: "placed x y w h" (screen pixels), "hidden" (nothing to show), "click".
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Text;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;
using Microsoft.Win32;

class Chip {
  public string File, Text, Tone, Name;
}

class Strip : Form {
  delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern IntPtr FindWindow(string cls, string title);
  [DllImport("user32.dll")] static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string cls, string title);
  [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, EnumProc f, IntPtr l);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern IntPtr GetParent(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr SetParent(IntPtr child, IntPtr parent);
  [DllImport("user32.dll", EntryPoint = "GetWindowLongPtrW")] static extern IntPtr GetWindowLongPtr(IntPtr h, int i);
  [DllImport("user32.dll", EntryPoint = "SetWindowLongPtrW")] static extern IntPtr SetWindowLongPtr(IntPtr h, int i, IntPtr v);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int hgt, uint flags);
  [DllImport("user32.dll")] static extern bool ScreenToClient(IntPtr h, ref POINT p);
  [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int cmd);
  [DllImport("user32.dll")] static extern bool UpdateLayeredWindow(IntPtr h, IntPtr hdcDst, IntPtr pptDst, ref SIZE psize, IntPtr hdcSrc, ref POINT pptSrc, uint key, ref BLEND blend, uint flags);
  [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
  [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h, IntPtr dc);
  [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("gdi32.dll")] static extern IntPtr CreateCompatibleDC(IntPtr dc);
  [DllImport("gdi32.dll")] static extern bool DeleteDC(IntPtr dc);
  [DllImport("gdi32.dll")] static extern IntPtr SelectObject(IntPtr dc, IntPtr obj);
  [DllImport("gdi32.dll")] static extern bool DeleteObject(IntPtr obj);

  [StructLayout(LayoutKind.Sequential)] struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential)] struct POINT { public int X, Y; }
  [StructLayout(LayoutKind.Sequential)] struct SIZE { public int W, H; }
  [StructLayout(LayoutKind.Sequential, Pack = 1)] struct BLEND { public byte Op, Flags, Alpha, Format; }

  const int GWL_STYLE = -16;
  const long WS_CHILD = 0x40000000L, WS_POPUP = 0x80000000L, WS_CLIPSIBLINGS = 0x04000000L;
  const int WS_EX_LAYERED = 0x00080000, WS_EX_TOOLWINDOW = 0x80, WS_EX_NOACTIVATE = 0x08000000;
  const uint SWP_NOACTIVATE = 0x0010, SWP_SHOWWINDOW = 0x0040, SWP_FRAMECHANGED = 0x0020;
  const uint SWP_NOMOVE = 0x0002, SWP_NOSIZE = 0x0001, SWP_NOZORDER = 0x0004;
  const int SW_HIDE = 0;
  const int MAX_CHIPS = 8;
  const int GAP = 2; // px between the strip and what is right of it

  readonly object gate = new object();
  List<Chip> chips = new List<Chip>();
  string root = "";
  IntPtr bar = IntPtr.Zero;
  string lastKey = "";
  bool dirty = true;
  int width, height;
  readonly ToolTip tip = new ToolTip();
  readonly Dictionary<string, Image> images = new Dictionary<string, Image>();
  // The look chosen in Settings: text size, pill, picture, coloured levels, and where it sits.
  float textPx = 12f;
  bool pill = true, showIcon = true, colorLevels = true, atLeft = false;

  public Strip() {
    FormBorderStyle = FormBorderStyle.None;
    ShowInTaskbar = false;
    StartPosition = FormStartPosition.Manual;
    Location = new Point(-32000, -32000);
    Size = new Size(1, 1);
    var timer = new System.Windows.Forms.Timer { Interval = 1000 };
    timer.Tick += (s, e) => Place();
    timer.Start();
    MouseUp += (s, e) => { if (e.Button == MouseButtons.Left) Program.Say("click"); };
  }

  protected override CreateParams CreateParams {
    get {
      var cp = base.CreateParams;
      cp.ExStyle |= WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
      return cp;
    }
  }
  protected override bool ShowWithoutActivation { get { return true; } }

  public void SetRoot(string dir) { lock (gate) { root = dir; dirty = true; } }

  // "style <small|medium|large> <pill 0|1> <icon 0|1> <color 0|1> <tray|left>"
  public void SetStyle(string[] a) {
    lock (gate) {
      textPx = a[1] == "small" ? 11f : a[1] == "large" ? 14f : 12f;
      pill = a[2] != "0";
      showIcon = a[3] != "0";
      colorLevels = a[4] != "0";
      atLeft = a[5] == "left";
      dirty = true;
      lastKey = "";
    }
    Place();
  }

  public void SetChips(List<Chip> list) {
    lock (gate) { chips = list; dirty = true; }
    Place();
  }

  static uint PidOf(IntPtr h) { uint p; GetWindowThreadProcessId(h, out p); return p; }

  bool Embed(IntPtr taskbar) {
    long style = GetWindowLongPtr(Handle, GWL_STYLE).ToInt64();
    SetWindowLongPtr(Handle, GWL_STYLE, new IntPtr((style & ~WS_POPUP) | WS_CHILD | WS_CLIPSIBLINGS));
    SetParent(Handle, taskbar);
    if (GetParent(Handle) != taskbar) return false;
    SetWindowPos(Handle, IntPtr.Zero, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    bar = taskbar;
    lastKey = "";
    dirty = true;
    return true;
  }

  // The taskbar uses the light theme (dark ink pictures, dark text).
  static bool LightTaskbar() {
    try {
      using (var k = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")) {
        object v = k == null ? null : k.GetValue("SystemUsesLightTheme");
        return v is int && (int)v == 1;
      }
    } catch (Exception) { return false; }
  }

  float Scale(IntPtr taskbar) {
    try { uint dpi = GetDpiForWindow(taskbar); if (dpi > 0) return dpi / 96f; } catch (Exception) { }
    using (var g = CreateGraphics()) return g.DpiX / 96f;
  }

  Image Picture(string folder, string file) {
    string p = Path.Combine(Path.Combine(root, folder), file);
    Image img;
    if (images.TryGetValue(p, out img)) return img;
    try { img = File.Exists(p) ? Image.FromFile(p) : null; } catch (Exception) { img = null; }
    images[p] = img;
    return img;
  }

  // Pictures are cached for the lifetime of the app; a long run must not keep every one loaded.
  void ForgetPictures() {
    foreach (var img in images.Values) img.Dispose();
    images.Clear();
  }

  Color ToneColor(string tone, bool light) {
    if (!colorLevels && tone != "off") tone = "plain";
    switch (tone) {
      case "ok": return light ? Color.FromArgb(16, 124, 16) : Color.FromArgb(124, 227, 139);
      case "bad": return light ? Color.FromArgb(196, 43, 28) : Color.FromArgb(255, 107, 107);
      case "warn": return light ? Color.FromArgb(157, 93, 0) : Color.FromArgb(255, 209, 102);
      case "off": return light ? Color.FromArgb(110, 110, 118) : Color.FromArgb(154, 154, 162);
      default: return light ? Color.FromArgb(26, 26, 30) : Color.FromArgb(242, 242, 245);
    }
  }

  static GraphicsPath Pill(RectangleF r) {
    var p = new GraphicsPath();
    float d = r.Height;
    p.AddArc(r.X, r.Y, d, d, 90, 180);
    p.AddArc(r.Right - d, r.Y, d, d, 270, 180);
    p.CloseFigure();
    return p;
  }

  // Lays the chips out in a row (or a column on a left/right taskbar) and draws them into a
  // transparent bitmap the size of the strip.
  Bitmap Render(float s, bool vertical, int thick, out string tooltip) {
    bool light = LightTaskbar();
    string folder = light ? "tray-light" : "tray";
    var shown = new List<Chip>(chips.Count > MAX_CHIPS ? chips.GetRange(0, MAX_CHIPS) : chips);
    int more = chips.Count - shown.Count;
    var names = new List<string>();
    foreach (var c in chips) names.Add(c.Name + ": " + c.Text);
    tooltip = string.Join("\n", names.ToArray());

    // Sizes follow the text size: medium is 12 px text in a 28 px chip with a 20 px picture.
    float k = textPx / 12f;
    int chipH = Math.Min(thick, (int)Math.Round(28 * k * s)), pad = (int)Math.Round(7 * s);
    int icon = showIcon ? (int)Math.Round(20 * k * s) : 0, inner = showIcon ? (int)Math.Round(3 * s) : 0;
    int between = (int)Math.Round(4 * s);
    var font = new Font("Segoe UI Semibold", textPx * s, FontStyle.Regular, GraphicsUnit.Pixel);
    using (var probe = new Bitmap(1, 1))
    using (var pg = Graphics.FromImage(probe)) {
      pg.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;
      // Text is centred in the chip beside the picture, as measured here; the chip's second pad
      // makes a chip with no picture the width the text needs.
      var widths = new List<int>();
      foreach (var c in shown) widths.Add(pad * (showIcon ? 2 : 1) + (showIcon ? icon + inner : 0) + (int)Math.Ceiling(pg.MeasureString(c.Text, font).Width));
      if (more > 0) widths.Add(pad * 2 + (int)Math.Ceiling(pg.MeasureString("+" + more, font).Width));

      int w, h;
      if (vertical) {
        w = thick;
        h = 0; foreach (var cw in widths) h += chipH + between;
        h = Math.Max(1, h - between);
      } else {
        h = thick;
        w = 0; foreach (var cw in widths) w += cw + between;
        w = Math.Max(1, w - between);
      }
      var bmp = new Bitmap(w, h, System.Drawing.Imaging.PixelFormat.Format32bppArgb);
      using (var g = Graphics.FromImage(bmp)) {
        g.SmoothingMode = SmoothingMode.AntiAlias;
        g.InterpolationMode = InterpolationMode.HighQualityBicubic;
        g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;
        g.Clear(Color.Transparent);
        // A faint pill keeps the chips apart and readable on any wallpaper behind a clear taskbar.
        // Turned off, it is still drawn at alpha 1: invisible, but it keeps the chip clickable
        // (Windows sends clicks on fully clear pixels through to the taskbar).
        var pillBrush = new SolidBrush(!pill ? Color.FromArgb(1, 0, 0, 0)
          : light ? Color.FromArgb(28, 0, 0, 0) : Color.FromArgb(36, 255, 255, 255));
        int x = 0, y = 0;
        for (int i = 0; i < widths.Count; i++) {
          int cw = vertical ? Math.Min(widths[i], w) : widths[i];
          var r = vertical
            ? new RectangleF((w - cw) / 2f, y, cw, chipH)
            : new RectangleF(x, (h - chipH) / 2f, cw, chipH);
          using (var path = Pill(r)) g.FillPath(pillBrush, path);
          if (i < shown.Count) {
            var c = shown[i];
            var img = Picture(folder, c.File);
            float ix = r.X + pad - (showIcon ? 2 * s : 0), iy = r.Y + (chipH - icon) / 2f;
            if (img != null && showIcon) g.DrawImage(img, ix, iy, icon, icon);
            using (var brush = new SolidBrush(ToneColor(c.Tone, light))) {
              var size = g.MeasureString(c.Text, font);
              // Centred in the room left of the chip's right pad: beside the picture when it is shown,
              // in the middle of the chip when it isn't.
              float textX = showIcon ? ix + icon + inner : r.X + pad;
              float room = r.Right - pad - textX;
              g.DrawString(c.Text, font, brush, textX + Math.Max(0, (room - size.Width) / 2f), r.Y + (chipH - size.Height) / 2f);
            }
          } else {
            using (var brush = new SolidBrush(ToneColor("plain", light))) {
              string t = "+" + more;
              var size = g.MeasureString(t, font);
              g.DrawString(t, font, brush, r.X + (r.Width - size.Width) / 2f, r.Y + (chipH - size.Height) / 2f);
            }
          }
          x += cw + between;
          y += chipH + between;
        }
        pillBrush.Dispose();
      }
      font.Dispose();
      return bmp;
    }
  }

  void Present(Bitmap bmp) {
    IntPtr screenDc = GetDC(IntPtr.Zero);
    IntPtr memDc = CreateCompatibleDC(screenDc);
    IntPtr hbmp = bmp.GetHbitmap(Color.FromArgb(0));
    IntPtr old = SelectObject(memDc, hbmp);
    var size = new SIZE { W = bmp.Width, H = bmp.Height };
    var src = new POINT { X = 0, Y = 0 };
    var blend = new BLEND { Op = 0, Flags = 0, Alpha = 255, Format = 1 }; // AC_SRC_OVER, AC_SRC_ALPHA
    UpdateLayeredWindow(Handle, screenDc, IntPtr.Zero, ref size, memDc, ref src, 0, ref blend, 2); // ULW_ALPHA
    SelectObject(memDc, old);
    DeleteObject(hbmp);
    DeleteDC(memDc);
    ReleaseDC(IntPtr.Zero, screenDc);
  }

  // The left edge the strip ends at: the notification area's left edge, moved left past every
  // window of another program in the taskbar that reaches into that spot.
  int RightEdge(RECT b) {
    RECT tray;
    IntPtr notify = FindWindowEx(bar, IntPtr.Zero, "TrayNotifyWnd", null);
    int edge = (notify != IntPtr.Zero && GetWindowRect(notify, out tray) && tray.R > tray.L) ? tray.L : b.R;
    var others = Others(b);
    // Several readouts can sit side by side: keep moving left while one overlaps the spot.
    for (bool moved = true; moved; ) {
      moved = false;
      foreach (var r in others) if (r.L < edge && r.R > edge - width - GAP) { edge = r.L; moved = true; }
    }
    return edge;
  }

  // Other programs' windows in the taskbar (readouts and the like), which the strip never covers.
  List<RECT> Others(RECT b) {
    var others = new List<RECT>();
    uint explorer = PidOf(bar), self = (uint)Process.GetCurrentProcess().Id;
    EnumChildWindows(bar, (h, l) => {
      uint p = PidOf(h);
      if (p == explorer || p == self || !IsWindowVisible(h)) return true;
      RECT r;
      if (GetWindowRect(h, out r) && r.R > r.L && r.B > b.T && r.T < b.B) others.Add(r);
      return true;
    }, IntPtr.Zero);
    return others;
  }

  // The left edge the strip starts at, at the left end of the taskbar: past the taskbar buttons when
  // they are aligned to the left (Windows 10, or Windows 11 set so), and past any other program's
  // window already there.
  int LeftEdge(RECT b) {
    int edge = b.L + 4 * GAP;
    IntPtr rebar = FindWindowEx(bar, IntPtr.Zero, "ReBarWindow32", null);
    RECT rr;
    if (rebar != IntPtr.Zero && IsWindowVisible(rebar) && GetWindowRect(rebar, out rr) && rr.R > rr.L && rr.L - b.L < (b.R - b.L) / 4)
      edge = Math.Max(edge, rr.R + GAP);
    var others = Others(b);
    for (bool moved = true; moved; ) {
      moved = false;
      foreach (var r in others) if (r.R > edge && r.L < edge + width + GAP) { edge = r.R + GAP; moved = true; }
    }
    return edge;
  }

  public void Place() {
    lock (gate) {
      IntPtr taskbar = FindWindow("Shell_TrayWnd", null);
      if (taskbar == IntPtr.Zero) return; // Explorer restarting: the strip went with the old taskbar
      if (bar != taskbar || GetParent(Handle) != taskbar) { if (!Embed(taskbar)) return; }
      if (chips.Count == 0 || root == "") {
        if (lastKey != "hidden") { ShowWindow(Handle, SW_HIDE); lastKey = "hidden"; Program.Say("hidden"); }
        return;
      }
      RECT b;
      if (!GetWindowRect(bar, out b)) return;
      bool vertical = (b.B - b.T) > (b.R - b.L);
      bool light = LightTaskbar();
      string theme = light ? "light" : "dark";
      float s = Scale(bar);
      int thick = vertical ? b.R - b.L : b.B - b.T;
      string look = theme + s + thick + vertical;
      if (dirty || look != lastLook) {
        if (!dirty) ForgetPictures(); // only a look change can mean other pictures are needed
        string tooltip;
        using (var bmp = Render(s, vertical, thick, out tooltip)) {
          width = bmp.Width; height = bmp.Height;
          Present(bmp);
        }
        tip.SetToolTip(this, tooltip);
        dirty = false;
        lastLook = look;
        lastKey = "";
      }
      int x, y;
      if (vertical) {
        RECT tray;
        IntPtr notify = FindWindowEx(bar, IntPtr.Zero, "TrayNotifyWnd", null);
        int bottom = (notify != IntPtr.Zero && GetWindowRect(notify, out tray) && tray.B > tray.T) ? tray.T : b.B;
        x = b.L; y = atLeft ? b.T + 4 * GAP : bottom - height - GAP;
      } else {
        x = atLeft ? LeftEdge(b) : RightEdge(b) - width - GAP; y = b.T;
      }
      string key = x + " " + y + " " + width + " " + height;
      if (key == lastKey) return;
      var p = new POINT { X = x, Y = y };
      ScreenToClient(bar, ref p);
      SetWindowPos(Handle, IntPtr.Zero, p.X, p.Y, width, height, SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOZORDER);
      lastKey = key;
      Program.Say("placed " + key);
    }
  }
  string lastLook = "";
}

static class Program {
  [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
  static readonly object outGate = new object();
  static volatile bool quitting;

  static void Quit() { quitting = true; Application.ExitThread(); }

  public static void Say(string line) {
    lock (outGate) { try { Console.Out.WriteLine(line); Console.Out.Flush(); } catch (Exception) { } }
  }

  static bool Alive(int pid) {
    try { return !Process.GetProcessById(pid).HasExited; } catch (Exception) { return false; }
  }

  [STAThread]
  static int Main(string[] args) {
    SetProcessDPIAware();
    int parent = 0;
    for (int i = 0; i + 1 < args.Length; i++) if (args[i] == "--parent") int.TryParse(args[i + 1], out parent);

    var strip = new Strip();
    var made = strip.Handle; // made now, so lines that arrive early can be handed to it
    GC.KeepAlive(made);
    bool explorerGone = false;
    strip.HandleDestroyed += (s, e) => { if (!quitting) { explorerGone = true; Application.ExitThread(); } };
    // The strip is a child of the taskbar: it is never closed by the user, and a closed form is a
    // closed window, so any close but the app's own is taken as the taskbar having gone.
    strip.FormClosing += (s, e) => { if (e.CloseReason != CloseReason.WindowsShutDown && e.CloseReason != CloseReason.TaskManagerClosing) Quit(); };

    var reader = new Thread(() => {
      string line;
      List<Chip> pending = null;
      while ((line = Console.In.ReadLine()) != null) {
        try {
          if (pending != null) {
            if (line == "end") { var list = pending; pending = null; strip.BeginInvoke((Action)(() => strip.SetChips(list))); continue; }
            string[] f = line.Split(new[] { '\t' });
            if (f.Length >= 5 && f[0] == "dev") pending.Add(new Chip { File = f[1], Text = f[2], Tone = f[3], Name = f[4] });
            continue;
          }
          if (line == "items") pending = new List<Chip>();
          else if (line.StartsWith("style ")) {
            string[] a = line.Split(new[] { ' ' }, StringSplitOptions.RemoveEmptyEntries);
            if (a.Length >= 6) strip.BeginInvoke((Action)(() => strip.SetStyle(a)));
          }
          else if (line.StartsWith("root ")) { string dir = line.Substring(5); strip.BeginInvoke((Action)(() => strip.SetRoot(dir))); }
          else if (line == "quit") break;
        } catch (Exception) { }
      }
      try { strip.BeginInvoke((Action)Quit); } catch (Exception) { }
    });
    reader.IsBackground = true;
    reader.Start();

    if (parent > 0) {
      var watch = new System.Windows.Forms.Timer { Interval = 2000 };
      watch.Tick += (s, e) => { if (!Alive(parent)) Quit(); };
      watch.Start();
    }

    Application.Run(strip);
    return explorerGone ? 3 : 0;
  }
}
