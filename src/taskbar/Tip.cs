using System;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Threading;

namespace TaskbarStrip
{
    // A tooltip that looks and sits like the tray's: a small rounded box centred above the taskbar. It
    // runs its own timer, because WPF's tooltips skip hovers in a window that lives inside the taskbar.
    class Tip
    {
        const double Gap = 12; // between the taskbar and the box

        readonly FrameworkElement target;
        readonly TextBlock text = new TextBlock
        {
            FontFamily = new FontFamily("Segoe UI Variable Text, Segoe UI"), FontSize = 12, LineHeight = 16
        };
        readonly Border box;
        readonly Popup popup;
        readonly DispatcherTimer delay = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(400) };

        public Tip(FrameworkElement target)
        {
            this.target = target;
            box = new Border { Child = text, Padding = new Thickness(9, 7, 9, 8), CornerRadius = new CornerRadius(4), BorderThickness = new Thickness(1) };
            popup = new Popup
            {
                Child = box, PlacementTarget = target, AllowsTransparency = true, IsHitTestVisible = false,
                Placement = PlacementMode.Custom, CustomPopupPlacementCallback = Place
            };
            delay.Tick += (s, e) => Open();
            target.MouseEnter += (s, e) => delay.Start();
            target.MouseLeave += (s, e) => Hide();
            target.MouseDown += (s, e) => Hide();
            target.Unloaded += (s, e) => Hide();
        }

        public void Set(string title, bool light)
        {
            text.Text = Core.TipText(title);
            text.Foreground = Paint(light ? "#1A1A1A" : "#FFFFFF");
            box.Background = Paint(light ? "#F9F9F9" : "#2C2C2C");
            box.BorderBrush = Paint(light ? "#E0E0E0" : "#454545");
        }

        public void Hide()
        {
            delay.Stop();
            popup.IsOpen = false;
        }

        void Open()
        {
            delay.Stop();
            popup.IsOpen = true;
            if (SystemParameters.ClientAreaAnimation)
                box.BeginAnimation(UIElement.OpacityProperty, new DoubleAnimation(0, 1, TimeSpan.FromMilliseconds(120)));
        }

        // Sizes arrive in device pixels. WPF keeps the result on the screen.
        CustomPopupPlacement[] Place(Size popupSize, Size targetSize, Point offset)
        {
            var source = PresentationSource.FromVisual(target);
            double scale = source == null ? 1 : source.CompositionTarget.TransformToDevice.M22;
            // The window is as tall as the taskbar, so the target's top within it is its distance below the taskbar's top edge.
            double below = source == null ? 0 : target.TranslatePoint(new Point(), (UIElement)source.RootVisual).Y;
            var at = new Point((targetSize.Width - popupSize.Width) / 2, -popupSize.Height - (below + Gap) * scale);
            return new[] { new CustomPopupPlacement(at, PopupPrimaryAxis.Horizontal) };
        }

        static Brush Paint(string colour)
        {
            return new SolidColorBrush((Color)ColorConverter.ConvertFromString(colour));
        }
    }
}
