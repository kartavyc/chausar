$ErrorActionPreference = 'Stop'
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing -TypeDefinition @'
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Forms;

public sealed class AreaPicker : Form {
    [DllImport("user32.dll")]
    static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")]
    static extern IntPtr OpenInputDesktop(uint flags, bool inherit, uint access);
    [DllImport("user32.dll")]
    static extern bool CloseDesktop(IntPtr desktop);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern bool GetUserObjectInformation(IntPtr desktop, int index, StringBuilder name, int length, out int needed);
    [DllImport("dwmapi.dll")]
    static extern int DwmFlush();

    static bool DefaultDesktop() {
        IntPtr desktop = OpenInputDesktop(0, false, 1);
        if (desktop == IntPtr.Zero) return false;
        try {
            var name = new StringBuilder(64);
            int needed;
            return GetUserObjectInformation(desktop, 2, name, 128, out needed) && name.ToString() == "Default";
        } finally { CloseDesktop(desktop); }
    }

    Point? anchor;
    Rectangle region;
    Rectangle monitor;

    AreaPicker(Rectangle bounds) {
        monitor = bounds;
        FormBorderStyle = FormBorderStyle.None;
        StartPosition = FormStartPosition.Manual;
        Bounds = bounds;
        TopMost = true;
        ShowInTaskbar = false;
        BackColor = Color.Black;
        Opacity = 0.32;
        Cursor = Cursors.Cross;
        DoubleBuffered = true;
        Shown += delegate { Activate(); };
        Deactivate += delegate { if (Visible && DialogResult == DialogResult.None) Close(); };
        KeyDown += (s, e) => { if (e.KeyCode == Keys.Escape) Close(); };
        MouseDown += (s, e) => {
            if (e.Button != MouseButtons.Left) { Close(); return; }
            anchor = e.Location;
            Capture = true;
        };
        MouseMove += (s, e) => { if (anchor.HasValue) UpdateRegion(e.Location); };
        MouseUp += (s, e) => {
            if (e.Button != MouseButtons.Left || !anchor.HasValue) return;
            UpdateRegion(e.Location);
            anchor = null;
            if (ContainsFocus && ClientRectangle.Contains(region) && region.Width >= 2 && region.Height >= 2)
                DialogResult = DialogResult.OK;
            else Close();
        };
    }

    // A click in the composer starts on its own display. Let the user move
    // the empty overlay, never a selection, to another monitor before dragging.
    protected override bool ProcessCmdKey(ref Message msg, Keys keyData) {
        if (keyData != Keys.Tab && keyData != (Keys.Shift | Keys.Tab))
            return base.ProcessCmdKey(ref msg, keyData);
        if (anchor.HasValue) return true;
        var screens = Screen.AllScreens;
        int current = Array.FindIndex(screens, screen => screen.Bounds == monitor);
        if (current < 0 || !DefaultDesktop()) { Close(); return true; }
        int step = keyData == Keys.Tab ? 1 : -1;
        monitor = screens[(current + step + screens.Length) % screens.Length].Bounds;
        Bounds = monitor;
        return true;
    }

    void UpdateRegion(Point end) {
        Point start = anchor.Value;
        region = new Rectangle(Math.Min(start.X,end.X), Math.Min(start.Y,end.Y),
            Math.Abs(start.X-end.X), Math.Abs(start.Y-end.Y));
        Invalidate();
    }

    protected override void OnPaint(PaintEventArgs e) {
        e.Graphics.DrawRectangle(Pens.White, region);
    }

    public static void Pick() {
        // Per-monitor DPI awareness keeps mouse, overlay and bitmap in physical pixels.
        if (SetThreadDpiAwarenessContext(new IntPtr(-4)) == IntPtr.Zero || !DefaultDesktop())
            throw new InvalidOperationException();
        using (var form = new AreaPicker(Screen.FromPoint(System.Windows.Forms.Cursor.Position).Bounds))
        using (var timer = new Timer()) {
            timer.Interval = 250;
            var deadline = DateTime.UtcNow.AddSeconds(60);
            timer.Tick += delegate {
                if (DateTime.UtcNow >= deadline || !DefaultDesktop() ||
                    Screen.FromPoint(form.monitor.Location).Bounds != form.monitor) form.Close();
            };
            timer.Start();
            if (form.ShowDialog() != DialogResult.OK) return;
            timer.Stop();
            Rectangle area = form.region;
            area.Offset(form.monitor.Location);
            if (form.Bounds != form.monitor || Screen.FromPoint(area.Location).Bounds != form.monitor ||
                !form.monitor.Contains(area) || area == form.monitor ||
                (long)area.Width * area.Height > 16000000 || DwmFlush() != 0 || !DefaultDesktop())
                throw new InvalidOperationException();
            // The dialog has been hidden. Allocate and copy only the approved rectangle.
            using (var bitmap = new Bitmap(area.Width, area.Height, PixelFormat.Format24bppRgb)) {
                using (var graphics = Graphics.FromImage(bitmap))
                    graphics.CopyFromScreen(area.Location, Point.Empty, area.Size, CopyPixelOperation.SourceCopy);
                if (!DefaultDesktop()) throw new InvalidOperationException();
                using (var output = new BinaryWriter(Console.OpenStandardOutput())) {
                    output.Write(area.X);
                    output.Write(area.Y);
                    output.Write(area.Width);
                    output.Write(area.Height);
                    using (var encoded = new MemoryStream()) {
                        bitmap.Save(encoded, ImageFormat.Png);
                        encoded.WriteTo(output.BaseStream);
                    }
                }
            }
        }
    }
}
'@
[AreaPicker]::Pick()
