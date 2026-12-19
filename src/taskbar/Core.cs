using System;

namespace TaskbarStrip
{
    public class Item
    {
        public string Id;
        public string Kind;
        public string Title;
        public int Percent;
        public bool Charging;
        public bool Low;
    }

    public struct Box
    {
        public int Left, Top, Right, Bottom;
        public Box(int left, int top, int right, int bottom) { Left = left; Top = top; Right = right; Bottom = bottom; }
    }

    // Placement maths, kept apart from the window so it can be tested.
    public static class Core
    {
        // Left of the tray, at the taskbar's own height on screen, so it moves exactly when that does.
        public static Box Place(Box taskbar, int trayLeft, int width, int gap)
        {
            int left = trayLeft - gap - width;
            return new Box(left, taskbar.Top, left + width, taskbar.Bottom);
        }

        // "Name: status" on two lines, as tray tooltips have it.
        public static string TipText(string title)
        {
            int at = title.LastIndexOf(": ", StringComparison.Ordinal);
            return at < 0 ? title : title.Substring(0, at) + "\n" + title.Substring(at + 2);
        }

        // One animation step towards the target: fast at first, slower as it arrives.
        public static int Glide(int current, int target)
        {
            int left = target - current;
            if (Math.Abs(left) <= 1) return target;
            int step = (int)Math.Round(left * 0.35);
            return current + (step == 0 ? Math.Sign(left) : step);
        }

        // Windows moves an auto-hiding taskbar's rectangle to its shown place at once, then slides the
        // picture in; on the way out the rectangle leaves step by step. So anything but fully on screen
        // means it is hidden or leaving.
        public static bool TaskbarRaised(Box taskbar, Box screen)
        {
            return taskbar.Bottom <= screen.Bottom + 1;
        }
    }
}
