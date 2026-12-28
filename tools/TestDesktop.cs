// Test helper: runs an app on a separate Windows desktop that is never shown.
// Everything started here sits in one job, so it all ends when this script ends.
using System; using System.Collections.Generic; using System.Diagnostics; using System.Drawing; using System.IO; using System.Runtime.InteropServices; using System.Text; using System.Threading;
public static class TestDesktop {
  static readonly string Name = "AlefwallTest" + Environment.GetEnvironmentVariable("ALEFWALL_TEST_NAME");
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct SI { public int cb; public string r; public string desktop; public string title; public int x, y, w, h, cx, cy, fill, flags; public short show, r2; public IntPtr r3, i, o, e; }
  [StructLayout(LayoutKind.Sequential)] struct PI { public IntPtr process, thread; public int pid, tid; }
  [StructLayout(LayoutKind.Sequential)] struct LIMITS { public long a, b; public uint flags; public UIntPtr c, d; public uint e; public UIntPtr f; public uint g, h; public ulong i, j, k, l, m, n; public UIntPtr o, p, q, r; }
  [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateDesktopW(string name, IntPtr a, IntPtr b, int c, uint access, IntPtr d);
  [DllImport("user32.dll")] static extern IntPtr GetThreadDesktop(int tid);
  [DllImport("user32.dll")] static extern bool SetThreadDesktop(IntPtr d);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool GetUserObjectInformationW(IntPtr h, int i, StringBuilder s, int n, IntPtr need);
  [DllImport("kernel32.dll")] static extern int GetCurrentThreadId();
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CreateProcessW(string app, StringBuilder cmd, IntPtr a, IntPtr b, bool inherit, uint flags, IntPtr env, string dir, ref SI si, out PI pi);
  [DllImport("kernel32.dll")] static extern IntPtr CreateJobObjectW(IntPtr a, IntPtr n);
  [DllImport("kernel32.dll")] static extern bool SetInformationJobObject(IntPtr j, int c, ref LIMITS l, int n);
  [DllImport("kernel32.dll")] static extern bool AssignProcessToJobObject(IntPtr j, IntPtr p);
  [DllImport("kernel32.dll")] static extern bool TerminateJobObject(IntPtr j, uint code);
  [DllImport("kernel32.dll")] static extern bool QueryInformationJobObject(IntPtr j, int c, IntPtr b, int n, IntPtr r);
  [DllImport("kernel32.dll")] static extern uint ResumeThread(IntPtr t);
  [DllImport("kernel32.dll")] static extern bool TerminateProcess(IntPtr p, uint c);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll")] static extern bool QueryProcessCycleTime(IntPtr p, out ulong c);
  [DllImport("kernel32.dll")] static extern bool QueryThreadCycleTime(IntPtr t, out ulong c);
  [DllImport("kernel32.dll")] static extern IntPtr GetCurrentThread();
  // Exact processor cycles, and how many one busy core counts in a second.
  public static double Cycles(int pid) { ulong c; using (var p = Process.GetProcessById(pid)) { QueryProcessCycleTime(p.Handle, out c); } return c; }
  public static double CyclesPerSecond() { double best = 0; for (int i = 0; i < 5; i++) { ulong a, b; var w = Stopwatch.StartNew(); QueryThreadCycleTime(GetCurrentThread(), out a); while (w.ElapsedMilliseconds < 60) { } QueryThreadCycleTime(GetCurrentThread(), out b); best = Math.Max(best, (b - a) / w.Elapsed.TotalSeconds); } return best; }
  delegate bool WndProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumDesktopWindows(IntPtr d, WndProc p, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr h, out int pid);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);

  static IntPtr mine, users, job; static string stopFile; static int launches, limit; static volatile bool done;
  public static string UsersDesktop; public static int LooksAtUsersDesktop; public static volatile int SeenByUser;

  public static void Begin(string stop, int maxLaunches, int maxSeconds) {
    stopFile = stop; limit = maxLaunches;
    users = GetThreadDesktop(GetCurrentThreadId());
    var n = new StringBuilder(64); GetUserObjectInformationW(users, 2, n, 128, IntPtr.Zero); UsersDesktop = n.ToString();
    if (UsersDesktop != "Default") throw new Exception("not started from the normal desktop: " + UsersDesktop);
    mine = CreateDesktopW(Name, IntPtr.Zero, IntPtr.Zero, 0, 0x10000000, IntPtr.Zero);
    if (mine == IntPtr.Zero) throw new Exception("could not make the test desktop: " + Marshal.GetLastWin32Error());
    job = CreateJobObjectW(IntPtr.Zero, IntPtr.Zero);
    var l = new LIMITS(); l.flags = 0x2000; // everything ends when the job handle closes
    if (!SetInformationJobObject(job, 9, ref l, Marshal.SizeOf(typeof(LIMITS)))) throw new Exception("job limits");
    var guard = new Thread(() => Guard(maxSeconds)); guard.IsBackground = true; guard.Priority = ThreadPriority.AboveNormal; guard.Start();
  }

  // Ends everything at the time limit, on the stop file, or if one of our windows ever reaches the person's desktop.
  static void Guard(int maxSeconds) {
    var w = Stopwatch.StartNew();
    while (!done) {
      string why = null;
      if (CountOnUsersDesktop() > 0) { SeenByUser++; why = "A TEST WINDOW REACHED THE NORMAL DESKTOP"; }
      else if (w.Elapsed.TotalSeconds > maxSeconds) why = "time limit";
      else if (File.Exists(stopFile)) why = "stop file";
      if (why != null) { TerminateJobObject(job, 5); Console.WriteLine("STOPPED: " + why); Console.Out.Flush(); Environment.Exit(5); }
      Thread.Sleep(15);
    }
  }

  public static int[] Pids() {
    int n = 8 + 256 * IntPtr.Size; IntPtr b = Marshal.AllocHGlobal(n);
    try { if (!QueryInformationJobObject(job, 3, b, n, IntPtr.Zero)) return new int[0]; var r = new int[Marshal.ReadInt32(b, 4)]; for (int i = 0; i < r.Length; i++) r[i] = (int)Marshal.ReadIntPtr(b, 8 + i * IntPtr.Size); return r; }
    finally { Marshal.FreeHGlobal(b); }
  }
  static int CountOnUsersDesktop() {
    var pids = new HashSet<int>(Pids()); int n = 0;
    EnumDesktopWindows(users, (h, l) => { int p; GetWindowThreadProcessId(h, out p); if (pids.Contains(p)) n++; return true; }, IntPtr.Zero);
    LooksAtUsersDesktop++; return n;
  }

  public static int Launch(string exe, string words = "", bool hidden = false) {
    if (File.Exists(stopFile)) throw new Exception("stop file present");
    if (++launches > limit) throw new Exception("launch limit reached");
    var si = new SI(); si.cb = Marshal.SizeOf(typeof(SI)); si.desktop = "WinSta0\\" + Name; PI pi;
    if (hidden) si.flags = 1; // as programs that Windows asks about are started, with SW_HIDE
    // Suspended until it is inside the job, so it can never run outside it.
    if (!CreateProcessW(exe, new StringBuilder("\"" + exe + "\" " + words), IntPtr.Zero, IntPtr.Zero, false, 0x4 | 0x08000000, IntPtr.Zero, null, ref si, out pi)) throw new Exception("start failed: " + Marshal.GetLastWin32Error());
    if (!AssignProcessToJobObject(job, pi.process)) { TerminateProcess(pi.process, 5); throw new Exception("job"); }
    ResumeThread(pi.thread); CloseHandle(pi.thread); CloseHandle(pi.process); return pi.pid;
  }

  // How the title of the window begins that is looked for.
  public static string Title = "Alefwall";
  static IntPtr Find(int pid) {
    IntPtr f = IntPtr.Zero;
    EnumDesktopWindows(mine, (h, l) => { int p; GetWindowThreadProcessId(h, out p); var t = new StringBuilder(80); GetWindowText(h, t, 80); if (p == pid && IsWindowVisible(h) && t.ToString().StartsWith(Title)) f = h; return true; }, IntPtr.Zero);
    return f;
  }
  static T OnTestDesktop<T>(Func<T> work) {
    T r = default(T); Exception x = null;
    var t = new Thread(() => { try { if (!SetThreadDesktop(mine)) throw new Exception("desktop"); r = work(); } catch (Exception e) { x = e; } }); t.Start(); t.Join();
    if (x != null) throw x; return r;
  }
  // A thread that lives on the test desktop until the script ends.
  public static void Stay(Action work) { var t = new Thread(() => { if (SetThreadDesktop(mine)) work(); }); t.IsBackground = true; t.Start(); }
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr CreateWindowExW(uint ex, string kind, string title, uint style, int x, int y, int w, int t, IntPtr a, IntPtr b, IntPtr c, IntPtr d);
  [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] static extern int GetMessageW(IntPtr m, IntPtr h, uint a, uint b);
  [DllImport("user32.dll")] static extern IntPtr DispatchMessageW(IntPtr m);
  // Another window takes the focus and covers a corner, as when a person works in another app.
  public static void WorkElsewhere() {
    Stay(() => {
      var h = CreateWindowExW(0, "STATIC", "Another app", 0x10CF0000, 0, 0, 300, 200, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero); SetForegroundWindow(h);
      var m = Marshal.AllocHGlobal(64); while (!done && GetMessageW(m, IntPtr.Zero, 0, 0) > 0) DispatchMessageW(m);
    });
  }
  static int Colours(IntPtr h, string save) {
    using (var b = new Bitmap(1200, 700)) {
      using (var g = Graphics.FromImage(b)) { IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc); }
      if (save != null) b.Save(save);
      var seen = new HashSet<int>(); for (int y = 60; y < 600; y += 3) for (int x = 20; x < 900; x += 2) seen.Add(b.GetPixel(x, y).ToArgb()); return seen.Count;
    }
  }
  public static int ColoursNow(int pid, string save) { return OnTestDesktop(() => { var h = Find(pid); return h == IntPtr.Zero ? -1 : Colours(h, save); }); }
  // Milliseconds from starting the program until its window has really drawn its content.
  public static double Startup(string exe) {
    return OnTestDesktop(() => {
      var w = Stopwatch.StartNew(); int pid = Launch(exe);
      while (w.Elapsed.TotalSeconds < 8) { var h = Find(pid); if (h != IntPtr.Zero) { double t = w.Elapsed.TotalMilliseconds; if (Colours(h, null) >= 12) return t; } Thread.Sleep(3); }
      return -1;
    });
  }
  [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, int m, IntPtr w, IntPtr l);
  // Of a question by Windows' message box: which button Enter presses, and pressing one of them.
  public static int EnterPresses(int pid) { return OnTestDesktop(() => { var r = new RECT(); IntPtr a; SendMessageTimeoutW(Find(pid), 0x400, IntPtr.Zero, ref r, 2, 3000, out a); return (int)((long)a & 0xffff); }); }
  // Another program's window in front of everything, that puts itself back there again and again.
  public static void StayInFront(int seconds) {
    Stay(() => {
      var h = CreateWindowExW(0x08080028, "STATIC", "Other words", 0x90000000, 0, 0, 4000, 3000, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero); var w = Stopwatch.StartNew();
      while (!done && w.Elapsed.TotalSeconds < seconds) { SetWindowPos(h, new IntPtr(-1), 0, 0, 0, 0, 0x13); Thread.Sleep(5); }
      DestroyWindow(h);
    });
  }
  [DllImport("user32.dll")] static extern bool DestroyWindow(IntPtr h);
  public static void Press(int pid, int button) { PostMessageW(Find(pid), 0x111, new IntPtr(button), IntPtr.Zero); }
  // Presses the window's X, as a person would. Returns milliseconds until the program ended, or -1.
  public static double PressX(int pid) {
    var p = Process.GetProcessById(pid); var w = Stopwatch.StartNew(); PostMessageW(Find(pid), 0x10, IntPtr.Zero, IntPtr.Zero);
    return p.WaitForExit(8000) ? w.Elapsed.TotalMilliseconds : -1;
  }
  [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int how);
  [StructLayout(LayoutKind.Sequential)] struct RECT { public int l, t, r, b; }
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsZoomed(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr GetWindowDpiAwarenessContext(IntPtr h);
  [DllImport("user32.dll")] static extern bool AreDpiAwarenessContextsEqual(IntPtr a, IntPtr b);
  [DllImport("user32.dll")] static extern IntPtr SendMessageTimeoutW(IntPtr h, int m, IntPtr w, ref RECT l, uint flags, uint ms, out IntPtr answer);
  [DllImport("ntdll.dll")] static extern int NtSuspendProcess(IntPtr p);
  // Place, size and state of the window, or "none".
  public static string Where(int pid) { return OnTestDesktop(() => { var h = Find(pid); RECT r; if (h == IntPtr.Zero || !GetWindowRect(h, out r)) return "none"; return r.l + " " + r.t + " " + (r.r - r.l) + " " + (r.b - r.t) + (IsIconic(h) ? " minimised" : IsZoomed(h) ? " maximised" : " normal"); }); }
  public static bool PerMonitorV2(int pid) { return OnTestDesktop(() => AreDpiAwarenessContextsEqual(GetWindowDpiAwarenessContext(Find(pid)), new IntPtr(-4))); }
  // What Windows says when the window reaches a screen with another scaling.
  public static void Rescale(int pid, int dpi, int x, int y, int w, int t) { OnTestDesktop(() => { var r = new RECT { l = x, t = y, r = x + w, b = y + t }; IntPtr a; SendMessageTimeoutW(Find(pid), 0x2E0, new IntPtr(dpi | dpi << 16), ref r, 2, 3000, out a); return 0; }); }
  // Only for a program that was started here.
  public static void Freeze(int pid) { if (Array.IndexOf(Pids(), pid) < 0) throw new Exception("not ours"); using (var p = Process.GetProcessById(pid)) NtSuspendProcess(p.Handle); }
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int t, uint flags);
  public static void Show(int pid, int how) { OnTestDesktop(() => ShowWindow(Find(pid), how)); }
  // Puts one window exactly on top of the other.
  public static void Cover(int back, int front) { OnTestDesktop(() => SetWindowPos(Find(back), IntPtr.Zero, 0, 0, 1000, 700, 0x10) && SetWindowPos(Find(front), IntPtr.Zero, 0, 0, 1000, 700, 0x10)); }
  static int Picture(IntPtr h) { using (var b = new Bitmap(900, 700)) { using (var g = Graphics.FromImage(b)) { IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc); } int s = 17; for (int y = 0; y < 700; y += 2) for (int x = 0; x < 900; x += 2) s = s * 31 + b.GetPixel(x, y).ToArgb(); return s; } }
  // Whether the window's picture changes within three seconds.
  public static bool Moving(int pid) { return OnTestDesktop(() => { var h = Find(pid); int a = Picture(h); Thread.Sleep(3000); return Picture(h) != a; }); }
  public static void CloseApps() { TerminateJobObject(job, 0); var w = Stopwatch.StartNew(); while (Pids().Length > 0 && w.ElapsedMilliseconds < 5000) Thread.Sleep(20); }
  public static void End() { CloseApps(); done = true; }
}
