using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace Sanukite.Desktop;

public sealed partial class Workspace
{
    private async Task EditProperties()
    {
        if (!CanEdit || current == null) return;
        var owner = vault;
        var path = current.Path;
        var tick = serial;
        var before = Snapshot();
        // A new note can get its name meanwhile.
        bool Valid() => !closed && owner == vault && current?.Path == Settled(path) && tick == serial && CanEdit;
        void Lost() => Message(Tr("The note changed. Reopen its properties."), InfoBarSeverity.Warning);
        var properties = await owner.Call<NoteProperty[]>("properties", new() { ["text"] = before });
        if (!Valid()) return;
        NoteProperty? property = null;
        if (properties.Length != 0)
        {
            var rows = properties.Select(item =>
            {
                var v = item.Value.ReplaceLineEndings(", ");
                return item.Name + "     " + (v.Length > 80 ? v[..80] + "…" : v);
            }).ToArray();
            var add = Tr("Add property");
            var picked = await Pick(Tr("Properties"), [..rows, add]);
            if (picked == null) return;
            if (!Valid()) { Lost(); return; }
            if (picked != add)
            {
                property = properties[Array.IndexOf(rows, picked)];
                if (!property.Editable) { Message(Tr("Edit this property in source mode.")); return; }
            }
        }

        string[] kinds = ["text", "list", "number", "checkbox", "date", "datetime"];
        var name = new TextBox { Header = Tr("Property name"), Text = property?.Name ?? "", MaxLength = 256 };
        var type = new ComboBox
        {
            Header = Tr("Type"), HorizontalAlignment = HorizontalAlignment.Stretch,
            ItemsSource = new[] { Tr("Text"), Tr("List"), Tr("Number"), Tr("Checkbox"), Tr("Date"), Tr("Date and time") },
            SelectedIndex = Math.Max(0, Array.IndexOf(kinds, property?.Kind ?? "text"))
        };
        var value = new TextBox { Header = Tr("Value"), MaxHeight = 180, IsSpellCheckEnabled = false,
            TextWrapping = TextWrapping.Wrap, AcceptsReturn = true, Text = property?.Value ?? "" };
        var toggle = new CheckBox { Content = Tr("Value"), IsChecked = property?.Value == "true" };
        var error = Label("");
        error.Visibility = Visibility.Collapsed;
        AutomationProperties.SetLiveSetting(error, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);
        string Kind() => kinds[Math.Max(0, type.SelectedIndex)];
        void UpdateValue()
        {
            var kind = Kind();
            toggle.Visibility = Visible(kind == "checkbox");
            value.Visibility = Visible(kind != "checkbox");
            value.AcceptsReturn = kind is "text" or "list";
            value.Header = kind == "list" ? Tr("Values (one per line)") : Tr("Value");
            value.PlaceholderText = kind switch { "date" => "2026-01-31", "datetime" => "2026-01-31T09:00", _ => "" };
        }
        type.SelectionChanged += (_, _) => UpdateValue();
        UpdateValue();
        string? after = null;
        var choice = await Ask(property == null ? Tr("Add property") : Tr("Edit property"),
            Column(name, type, value, toggle, error), Tr("Save"), property == null ? "" : Tr("Delete"),
            init: dialog =>
            {
                void Validate() => dialog.IsPrimaryButtonEnabled = !string.IsNullOrWhiteSpace(name.Text);
                name.TextChanged += (_, _) => Validate();
                Validate();
                dialog.Opened += (_, _) => (property == null ? (Control)name : Kind() == "checkbox" ? toggle : value).Focus(FocusState.Keyboard);
                dialog.PrimaryButtonClick += async (_, args) =>
                {
                    var deferral = args.GetDeferral();
                    try
                    {
                        var raw = Kind() == "checkbox" ? (toggle.IsChecked == true ? "true" : "false") : value.Text.ReplaceLineEndings("\n");
                        after = await PropertyChange(owner, before, name.Text, Kind(), raw, property?.Name);
                    }
                    catch (Exception e)
                    {
                        error.Text = e.Message;
                        error.Visibility = Visibility.Visible;
                        args.Cancel = true;
                    }
                    finally { deferral.Complete(); }
                };
            });
        if (choice == ContentDialogResult.None) return;
        if (!Valid()) { Lost(); return; }
        if (choice == ContentDialogResult.Secondary && property != null)
        {
            if (!await Confirm(Tr("Delete property?"), Label(property.Name), Tr("Delete"))) return;
            if (!Valid()) { Lost(); return; }
            after = await PropertyChange(owner, before, property.Name, property.Kind, property.Value, property.Name, remove: true);
        }
        if (after == null) return;
        if (Valid()) ApplyPropertyChange(before, after);
        else Lost();
    }

    private static async Task<string> PropertyChange(Vault owner, string before, string name, string kind, string value,
        string? original, bool remove = false)
    {
        var result = await owner.Call<JsonElement>("setProperty", new JsonObject
        {
            ["text"] = before, ["name"] = name, ["kind"] = kind, ["value"] = value,
            ["originalName"] = original, ["remove"] = remove
        });
        return result.GetProperty("text").GetString()!;
    }

    private void ApplyPropertyChange(string before, string after)
    {
        if (!CanEdit || before == after || Snapshot() != before) return;
        var (start, end, next) = ChangedRange(before, after);
        var doc = Editor.TextDocument;
        long tick = serial;
        int Shift(int n) => Math.Clamp(n < start ? n : n >= end ? n + next - end : next, 0, after.Length);
        var a = Shift(doc.Selection.StartPosition);
        var b = Shift(doc.Selection.EndPosition);
        doc.GetRange(start, end).SetText(TextSetOptions.None, after[start..next]);
        doc.Selection.SetRange(a, b);
        // The reading view hides the text control, which may then not tell that it changed.
        if (tick == serial) Edited();
    }
}
