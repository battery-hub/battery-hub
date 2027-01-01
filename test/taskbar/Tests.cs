using System;
using TaskbarStrip;

static class Tests
{
    static int failed;

    static void Eq(string name, object expected, object actual)
    {
        if (Equals(expected, actual)) return;
        failed++;
        Console.WriteLine("FAIL " + name + ": expected " + expected + ", got " + actual);
    }

    static int Main()
    {
        Box screen = new Box(0, 0, 1920, 1080);
        Box bar = new Box(0, 1032, 1920, 1080);
        Box at = Core.Place(bar, 1700, 140, 8);
        Eq("right edge sits left of tray", 1692, at.Right);
        Eq("left edge", 1552, at.Left);
        Eq("top is the taskbar's", 1032, at.Top);
        Eq("moves down with a leaving taskbar", 1060, Core.Place(new Box(0, 1060, 1920, 1108), 1700, 140, 8).Top);

        Eq("shown taskbar", true, Core.TaskbarRaised(bar, screen));
        Eq("auto-hidden taskbar", false, Core.TaskbarRaised(new Box(0, 1078, 1920, 1126), screen));
        Eq("taskbar starting to leave", false, Core.TaskbarRaised(new Box(0, 1035, 1920, 1083), screen));

        Eq("glide moves part of the way", 135, Core.Glide(100, 200));
        Eq("glide goes back too", 165, Core.Glide(200, 100));
        Eq("glide lands", 200, Core.Glide(199, 200));
        Eq("glide never stalls", 101, Core.Glide(100, 102));

        Eq("tooltip is name over status", "Infiniarc mouse\nCharging, 85%", Core.TipText("Infiniarc mouse: Charging, 85%"));
        Eq("colon in the name stays", "G: Pro\n50%", Core.TipText("G: Pro: 50%"));
        Eq("no status, one line", "Headset", Core.TipText("Headset"));

        Console.WriteLine(failed == 0 ? "All tests passed" : failed + " failed");
        return failed == 0 ? 0 : 1;
    }
}
