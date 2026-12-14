// Batteries Windows already knows about: paired Bluetooth devices and Xbox controllers; and the Misiom
// Alpha Pro headset, read through Misiom's own audio driver.
// Prints one JSON line per scan. With --every N it keeps scanning until the app (--parent) exits.
//
// The same work as system-batteries.ps1, as a small program: kept running, PowerShell holds about
// 120 MB, this about a tenth of that. Built by scripts/build-batteries.js with the C# compiler in
// Windows, which only takes C# 5. The app falls back to the PowerShell script if this is missing.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using Windows.Gaming.Input;

static class Program
{
    const uint FILTER_PRESENT = 0x100, FILTER_CLASS = 0x200;
    const string BLUETOOTH_CLASS = "{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}";
    const string SYSTEM_CLASS = "{4d36e97d-e325-11ce-bfc1-08002be10318}";

    [StructLayout(LayoutKind.Sequential)]
    struct PropertyKey { public Guid Fmtid; public uint Pid; }
    static PropertyKey Key(string guid, uint pid) { PropertyKey k; k.Fmtid = new Guid(guid); k.Pid = pid; return k; }

    static readonly PropertyKey BATTERY = Key("104EA319-6EE2-4701-BD47-8DDBF425BBE5", 2);
    static readonly PropertyKey CONNECTED = Key("83DA6326-97A6-4088-9453-A1923F573B29", 15);
    static readonly PropertyKey NAME = Key("b725f130-47ef-101a-a5f1-02608c9eebac", 10);
    static readonly PropertyKey CONTAINER = Key("8c7ed206-3f8a-4827-b3ab-ae9e1faefc6c", 2); // DEVPKEY_Device_ContainerId
    const string KEYBOARD_CLASS = "{4d36e96b-e325-11ce-bfc1-08002be10318}";
    const string MOUSE_CLASS = "{4d36e96f-e325-11ce-bfc1-08002be10318}";

    [DllImport("cfgmgr32.dll", CharSet = CharSet.Unicode)]
    static extern int CM_Get_Device_ID_List_SizeW(out int length, string filter, uint flags);
    [DllImport("cfgmgr32.dll", CharSet = CharSet.Unicode)]
    static extern int CM_Get_Device_ID_ListW(string filter, char[] buffer, int length, uint flags);
    [DllImport("cfgmgr32.dll", CharSet = CharSet.Unicode)]
    static extern int CM_Locate_DevNodeW(out uint node, string id, uint flags);
    [DllImport("cfgmgr32.dll", CharSet = CharSet.Unicode)]
    static extern int CM_Get_DevNode_PropertyW(uint node, ref PropertyKey key, out uint type, byte[] buffer, ref int size, uint flags);

    [StructLayout(LayoutKind.Sequential)]
    struct PadBattery { public byte Type; public byte Level; }
    [DllImport("xinput1_4.dll")]
    static extern uint XInputGetBatteryInformation(uint user, byte deviceType, out PadBattery info);

    static byte[] Read(uint node, PropertyKey key)
    {
        uint type;
        int size = 512;
        byte[] buffer = new byte[size];
        if (CM_Get_DevNode_PropertyW(node, ref key, out type, buffer, ref size, 0) != 0) return null;
        Array.Resize(ref buffer, size);
        return buffer;
    }

    static string[] Ids(string classGuid)
    {
        uint flags = FILTER_CLASS | FILTER_PRESENT;
        int length;
        if (CM_Get_Device_ID_List_SizeW(out length, classGuid, flags) != 0) return new string[0];
        char[] ids = new char[length];
        if (CM_Get_Device_ID_ListW(classGuid, ids, length, flags) != 0) return new string[0];
        return new string(ids).Split(new[] { '\0' }, StringSplitOptions.RemoveEmptyEntries);
    }

    static string Text(byte[] value) { return value == null ? null : Encoding.Unicode.GetString(value).TrimEnd('\0'); }

    // What Windows made of each physical device (one container id per device): its keyboard and
    // mouse parts (sound endpoints are left out: a speaker has them as much as a headset). A Bluetooth device's name often doesn't say what it is (issue #378:
    // "Rockfall 3 WL" is a keyboard), but the devices Windows made for it do.
    static void AddClass(Dictionary<Guid, int> kinds, string classGuid, int bit)
    {
        foreach (string id in Ids(classGuid))
        {
            uint node;
            if (CM_Locate_DevNodeW(out node, id, 0) != 0) continue;
            byte[] container = Read(node, CONTAINER);
            if (container == null || container.Length != 16) continue;
            Guid g = new Guid(container);
            int have;
            kinds.TryGetValue(g, out have);
            kinds[g] = have | bit;
        }
    }

    static Dictionary<Guid, int> ContainerKinds()
    {
        var kinds = new Dictionary<Guid, int>();
        try { AddClass(kinds, KEYBOARD_CLASS, 1); AddClass(kinds, MOUSE_CLASS, 2); }
        catch (Exception) { }
        return kinds;
    }

    // Only a clear answer: a gaming mouse often has a keyboard part too, so both together say nothing.
    static string TypeOf(uint node, Dictionary<Guid, int> kinds)
    {
        byte[] container = Read(node, CONTAINER);
        if (container == null || container.Length != 16) return null;
        int k;
        if (!kinds.TryGetValue(new Guid(container), out k)) return null;
        if (k == 1) return "keyboard";
        if (k == 2) return "mouse";
        return null;
    }

    static void Bluetooth(List<string> found)
    {
        var kinds = ContainerKinds();
        // Classic Bluetooth device nodes (BTHENUM\DEV_<mac>\...), by address: their name and link state.
        var devices = new Dictionary<string, uint>();
        foreach (string id in Ids(BLUETOOTH_CLASS))
        {
            uint node;
            if (CM_Locate_DevNodeW(out node, id, 0) != 0) continue;
            var dev = System.Text.RegularExpressions.Regex.Match(id, @"^BTHENUM\\DEV_([0-9A-F]{12})\\", System.Text.RegularExpressions.RegexOptions.IgnoreCase);
            if (dev.Success) devices[dev.Groups[1].Value.ToUpperInvariant()] = node;
            byte[] battery = Read(node, BATTERY);
            if (battery == null || battery.Length < 1) continue;
            byte[] connected = Read(node, CONNECTED);
            string label = Text(Read(node, NAME)) ?? "Bluetooth device";
            found.Add(Entry("bt:" + id, label, "bluetooth", battery[0], connected == null || connected[0] != 0, TypeOf(node, kinds)));
        }
        // Classic headsets: Windows keeps the battery on the Hands-Free service node (System class),
        // whose own link state reads false. Name and link state come from the device node instead.
        foreach (string id in Ids(SYSTEM_CLASS))
        {
            if (!id.StartsWith(@"BTHENUM\", StringComparison.OrdinalIgnoreCase)) continue;
            uint node;
            if (CM_Locate_DevNodeW(out node, id, 0) != 0) continue;
            byte[] battery = Read(node, BATTERY);
            if (battery == null || battery.Length < 1) continue;
            var mac = System.Text.RegularExpressions.Regex.Match(id, @"&([0-9A-F]{12})_C[0-9A-F]+$", System.Text.RegularExpressions.RegexOptions.IgnoreCase);
            uint device;
            if (!mac.Success || !devices.TryGetValue(mac.Groups[1].Value.ToUpperInvariant(), out device)) continue;
            if (Read(device, BATTERY) != null) continue; // already listed from the device node
            byte[] connected = Read(device, CONNECTED);
            string label = Text(Read(device, NAME)) ?? Text(Read(node, NAME)) ?? "Bluetooth headset";
            found.Add(Entry("bt:" + id, label, "bluetooth", battery[0], connected == null || connected[0] != 0, TypeOf(device, kinds)));
        }
    }

    static void XInput(List<string> found)
    {
        int[] levels = { 5, 35, 65, 100 };
        bool unread = false; // a pad is connected but XInput has no battery for it
        int listed = 0;
        try
        {
            for (uint slot = 0; slot < 4; slot++)
            {
                PadBattery info;
                if (XInputGetBatteryInformation(slot, 0, out info) != 0) continue;
                if (info.Type != 2 && info.Type != 3) { unread = true; continue; } // alkaline and rechargeable; wired pads report neither
                listed++;
                found.Add(Entry("xinput:" + slot, "Xbox controller " + (slot + 1), "xinput", levels[Math.Min((int)info.Level, 3)], true));
            }
        }
        catch (DllNotFoundException) { }
        catch (EntryPointNotFoundException) { }
        if (unread && listed == 0)
        {
            try { GamingInput(found); } catch (Exception) { }
        }
    }

    static bool primed;

    // Some pads on classic Bluetooth (045E:02FD) get no battery type from XInput, but
    // Windows.Gaming.Input does report their level. Only asked when XInput came up empty.
    static void GamingInput(List<string> found)
    {
        if (!primed) // the list fills a moment after the first look
        {
            var first = RawGameController.RawGameControllers;
            Thread.Sleep(1000);
            primed = true;
        }
        int n = 0;
        foreach (RawGameController pad in RawGameController.RawGameControllers)
        {
            if (pad.HardwareVendorId != 0x045E || !pad.IsWireless) continue;
            var report = pad.TryGetBatteryReport();
            if (report == null) continue;
            int? remaining = report.RemainingCapacityInMilliwattHours, full = report.FullChargeCapacityInMilliwattHours;
            if (!remaining.HasValue || !full.HasValue || full.Value <= 0) continue;
            int level = Math.Min((int)Math.Round(100.0 * remaining.Value / full.Value), 100);
            string id = "xinput:wgi:" + pad.HardwareProductId.ToString("x4") + ":" + n;
            n++;
            found.Add(Entry(id, "Xbox controller " + n, "xinput", level, true));
        }
    }

    // Misiom headsets on their 2.4G dongles: Alpha Pro 39a5:3ff1 (issue #421), Scorpio 3206:7015 (issue #451), as
    // Misiom's O HUB 1.1.1 reads them
    // (usbDevice.js, windowsUsbControl.js; read 2026-12-10): not over HID but through the "xmosctl" audio
    // interface of Misiom's own driver (shengmang-misiom.inf), DeviceIoControl 0x2214D3 with a 128-byte
    // request: 23, 67, 23, 0x87 as 32-bit words, 1 at offset 24. The answer is 87 <level>; 00 00 = off,
    // 87 00 = not ready yet. O HUB asks every 5 minutes; this asks at most once a minute. No charging state.
    // Without Misiom's driver the interface isn't there and nothing is listed. Not confirmed on hardware.
    static readonly Guid KSCATEGORY_AUDIO = new Guid("6994AD04-93EF-11D0-A3CC-00A0C9223196");
    static readonly Guid KSCATEGORY_DEVICECONTROL = new Guid("50894FA4-9206-4A91-8728-CF6F268F271D"); // O HUB's second choice
    const uint MISIOM_IOCTL = 0x002214D3;
    static readonly string[][] MISIOM = { new[] { "39a5", "3ff1", "Misiom Alpha Pro" }, new[] { "3206", "7015", "Misiom Scorpio" } };
    static readonly Dictionary<string, DateTime> misiomAskedAt = new Dictionary<string, DateTime>();
    static readonly Dictionary<string, int> misiomLevel = new Dictionary<string, int>();
    static readonly Dictionary<string, bool> misiomOn = new Dictionary<string, bool>();

    [DllImport("cfgmgr32.dll", CharSet = CharSet.Unicode)]
    static extern int CM_Get_Device_Interface_List_SizeW(out int length, ref Guid cls, string device, uint flags);
    [DllImport("cfgmgr32.dll", CharSet = CharSet.Unicode)]
    static extern int CM_Get_Device_Interface_ListW(ref Guid cls, string device, char[] buffer, int length, uint flags);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern Microsoft.Win32.SafeHandles.SafeFileHandle CreateFileW(string path, uint access, uint share, IntPtr security, uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool DeviceIoControl(Microsoft.Win32.SafeHandles.SafeFileHandle device, uint code, byte[] input, int inputSize, byte[] output, int outputSize, out int returned, IntPtr overlapped);

    static string MisiomPath(string vid, string pid)
    {
        return MisiomPath(KSCATEGORY_AUDIO, vid, pid, true) ?? MisiomPath(KSCATEGORY_DEVICECONTROL, vid, pid, false);
    }

    static string MisiomPath(Guid cls, string vid, string pid, bool xmosctl)
    {
        int length;
        if (CM_Get_Device_Interface_List_SizeW(out length, ref cls, null, 0) != 0 || length <= 1) return null;
        char[] list = new char[length];
        if (CM_Get_Device_Interface_ListW(ref cls, null, list, length, 0) != 0) return null;
        foreach (string path in new string(list).Split(new[] { '\0' }, StringSplitOptions.RemoveEmptyEntries))
        {
            string p = path.ToLowerInvariant();
            if (p.Contains("vid_" + vid + "&pid_" + pid + "&mi_") && (!xmosctl || p.EndsWith("\\xmosctl"))) return path;
        }
        return null;
    }

    static void PutWord(byte[] b, int offset, uint value) { BitConverter.GetBytes(value).CopyTo(b, offset); }

    // 87 <level> as O HUB reads it: the level, 0 when off, -1 when there is no answer (or not ready).
    public static int MisiomLevel(byte[] reply)
    {
        if (reply == null || reply.Length < 2) return -1;
        if (reply[0] == 0 && reply[1] == 0) return 0;
        if (reply[0] != 0x87 || reply[1] < 1 || reply[1] > 100) return -1;
        return reply[1];
    }

    static int AskMisiom(string path)
    {
        using (var h = CreateFileW(path, 0xC0000000, 3, IntPtr.Zero, 3, 0, IntPtr.Zero))
        {
            if (h.IsInvalid) return -1;
            var request = new byte[128];
            PutWord(request, 0, 23); PutWord(request, 4, 67); PutWord(request, 8, 23); PutWord(request, 12, 0x87); PutWord(request, 24, 1);
            for (int attempt = 0; attempt < 3; attempt++)
            {
                var reply = new byte[128];
                int returned;
                if (DeviceIoControl(h, MISIOM_IOCTL, request, request.Length, reply, reply.Length, out returned, IntPtr.Zero))
                {
                    int level = MisiomLevel(reply);
                    if (level >= 0) return level;
                }
                Thread.Sleep(500);
            }
            return -1;
        }
    }

    static void Misiom(List<string> found)
    {
        foreach (string[] model in MISIOM)
        {
            string id = "audio:" + model[0] + ":" + model[1];
            string path = MisiomPath(model[0], model[1]);
            if (path == null) { misiomLevel.Remove(id); continue; }
            DateTime asked;
            if (!misiomAskedAt.TryGetValue(id, out asked) || DateTime.UtcNow - asked >= TimeSpan.FromSeconds(60))
            {
                misiomAskedAt[id] = DateTime.UtcNow;
                int level = AskMisiom(path);
                if (level > 0) { misiomLevel[id] = level; misiomOn[id] = true; }
                else if (level == 0) misiomOn[id] = false;
            }
            // Off, it keeps its last level, as a Bluetooth device that went away does.
            int last;
            if (misiomLevel.TryGetValue(id, out last)) found.Add(Entry(id, model[2], "misiom", last, misiomOn[id]));
        }
    }

    static string Entry(string id, string name, string kind, int capacity, bool connected, string type = null)
    {
        return "{\"id\":" + Quote(id) + ",\"name\":" + Quote(name) + ",\"kind\":" + Quote(kind) +
            ",\"capacity\":" + capacity + ",\"connected\":" + (connected ? "true" : "false") +
            (type == null ? "" : ",\"type\":" + Quote(type)) + "}";
    }

    static string Quote(string s)
    {
        var sb = new StringBuilder("\"");
        foreach (char c in s)
        {
            if (c == '"' || c == '\\') sb.Append('\\').Append(c);
            else if (c < 0x20) sb.Append("\\u").Append(((int)c).ToString("x4"));
            else sb.Append(c);
        }
        return sb.Append('"').ToString();
    }

    static bool Alive(int pid)
    {
        try { return !Process.GetProcessById(pid).HasExited; }
        catch { return false; }
    }

    static int Main(string[] args)
    {
        int every = 0, parent = 0;
        for (int i = 0; i + 1 < args.Length; i++)
        {
            if (args[i] == "--every") int.TryParse(args[i + 1], out every);
            if (args[i] == "--parent") int.TryParse(args[i + 1], out parent);
        }
        Console.OutputEncoding = new UTF8Encoding(false);
        while (true)
        {
            var found = new List<string>();
            try { Bluetooth(found); } catch (Exception) { }
            XInput(found);
            try { Misiom(found); } catch (Exception) { }
            try
            {
                Console.Out.WriteLine("[" + string.Join(",", found.ToArray()) + "]");
                Console.Out.Flush();
            }
            catch (Exception) { return 0; } // the app has gone and closed the pipe
            if (every <= 0) return 0;
            Thread.Sleep(every * 1000);
            if (parent != 0 && !Alive(parent)) return 0;
        }
    }
}
