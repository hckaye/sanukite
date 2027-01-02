using System.Globalization;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace Sanukite.Desktop;

// The headings and the links of the note, beside it. The heading of the part that is on the screen
// is marked and stays in sight.
public sealed partial class Workspace
{
    private readonly ExplorerRows outlineRows = [];
    private Heading[] outlined = [];
    // The heading that was chosen. It stays marked until the page moves on, also at the end of a
    // note, where it cannot come to the top.
    private (int Index, double Offset)? chosenHeading;
    private const int MostHeadings = 2000;

    private void ConfigureOutline()
    {
        Outline.ItemsSource = outlineRows;
        Outline.ContainerContentChanging += (_, e) =>
        {
            if (!e.InRecycleQueue && e.Item is Row heading && e.ItemContainer.ContentTemplateRoot is TextBlock row) HintRow(row, heading.Title);
        };
        // The links below have room however many headings there are.
        Inspector.SizeChanged += (_, _) => Outline.MaxHeight = Math.Max(96, Inspector.ActualHeight * 0.45);
    }

    private void ShowOutline(Heading[] headings)
    {
        bool same = outlined.Length == headings.Length &&
            outlined.Zip(headings).All(pair => pair.First.Plain == pair.Second.Plain && pair.First.Level == pair.Second.Level);
        outlined = headings;
        if (!same)
        {
            chosenHeading = null;
            Row[] rows = [.. headings.Take(MostHeadings).Select((heading, index) => new Row(index.ToString(CultureInfo.InvariantCulture),
                Short(heading.Plain.Length > 0 ? heading.Plain : heading.Title), "", heading.Level - 1))];
            if (Math.Abs(rows.Length - outlineRows.Count) > 64) outlineRows.ResetTo(rows);
            for (int i = 0; i < rows.Length; ++i)
            {
                if (i == outlineRows.Count) outlineRows.Add(rows[i]);
                else if (outlineRows[i] != rows[i]) outlineRows[i] = rows[i];
            }
            while (outlineRows.Count > rows.Length) outlineRows.RemoveAt(outlineRows.Count - 1);
        }
        OutlineEmpty.Visibility = Visible(headings.Length == 0);
        MarkHeading();
    }

    // Opens the panel and takes the keyboard to the headings. From there the same key closes it.
    private void GoToOutline()
    {
        bool open = Inspector is { Visibility: Visibility.Visible }, here = open && HasFocus(Inspector);
        if (!open || here) ToggleRight();
        if (here || Inspector is not { Visibility: Visibility.Visible }) return;
        Inspector.UpdateLayout();
        if (Outline.SelectedItem is { } heading && Outline.ContainerFromItem(heading) is ListViewItem row) row.Focus(FocusState.Keyboard);
        else Outline.Focus(FocusState.Keyboard);
    }

    private static string Short(string title) => title.Length <= 300 ? title : title[..(char.IsHighSurrogate(title[299]) ? 299 : 300)] + "…";

    // The targets that stand in the list, and all that were asked about.
    private string[]? listedTargets, askedTargets;
    private void ShowLinks(Link[] links)
    {
        string[] targets = [.. links.Select(l => l.Target).Distinct()];
        if (listedTargets == null || !listedTargets.SequenceEqual(targets.Take(100)))
        {
            listedTargets = [.. targets.Take(100)];
            Links.Children.Clear();
            foreach (var target in listedTargets) LinkButton(Links, PlainPath(target), () => Follow(target));
            if (listedTargets.Length == 0) Links.Children.Add(EmptyHint(Tr("The links of this note appear here. Type [[ to make one.")));
        }
        if (askedTargets != null && askedTargets.SequenceEqual(targets)) return;
        askedTargets = targets;
        Guard(CheckLinks);
    }

    private void ChooseHeading(object sender, ItemClickEventArgs e)
    {
        if (composing || parsedAt != serial || !int.TryParse(((Row)e.ClickedItem).Path, out int index) || index >= outlined.Length) return;
        int start = outlined[index].Start;
        if (Here.Caret != start) RememberBack();
        BackButton.IsEnabled = back.Count > 0;
        Jump(start);
        chosenHeading = (index, double.NaN);
        MarkHeading();
    }

    // The last heading that begins here or before, or -1.
    private static int HeadingAt(Heading[] headings, int at)
    {
        int left = 0, right = headings.Length;
        while (left < right)
        {
            int middle = left + (right - left) / 2;
            if (headings[middle].Start <= at) left = middle + 1;
            else right = middle;
        }
        return left - 1;
    }

    private int ShownHeading()
    {
        bool reading = prefs.Mode == "read";
        if (PageView(reading) is not { } view) return -1;
        if (chosenHeading is { } chosen)
        {
            // The page is still on its way there.
            if (holds[reading ? 1 : 0] != null)
            {
                chosenHeading = (chosen.Index, view.VerticalOffset);
                return chosen.Index;
            }
            if (Math.Abs(view.VerticalOffset - chosen.Offset) < 2) return chosen.Index;
            chosenHeading = null;
        }
        // At the top of the note it is the first one that can be seen, also where a short note shows them all.
        if (view.VerticalOffset < 1 && outlined.Length > 0 && LineOn(reading, view, outlined[0].Start) is { } first)
            return first.Below < view.ViewportHeight ? 0 : -1;
        // A jump puts a heading a little below the top.
        double y = view.VerticalOffset + view.ViewportHeight * 0.16;
        if (!reading) return HeadingAt(outlined, Editor.TextDocument.GetRangeFromPoint(new(0, y), PointOptions.ClientCoordinates).StartPosition);
        return previewMarks.Count > 0 && previewNote == current?.Path && Preview.GetPositionFromPoint(new(0, y)) is { } place
            ? HeadingAt(outlined, SourceOf(place)) : -1;
    }

    private int markedHeading = -1;
    private void MarkHeading()
    {
        if (closed || !ready || Inspector is not { Visibility: Visibility.Visible } || sheetVisible || parsedAt != serial) return;
        int index = -1;
        try { index = ShownHeading(); }
        catch (System.Runtime.InteropServices.COMException) { }
        if (index >= outlineRows.Count) index = -1;
        if (Outline.SelectedIndex != index) Outline.SelectedIndex = index;
        if (index >= 0 && index != markedHeading) Outline.ScrollIntoView(outlineRows[index]);
        markedHeading = index;
    }
    private bool marksHeading;
    // While the page scrolls, once for all that the page still has to do.
    private void MarkHeadingSoon()
    {
        if (marksHeading) return;
        marksHeading = true;
        DispatcherQueue.TryEnqueue(DispatcherQueuePriority.Low, () =>
        {
            marksHeading = false;
            MarkHeading();
        });
    }
}
