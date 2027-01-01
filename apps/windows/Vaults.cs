using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;

namespace Sanukite.Desktop;

// The list of vaults behind the name at the top of the sidebar.
public sealed partial class Workspace
{
    private void VaultMenu(object sender, RoutedEventArgs e) => ShowVaults();
    private void ChooseVault()
    {
        if (Rail.Visibility != Visibility.Visible) ToggleLeft();
        ShowVaults();
    }

    private Flyout ShowVaults()
    {
        var list = new StackPanel { Width = 330, Spacing = 2 };
        var flyout = new Flyout { Content = list, Placement = FlyoutPlacementMode.BottomEdgeAlignedLeft };
        Button Command(string title, Func<Task> action)
        {
            var button = new Button { Content = title, Style = (Style)Shell.Resources["Tool"],
                HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Left };
            button.Click += (_, _) => { flyout.Hide(); Guard(action); };
            return button;
        }
        var open = Command(Tr("Open folder…"), OpenVault);
        foreach (var known in prefs.Vaults.Where(v => !v.Hidden || v == session).ToArray())
            list.Children.Add(VaultLine(known, flyout, list, open));
        list.Children.Add(new Border { Height = 1, Background = Themed("RuleBrush"), Margin = new(0, 6, 0, 6) });
        list.Children.Add(open);
        list.Children.Add(Command(Tr("New vault…"), NewVault));
        flyout.ShowAt(VaultButton);
        return flyout;
    }

    // Its name with the place below, a mark on the open one, and a button that takes it off the list.
    private Grid VaultLine(VaultSession known, Flyout flyout, StackPanel list, Button next)
    {
        bool shown = known == session;
        string name = new Vault(known.Root).Name;
        var place = new TextBlock { Text = Path.GetDirectoryName(known.Root) ?? known.Root, FontSize = 12, Opacity = .75,
            TextTrimming = TextTrimming.CharacterEllipsis };
        var words = new StackPanel();
        words.Children.Add(new TextBlock { Text = name, TextTrimming = TextTrimming.CharacterEllipsis,
            FontWeight = shown ? FontWeights.SemiBold : FontWeights.Normal });
        words.Children.Add(place);
        var row = new Grid { ColumnSpacing = 10 };
        row.ColumnDefinitions.Add(new() { Width = GridLength.Auto });
        row.ColumnDefinitions.Add(new());
        row.Children.Add(new FontIcon { Glyph = "\uE73E", FontSize = 14, Opacity = shown ? 1 : 0 });
        Grid.SetColumn(words, 1);
        row.Children.Add(words);
        var choose = ToolButton(row, known.Root, () =>
        {
            flyout.Hide();
            return shown ? Task.CompletedTask : Navigate(() => Switch(known.Root));
        });
        AutomationProperties.SetName(choose, shown ? Tr("{0}, open now", name) : name);
        choose.HorizontalAlignment = HorizontalAlignment.Stretch;
        choose.HorizontalContentAlignment = HorizontalAlignment.Stretch;
        var line = new Grid();
        line.ColumnDefinitions.Add(new());
        line.ColumnDefinitions.Add(new() { Width = GridLength.Auto });
        line.Children.Add(choose);
        if (!shown)
        {
            var remove = ToolButton(new FontIcon { Glyph = "\uE711", FontSize = 11 }, Tr("Remove {0} from the list", name), () =>
            {
                // Its settings and its connection stay for the day the folder is opened again.
                known.Hidden = true;
                if (!IsSmoke) prefs.Persist();
                next.Focus(FocusState.Programmatic);
                list.Children.Remove(line);
                return Task.CompletedTask;
            });
            ToolTipService.SetToolTip(remove, Tr("Remove from this list. The files stay."));
            Grid.SetColumn(remove, 1);
            line.Children.Add(remove);
        }
        // A disk that is asleep or gone can take long to answer.
        Guard(async () =>
        {
            if (await Task.Run(() => Directory.Exists(known.Root))) return;
            // It can be tried again. A button that is turned off would also give the keyboard to the
            // next one, which takes the vault off the list.
            place.Text = Tr("Not found: {0}", place.Text);
            AutomationProperties.SetName(choose, $"{AutomationProperties.GetName(choose)}  {place.Text}");
        });
        return line;
    }

    private async Task NewVault()
    {
        string place = (vault.IsOfflineFolder ? null : Path.GetDirectoryName(vault.Root)) ??
            Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
        string? made = null;
        var name = new TextBox { Header = Tr("Name"), IsSpellCheckEnabled = false };
        var shown = new TextBlock { Text = place, TextTrimming = TextTrimming.CharacterEllipsis };
        var folder = new Button { Content = shown, HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Left };
        var problem = Label("");
        problem.Foreground = Themed("WarningBrush");
        problem.Visibility = Visibility.Collapsed;
        AutomationProperties.SetLiveSetting(problem, AutomationLiveSetting.Polite);
        void Show()
        {
            shown.Text = place;
            AutomationProperties.SetName(folder, Tr("Location") + "  " + place);
            ToolTipService.SetToolTip(folder, place);
        }
        Show();
        folder.Click += (_, _) => Guard(async () =>
        {
            if (await PickFolder() is not { } chosen) return;
            place = chosen;
            Show();
        });
        await Ask(Tr("New vault"), Column(name, Subheading(Tr("Location")), folder, problem), Tr("Create"), init: dialog =>
        {
            dialog.DefaultButton = ContentDialogButton.Primary;
            dialog.IsPrimaryButtonEnabled = false;
            dialog.Opened += (_, _) => name.Focus(FocusState.Keyboard);
            name.TextChanged += (_, _) =>
            {
                string wanted = name.Text.Trim();
                dialog.IsPrimaryButtonEnabled = IsValidName(wanted);
                problem.Text = wanted.Length == 0 || IsValidName(wanted) ? "" : Tr("Invalid folder name");
                problem.Visibility = Visible(problem.Text.Length > 0);
            };
            dialog.PrimaryButtonClick += async (_, args) =>
            {
                var deferral = args.GetDeferral();
                try
                {
                    string path = Path.Combine(place, name.Text.Trim());
                    await Task.Run(() =>
                    {
                        if (Path.Exists(path)) throw new IOException(Tr("{0} already exists. Open it as a folder instead.", path));
                        Directory.CreateDirectory(path);
                    });
                    made = path;
                }
                catch (Exception error)
                {
                    problem.Text = error.Message;
                    problem.Visibility = Visibility.Visible;
                    args.Cancel = true;
                }
                finally { deferral.Complete(); }
            };
        });
        if (made != null) await Navigate(() => Switch(made));
    }

    private void OpenFolderClick(object sender, RoutedEventArgs e) => Guard(OpenVault);

    private bool listed;
    // What stands in the place of the list while it has nothing to show, and the first steps of a
    // vault without notes.
    private void ShowEmpty(string? reason, bool start = false)
    {
        EmptyList.Visibility = Visible(reason != null);
        FirstSteps.Visibility = Visible(start);
        EmptyText.Text = reason ?? "";
    }
    private TextBlock EmptyHint(string text) => new()
    {
        Text = text, FontSize = 12, TextWrapping = TextWrapping.Wrap, Foreground = Themed("MutedBrush"), Margin = new(8, 6, 8, 6),
        TextAlignment = TextAlignment.Center
    };
}
