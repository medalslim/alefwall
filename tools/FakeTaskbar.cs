// Test helper: stands in for Windows' taskbar on the desktop that is never shown, and writes
// down what an icon asks of it.
using System; using System.Collections.Generic; using System.Drawing; using System.Runtime.InteropServices; using System.Text; using System.Threading;
public static class FakeTaskbar {
  delegate IntPtr Proc(IntPtr h, uint m, IntPtr w, IntPtr l);
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct CLASS { public uint style; public Proc proc; public int a, b; public IntPtr instance, icon, cursor, back; public string menu, name; }
  [StructLayout(LayoutKind.Sequential)] struct COPY { public IntPtr kind; public int length; public IntPtr data; }
  [StructLayout(LayoutKind.Sequential)] struct MSG { public IntPtr h; public uint m; public IntPtr w, l; public uint t; public int x, y; }
  [StructLayout(LayoutKind.Sequential)] struct RECT { public int l, t, r, b; }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern ushort RegisterClassW(ref CLASS c);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr CreateWindowExW(uint ex, string c, string t, uint s, int x, int y, int w, int h, IntPtr p, IntPtr m, IntPtr i, IntPtr z);
  [DllImport("user32.dll")] static extern IntPtr DefWindowProcW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern bool DestroyWindow(IntPtr h);
  [DllImport("user32.dll")] static extern int GetMessageW(out MSG m, IntPtr h, uint a, uint b);
  [DllImport("user32.dll")] static extern IntPtr DispatchMessageW(ref MSG m);
  [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern uint RegisterWindowMessageW(string n);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowExW(IntPtr p, IntPtr a, string c, string t);
  [DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr h, out int pid);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetMenuStringW(IntPtr m, uint i, StringBuilder s, int n, uint f);
  [DllImport("user32.dll")] static extern int GetMenuItemCount(IntPtr m);
  [DllImport("user32.dll")] static extern uint GetMenuState(IntPtr m, uint i, uint f);
  [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);
  [DllImport("user32.dll")] static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] static extern bool DrawIconEx(IntPtr dc, int x, int y, IntPtr i, int w, int h, int s, IntPtr b, int f);
  [DllImport("user32.dll")] static extern bool GetIconInfo(IntPtr i, out INFO o);
  [DllImport("gdi32.dll")] static extern int GetObjectW(IntPtr h, int n, out BITMAP b);
  [StructLayout(LayoutKind.Sequential)] struct INFO { public bool icon; public int x, y; public IntPtr mask, color; }
  [StructLayout(LayoutKind.Sequential)] struct BITMAP { public int t, w, h, s; public short p, bp; public IntPtr bits; }

  static IntPtr bar; static readonly Proc keep = On; static Bitmap picture, solid;
  static IntPtr owner; static uint callback;
  public static volatile string Tip = "", Log = ""; public static volatile int IconSize;

  public static void Start() {
    var ready = new ManualResetEvent(false);
    TestDesktop.Stay(() => {
      var c = new CLASS { proc = keep, name = "Shell_TrayWnd" }; RegisterClassW(ref c);
      bar = CreateWindowExW(0x80, "Shell_TrayWnd", "", 0x80000000, 0, 0, 800, 48, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero); ready.Set();
      MSG m; while (GetMessageW(out m, IntPtr.Zero, 0, 0) > 0) DispatchMessageW(ref m);
    });
    ready.WaitOne(3000);
  }
  static IntPtr On(IntPtr h, uint m, IntPtr w, IntPtr l) {
    if (m == 0x8001) { DestroyWindow(h); return IntPtr.Zero; }
    if (m != 0x4A) return DefWindowProcW(h, m, w, l);
    var c = (COPY)Marshal.PtrToStructure(l, typeof(COPY));
    if (c.kind.ToInt64() != 1 || Marshal.ReadInt32(c.data) != 0x34753423) return IntPtr.Zero;
    int what = Marshal.ReadInt32(c.data, 4); var d = IntPtr.Add(c.data, 8); int flags = Marshal.ReadInt32(d, 12);
    Log += new[] { "add ", "change ", "delete ", "focus ", "version " }[what];
    if (what == 4) Log += Marshal.ReadInt32(d, 800) + " ";
    if (what > 1) return new IntPtr(1);
    owner = new IntPtr(Marshal.ReadInt32(d, 4));
    if ((flags & 1) != 0) callback = (uint)Marshal.ReadInt32(d, 16);
    if ((flags & 4) != 0) Tip = Marshal.PtrToStringUni(IntPtr.Add(d, 24));
    if ((flags & 2) != 0) {
      var icon = new IntPtr(Marshal.ReadInt32(d, 20)); INFO i; BITMAP b;
      if (GetIconInfo(icon, out i) && GetObjectW(i.color, Marshal.SizeOf(typeof(BITMAP)), out b) != 0) {
        IconSize = b.w; var both = new Bitmap(b.w * 2, b.w);
        using (var g = Graphics.FromImage(both)) { g.Clear(Color.FromArgb(32, 32, 32)); g.FillRectangle(Brushes.WhiteSmoke, b.w, 0, b.w, b.w); var dc = g.GetHdc(); DrawIconEx(dc, 0, 0, icon, b.w, b.w, 0, IntPtr.Zero, 3); DrawIconEx(dc, b.w, 0, icon, b.w, b.w, 0, IntPtr.Zero, 3); g.ReleaseHdc(dc); }
        solid = new Bitmap(b.w, b.w); // Whole pixels only: the same on a dark and on a light ground.
        for (int y = 0; y < b.w; y++) for (int x = 0; x < b.w; x++) if (both.GetPixel(x, y) == both.GetPixel(b.w + x, y)) solid.SetPixel(x, y, both.GetPixel(x, y));
        picture = both;
      }
    }
    return new IntPtr(1);
  }
  // On a dark ground at the left, and on a light one at the right.
  public static void SaveIcon(string file) { picture.Save(file); }
  // The most a pixel differs from the taskbar's own colour: dark, light.
  public static string Contrast() {
    int dark = 0, light = 0, n = picture.Height;
    for (int y = 0; y < n; y++) for (int x = 0; x < n; x++) { dark = Math.Max(dark, Math.Abs(picture.GetPixel(x, y).R - 32)); light = Math.Max(light, Math.Abs(picture.GetPixel(n + x, y).R - 245)); }
    return dark + " " + light;
  }
  // The colour that most of the icon has.
  public static string Colour() {
    var all = new Dictionary<string, int>(); int n = picture.Height;
    for (int y = 1; y < n - 1; y++) for (int x = 1; x < n - 1; x++) {
      var c = solid.GetPixel(x, y); if (c.A != 255) continue;
      var name = c.R.ToString("X2") + c.G.ToString("X2") + c.B.ToString("X2"); int k; all.TryGetValue(name, out k); all[name] = k + 1;
    }
    var most = ""; foreach (var one in all) if (most == "" || one.Value > all[most]) most = one.Key;
    return most;
  }
  // As when Explorer ends, and when it is back.
  public static void End() { PostMessageW(bar, 0x8001, IntPtr.Zero, IntPtr.Zero); Thread.Sleep(200); }
  public static void SayBack() { PostMessageW(owner, RegisterWindowMessageW("TaskbarCreated"), IntPtr.Zero, IntPtr.Zero); }
  public static void Click(int what, int x, int y) { PostMessageW(owner, callback, new IntPtr((x & 0xffff) | (y & 0xffff) << 16), new IntPtr(what | 1 << 16)); }
  static T Do<T>(Func<T> work) { T r = default(T); var done = new ManualResetEvent(false); TestDesktop.Stay(() => { try { r = work(); } catch (Exception e) { Log += e.Message; Console.WriteLine("WRONG " + e); } finally { done.Set(); } }); done.WaitOne(5000); return r; }
  // The icon's own menu. After a choice, Windows shows a fading picture of it, which isn't one.
  static IntPtr Menu() {
    int who, other; int thread = GetWindowThreadProcessId(owner, out who);
    for (int i = 0; i < 60; i++) {
      for (var h = FindWindowExW(IntPtr.Zero, IntPtr.Zero, "#32768", null); h != IntPtr.Zero; h = FindWindowExW(IntPtr.Zero, h, "#32768", null)) if (GetWindowThreadProcessId(h, out other) == thread && IsWindowVisible(h)) return h;
      Thread.Sleep(25);
    }
    return IntPtr.Zero;
  }
  // Opens the menu at a place, and says whether all of it is on the screen. Then its words.
  public static string OpenMenu(int x, int y, string save) {
    Click(0x7B, x, y);
    return Do(() => {
      var h = Menu(); RECT r; if (h == IntPtr.Zero) return "no menu"; Thread.Sleep(250); GetWindowRect(h, out r);
      bool on = r.l >= 0 && r.t >= 0 && r.r <= GetSystemMetrics(0) && r.b <= GetSystemMetrics(1) && r.r > r.l;
      if (save != "") using (var b = new Bitmap(r.r - r.l, r.b - r.t)) { using (var g = Graphics.FromImage(b)) { var dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc); } b.Save(save); }
      var m = SendMessageW(h, 0x1E1, IntPtr.Zero, IntPtr.Zero); var s = new StringBuilder(on ? "on screen" : "NOT ON SCREEN " + r.l + " " + r.t + " " + r.r + " " + r.b);
      for (uint i = 0; i < GetMenuItemCount(m); i++) { var t = new StringBuilder(100); GetMenuStringW(m, i, t, 100, 0x400); s.Append("|" + ((GetMenuState(m, i, 0x400) & 8) != 0 ? "[on] " : "") + t); }
      return s.ToString();
    });
  }
  // By keyboard: down to one of the lines that can be chosen, and Enter. 0 leaves the menu.
  public static void Choose(int line) {
    Do(() => { var h = Menu(); for (int i = 0; i < line; i++) { PostMessageW(h, 0x100, new IntPtr(0x28), IntPtr.Zero); Thread.Sleep(60); } PostMessageW(h, 0x100, new IntPtr(line == 0 ? 27 : 13), IntPtr.Zero); return 0; });
    Thread.Sleep(400);
  }
  public static int[] Screen() { return new[] { GetSystemMetrics(0), GetSystemMetrics(1) }; }
}
