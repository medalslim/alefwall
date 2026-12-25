// Test helper: watches the connections of one app and all its child processes.
using System; using System.Collections.Generic; using System.Diagnostics; using System.Net; using System.Runtime.InteropServices;
public static class Watch {
  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct PE { public int size; public int usage; public int pid; public IntPtr heap; public int mod; public int threads; public int parent; public int pri; public int flags; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string exe; }
  [DllImport("kernel32.dll")] static extern IntPtr CreateToolhelp32Snapshot(int f, int p);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool Process32FirstW(IntPtr s, ref PE e);
  [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool Process32NextW(IntPtr s, ref PE e);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("iphlpapi.dll")] static extern int GetExtendedTcpTable(IntPtr t, ref int size, bool sort, int af, int cls, int r);
  [DllImport("iphlpapi.dll")] static extern int GetExtendedUdpTable(IntPtr t, ref int size, bool sort, int af, int cls, int r);
  delegate bool WndProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(WndProc p, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  // Click-through helper windows (style 0x20) do not count; nobody can see them.
  [DllImport("user32.dll")] static extern int GetWindowLong(IntPtr h, int index);
  [DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr h, out int pid);
  public static Dictionary<int, string> Pids; public static SortedDictionary<string, string> Seen; public static int Samples, VisibleWindows; public static double LongestGapMs;

  static void Tree() {
    var parents = new Dictionary<int, PE>(); IntPtr s = CreateToolhelp32Snapshot(2, 0); var e = new PE(); e.size = Marshal.SizeOf(typeof(PE));
    if (Process32FirstW(s, ref e)) do { parents[e.pid] = e; } while (Process32NextW(s, ref e)); CloseHandle(s);
    bool more = true; while (more) { more = false; foreach (var p in parents.Values) if (!Pids.ContainsKey(p.pid) && Pids.ContainsKey(p.parent)) { Pids[p.pid] = p.exe; more = true; } }
  }
  delegate int Call(IntPtr t, ref int size, int af);
  static void Table(Call call, int af, Action<IntPtr> row, int rowSize) {
    int size = 0; call(IntPtr.Zero, ref size, af); size += 65536; IntPtr t = Marshal.AllocHGlobal(size);
    try { if (call(t, ref size, af) != 0) throw new Exception("Windows did not return the connection list"); int n = Marshal.ReadInt32(t); for (int i = 0; i < n; i++) row(IntPtr.Add(t, 4 + i * rowSize)); } finally { Marshal.FreeHGlobal(t); }
  }
  static int Port(IntPtr r, int o) { return (Marshal.ReadByte(r, o) << 8) | Marshal.ReadByte(r, o + 1); }
  static IPAddress Addr(IntPtr r, int o, int len) { var b = new byte[len]; Marshal.Copy(IntPtr.Add(r, o), b, 0, len); return new IPAddress(b); }
  static void Note(double t, int pid, string proto, IPAddress a, int port) {
    if (!Pids.ContainsKey(pid)) return; string where = IPAddress.IsLoopback(a) ? "LOCAL  " : "OUTSIDE";
    string k = where + " " + proto + " " + a + " port " + port + " by " + Pids[pid]; if (!Seen.ContainsKey(k)) Seen[k] = t.ToString("0.0") + "s";
  }
  public static void Run(int root, double seconds) {
    Pids = new Dictionary<int, string>(); Pids[root] = "the app"; Seen = new SortedDictionary<string, string>(); Samples = 0; VisibleWindows = 0; LongestGapMs = 0;
    var w = Stopwatch.StartNew(); double last = 0;
    while (w.Elapsed.TotalSeconds < seconds) {
      Tree(); double t = w.Elapsed.TotalSeconds;
      Call tcp = delegate(IntPtr p, ref int z, int af) { return GetExtendedTcpTable(p, ref z, false, af, 5, 0); };
      Call udp = delegate(IntPtr p, ref int z, int af) { return GetExtendedUdpTable(p, ref z, false, af, 1, 0); };
      // States 1 (closed) and 2 (listening) have no remote side.
      Table(tcp, 2, r => { if (Marshal.ReadInt32(r, 0) > 2 && Port(r, 16) != 0) Note(t, Marshal.ReadInt32(r, 20), "TCP", Addr(r, 12, 4), Port(r, 16)); }, 24);
      Table(tcp, 23, r => { if (Marshal.ReadInt32(r, 48) > 2 && Port(r, 44) != 0) Note(t, Marshal.ReadInt32(r, 52), "TCP", Addr(r, 24, 16), Port(r, 44)); }, 56);
      Table(udp, 2, r => Note(t, Marshal.ReadInt32(r, 8), "UDP local endpoint", Addr(r, 0, 4), Port(r, 4)), 12);
      Table(udp, 23, r => Note(t, Marshal.ReadInt32(r, 24), "UDP local endpoint", Addr(r, 0, 16), Port(r, 20)), 28);
      EnumWindows((h, l) => { int pid; GetWindowThreadProcessId(h, out pid); if (Pids.ContainsKey(pid) && IsWindowVisible(h) && (GetWindowLong(h, -20) & 0x20) == 0) VisibleWindows++; return true; }, IntPtr.Zero);
      Samples++; double now = w.Elapsed.TotalMilliseconds; if (now - last > LongestGapMs) LongestGapMs = now - last; last = now;
      System.Threading.Thread.Sleep(15);
    }
  }
}
