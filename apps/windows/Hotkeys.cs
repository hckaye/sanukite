using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.System;

namespace Sanukite.Desktop;

internal readonly record struct KeyChord(VirtualKey Key, VirtualKeyModifiers Modifiers)
{
    [System.Runtime.InteropServices.DllImport("user32.dll", ExactSpelling = true)]
    private static extern uint MapVirtualKeyW(uint code, uint type);
    // The key that writes ";" also writes "+" on a Japanese keyboard, where the plus needs Shift.
    public static readonly VirtualKey Semicolon = (VirtualKey)(MapVirtualKeyW(187, 2) == ';' ? 187 : 186);
    public static KeyChord Plus => new((VirtualKey)187, Semicolon == (VirtualKey)187
        ? VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift : VirtualKeyModifiers.Control);

    // What a key writes without Shift, which depends on the keyboard: 192 is "@" on a Japanese one. A
    // key that waits for a letter, as an accent does, has the highest bit as well.
    internal static string Sign(uint written, char usual)
    {
        char sign = (written & 0xFFFF) == 0 ? usual : (char)written;
        return sign == '-' ? "−" : sign.ToString();
    }

    public string Display()
    {
        if (Key == VirtualKey.None) return "";
        if (this == Plus) return "Ctrl++";
        string text = Key switch
        {
            VirtualKey.Left => "←", VirtualKey.Right => "→", VirtualKey.Up => "↑", VirtualKey.Down => "↓",
            VirtualKey.PageUp => "Page Up", VirtualKey.PageDown => "Page Down",
            >= VirtualKey.Number0 and <= VirtualKey.Number9 => ((int)Key - (int)VirtualKey.Number0).ToString(),
            >= (VirtualKey)186 and <= (VirtualKey)192 => Sign(MapVirtualKeyW((uint)Key, 2), ";=,-./`"[(int)Key - 186]),
            _ => Key.ToString()
        };
        return (Modifiers.HasFlag(VirtualKeyModifiers.Control) ? "Ctrl+" : "") +
            (Modifiers.HasFlag(VirtualKeyModifiers.Menu) ? "Alt+" : "") +
            (Modifiers.HasFlag(VirtualKeyModifiers.Shift) ? "Shift+" : "") + text;
    }

    public bool CanAssign()
    {
        if (this == default) return true;
        const VirtualKeyModifiers ctrl = VirtualKeyModifiers.Control, alt = VirtualKeyModifiers.Menu;
        if ((Modifiers & ~(ctrl | alt | VirtualKeyModifiers.Shift)) != 0) return false;
        if (Key is >= VirtualKey.F1 and <= VirtualKey.F24)
            return !(Key == VirtualKey.F4 && (Modifiers & alt) != 0);
        if ((Modifiers & (ctrl | alt)) == 0) return false;
        if (Modifiers == ctrl && Key is VirtualKey.C or VirtualKey.X or VirtualKey.V or VirtualKey.Z or
            VirtualKey.Y or VirtualKey.A or >= VirtualKey.Number1 and <= VirtualKey.Number9) return false;
        if (Key == VirtualKey.Tab && (Modifiers & alt) != 0) return false;
        return Key is >= VirtualKey.A and <= VirtualKey.Z or >= VirtualKey.Number0 and <= VirtualKey.Number9 or
            VirtualKey.Left or VirtualKey.Right or VirtualKey.Up or VirtualKey.Down or VirtualKey.PageUp or
            VirtualKey.PageDown or VirtualKey.Tab or VirtualKey.Home or VirtualKey.End or
            (VirtualKey)186 or (VirtualKey)187 or (VirtualKey)188 or (VirtualKey)189 or (VirtualKey)191 or (VirtualKey)192;
    }
}

public sealed partial class Workspace
{
    private readonly Dictionary<KeyChord, ActionItem> shortcuts = [];
    private static KeyChord PressedKey(VirtualKey key) => new(key,
        (IsKeyDown(VirtualKey.Control) ? VirtualKeyModifiers.Control : 0)
        | (IsKeyDown(VirtualKey.Menu) ? VirtualKeyModifiers.Menu : 0)
        | (IsKeyDown(VirtualKey.Shift) ? VirtualKeyModifiers.Shift : 0));

    private sealed class ShortcutEditor(ActionItem[] commands, Preferences settings, TextBlock error)
    {
        public readonly Dictionary<string,KeyChord> Changes = new(settings.KeyBindings);
        private KeyChord Chord(ActionItem command) => Changes.GetValueOrDefault(command.Id, command.Default);
        public bool Customized(ActionItem command) => Changes.ContainsKey(command.Id);
        public Action? Changed { get; set; }
        private Button? recording;
        private Action? stop;
        public void Reset(ActionItem command, Button button) => Set(command, button, command.Default);

        public void Set(ActionItem command, Button button, KeyChord value)
        {
            stop?.Invoke();
            var conflict = value == default ? null : commands.FirstOrDefault(c => c.Id != command.Id && Chord(c) == value);
            if (!value.CanAssign() || conflict != null)
            {
                error.Text = conflict != null ? Tr("Already assigned to “{0}”", conflict.Title) : Tr("Choose a different shortcut.");
                error.Visibility = Visibility.Visible;
                if (error.IsLoaded) Announce(error, error.Text, urgent: true);
                return;
            }
            if (value == command.Default) Changes.Remove(command.Id);
            else Changes[command.Id] = value;
            error.Visibility = Visibility.Collapsed;
            button.Content = Caption(command);
            Changed?.Invoke();
        }

        private string Caption(ActionItem command) => Chord(command) == default ? Tr("Not assigned") : Chord(command).Display();

        public Button EditorFor(ActionItem command)
        {
            var button = new Button { Content = Caption(command), MinWidth = 100 };
            ToolTipService.SetToolTip(button, Tr("Press a shortcut, or Backspace to clear"));
            button.Click += (_, _) =>
            {
                bool pending = recording == button;
                stop?.Invoke();
                if (pending) return;
                error.Visibility = Visibility.Collapsed;
                recording = button;
                button.Content = Tr("Press a shortcut");
                button.Focus(FocusState.Keyboard);
                stop = () => { button.Content = Caption(command); recording = null; stop = null; };
            };
            button.LostFocus += (_, _) => { if (recording == button) stop?.Invoke(); };
            button.PreviewKeyDown += (_, e) =>
            {
                if (recording != button) return;
                e.Handled = true;
                if (e.Key is VirtualKey.Control or VirtualKey.Menu or VirtualKey.Shift or
                    VirtualKey.LeftControl or VirtualKey.RightControl or VirtualKey.LeftMenu or VirtualKey.RightMenu or
                    VirtualKey.LeftShift or VirtualKey.RightShift) return;
                if (e.Key == VirtualKey.Escape) { stop?.Invoke(); return; }
                Set(command, button, e.Key is VirtualKey.Back or VirtualKey.Delete ? default : PressedKey(e.Key));
            };
            return button;
        }
    }
}
