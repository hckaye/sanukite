using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;

namespace Sanukite.Desktop;

// The open note is no longer where it was, because another program deleted it or gave it another name.
public sealed partial class Workspace
{
    // A file can be gone for a moment, as while another program writes it anew.
    private const int MomentAway = 2000;
    // The note that is looked for now. Whoever finds it gone meanwhile waits for the same answer.
    private (Note? Note, Task Search) vanishing = (null, Task.CompletedTask);
    private async Task LookForNote(Vault owner, Note note)
    {
        if (!ReferenceEquals(vanishing.Note, note)) vanishing = (note, FindNote(owner, note));
        try { await vanishing.Search; }
        finally { if (ReferenceEquals(vanishing.Note, note)) vanishing.Note = null; }
    }

    private async Task FindNote(Vault owner, Note note)
    {
        bool Stale() => closed || closing || owner != vault || !ReferenceEquals(current, note);
        await Task.Delay(MomentAway);
        if (Stale()) return;
        string? to = (await owner.Call<System.Text.Json.JsonElement>("moved", new()
            { ["path"] = note.Path, ["version"] = note.Version, ["text"] = note.Text })).GetString();
        // It is there again. It may have another text now.
        if (to == note.Path)
        {
            if (dirty) Schedule(autosave, 1);
            ScheduleCheck();
            return;
        }
        // A file that is no note any more is as good as gone.
        if (to?.EndsWith(".md", StringComparison.OrdinalIgnoreCase) == false) to = null;
        // The note beside it takes the place of one that is gone.
        var beside = to == null && !dirty ? await Neighbour(note.Path) : null;
        if (Stale()) return;
        if (composing || navigating || dialogOpen) { ScheduleCheck(); return; }
        if (to != null) await FollowNote(owner, note, to);
        else if (dirty)
        {
            waitingExternal = "";
            State.Text = Tr("Needs attention");
            Tell(Tr("“{0}” was deleted.", NoteTitle(note.Path)), "", InfoBarSeverity.Warning);
            SaveAgainSoon();
        }
        else if (beside != null) LeaveLost(note, beside);
        else ScheduleCheck();
    }

    // Goes on with the note under its new name. The text, its caret, the page and the keyboard stay.
    private async Task FollowNote(Vault owner, Note note, string to)
    {
        RemapPaths(note.Path, to);
        current = note with { Path = to };
        session.Active = to;
        UpdateTitle();
        RefreshTree();
        Guard(UpdateBacklinks);
        if (!IsSmoke) prefs.Persist();
        TellPlace(note.Path, to);
        // What a try at the old place left as a draft goes once the text is saved.
        if (refused?.Path == note.Path) stray = refused;
        if (dirty) await SaveOrTell(finished: false);
        await FollowFolder(owner, note.Path, to);
    }
    private void TellPlace(string from, string to)
    {
        string was = NoteTitle(from), now = NoteTitle(to);
        // It can have its name still, in another folder.
        if (was == now) (was, now) = (PlainPath(from), PlainPath(to));
        Message(Tr("“{0}” is now “{1}”.", was, now), awaits: true);
    }

    // What the notes of the tabs said when they left the screen. By this the core finds one that
    // another program moved.
    private readonly List<Note> seen = [];
    private void KeepSeen(Note note)
    {
        seen.RemoveAll(one => one.Path == note.Path || !session.Tabs.Contains(one.Path));
        if (!session.Tabs.Contains(note.Path)) return;
        seen.Add(note);
        while (seen.Sum(one => (long)one.Text.Length) > MostPast) seen.RemoveAt(0);
    }

    // Waits for work that may hold a path. False when the vault is closed by then.
    private async Task<bool> Quiet(Vault owner)
    {
        while (!closed && !closing && owner == vault && (composing || navigating || dialogOpen)) await Task.Delay(100);
        return !closed && !closing && owner == vault;
    }
    // The tabs behind the open note. The page that is open has its own check.
    private string[] OtherTabs => [.. session.Tabs.Where(tab => tab != current?.Path && tab != sheet?.Path)];

    // Files came or went, or a tab was pressed whose file is away. The answer tells for each such tab
    // where its file is now: at its place again, where another program put it, or nowhere.
    private (Vault? Owner, Task<Dictionary<string, string?>> Search) tabSearch = (null, Task.FromResult(new Dictionary<string, string?>()));
    private Task<Dictionary<string, string?>> LookForTabs()
    {
        if (tabSearch.Owner != vault || tabSearch.Search.IsCompleted) tabSearch = (vault, FindTabs(vault));
        return tabSearch.Search;
    }
    private bool tabsWait;
    private async Task CheckTabs()
    {
        // What a search under way began without is looked for after it.
        if (!tabSearch.Search.IsCompleted)
        {
            if (tabsWait) return;
            tabsWait = true;
            try { await tabSearch.Search; }
            finally { tabsWait = false; }
        }
        await LookForTabs();
    }
    private async Task<Dictionary<string, string?>> FindTabs(Vault owner)
    {
        var found = new Dictionary<string, string?>();
        string[] away = await owner.Lacking(OtherTabs);
        if (away.Length == 0) return found;
        await Task.Delay(MomentAway);
        foreach (string tab in away)
        {
            // It went along with its folder.
            if (found.ContainsKey(tab)) continue;
            string? to = await owner.Lacks(tab) ? await owner.Moved(tab, seen.Find(note => note.Path == tab)) : tab;
            if (!await Quiet(owner)) break;
            found[tab] = to;
            if (to == null || to == tab || !OtherTabs.Contains(tab)) continue;
            FollowTabs([(tab, to)]);
            await FollowFolder(owner, tab, to, found);
        }
        return found;
    }
    private void FollowTabs((string From, string To)[] moves)
    {
        if (moves.Length == 0) return;
        foreach (var (from, to) in moves) RemapPaths(from, to);
        UpdateTitle();
        RefreshTree();
        if (!IsSmoke) prefs.Persist();
    }
    // Where a tab is now that was pressed while its file was away.
    private async Task<string?> LookForTab(string path)
    {
        // A search that began before does not know it.
        for (int i = 0; i < 2 && session.Tabs.Contains(path); ++i)
            if ((await LookForTabs()).TryGetValue(path, out var now)) return now;
        return null;
    }
    private void DropLost(string path)
    {
        Message(Tr("“{0}” was deleted.", NoteTitle(path)));
        RemoveTab(path);
        UpdateTitle();
        Guard(Refresh);
    }

    // A note that went from one folder to another was seldom alone. The tabs below the first go on
    // below the second where their files are there.
    private async Task FollowFolder(Vault owner, string from, string to, Dictionary<string, string?>? found = null)
    {
        if (MovedFolder(from, to) is not var (old, now)) return;
        var moves = OtherTabs.Where(tab => old == "" || tab.StartsWith(old + "/", StringComparison.Ordinal))
            .Select(tab => (From: tab, To: JoinPath(now, old == "" ? tab : tab[(old.Length + 1)..]))).ToArray();
        var gone = await owner.Lacking([.. moves.Select(move => move.From)]);
        var absent = await owner.Lacking([.. moves.Select(move => move.To)]);
        if (gone.Length == 0 || !await Quiet(owner)) return;
        moves = [.. moves.Where(move => gone.Contains(move.From) && !absent.Contains(move.To) && OtherTabs.Contains(move.From))];
        foreach (var move in moves) if (found != null) found[move.From] = move.To;
        FollowTabs(moves);
    }
    // The two folders, without what both paths end with. Null for a note that got another name.
    private static (string From, string To)? MovedFolder(string from, string to)
    {
        string[] before = from.Split('/'), after = to.Split('/');
        int same = 0;
        while (same < before.Length && same < after.Length && before[^(same + 1)] == after[^(same + 1)]) ++same;
        return same == 0 ? null : (string.Join('/', before[..^same]), string.Join('/', after[..^same]));
    }

    // The note that was open last is gone at the start, and the one beside it is on the screen.
    private async Task LookForLast(Vault owner, string gone)
    {
        var beside = current;
        string? to = await owner.Moved(gone, null);
        var note = to == null || to == beside?.Path ? null : await owner.Read(to);
        if (!await Quiet(owner)) return;
        if (to == null)
        {
            RemoveTab(gone);
            Message(Tr("“{0}” was deleted.", NoteTitle(gone)), awaits: true);
        }
        else
        {
            RemapPaths(gone, to);
            // Whoever began to write in the other one stays there.
            if (note != null && ReferenceEquals(current, beside) && !dirty) LoadNote(note);
            TellPlace(gone, to);
        }
        UpdateTitle();
        if (!IsSmoke) prefs.Persist();
        if (to != null) await FollowFolder(owner, gone, to);
    }

    // The note beside it opens, but what someone goes on writing belongs to the one that is gone, so
    // the keyboard rests until they choose a place for it.
    private void LeaveLost(Note note, Note beside)
    {
        var place = Here;
        int tab = session.Tabs.IndexOf(note.Path);
        bool pinned = session.Pinned.Contains(note.Path), writing = HasFocus(Editor);
        RemoveTab(note.Path);
        session.Positions.Remove(note.Path);
        SetEntries(entries.Where(path => path != note.Path));
        LoadNote(beside, reveal: false);
        if (writing || HasFocus(Editor)) RestKeys();
        RefreshTree();
        OfferUndo(Tr("“{0}” was deleted.", NoteTitle(note.Path)), async () =>
        {
            var saved = await BringBack(note);
            RememberBack();
            RevealFolder(ParentPath(saved.Path), refresh: false);
            Unclose(saved.Path);
            if (tab >= 0 && !session.Tabs.Contains(saved.Path)) session.Tabs.Insert(Math.Min(tab, session.Tabs.Count), saved.Path);
            if (pinned) session.Pinned.Add(saved.Path);
            LoadNote(saved, place);
            ListNote(saved.Path);
            ScheduleSync();
            if (!IsSmoke) prefs.Persist();
        }, awaits: true);
        if (!IsSmoke) prefs.Persist();
    }

    private async Task<Note> BringBack(Note note)
    {
        try { return await vault.Call<Note>("restoreMissing", new() { ["path"] = note.Path, ["version"] = note.Version }); }
        catch (IOException)
        {
            // Another program brought it back, or this device only read it and has no copy but this text.
            try { return await vault.Read(note.Path); }
            catch (IOException) { return await vault.Save(note with { Version = "" }); }
        }
    }

    // Takes the keyboard to a place where no key does anything to the text. It rests there until the
    // person takes it elsewhere, also when they go to another window and come back.
    private bool resting, pressed, returning;
    private void RestKeys()
    {
        if (KeyRest == null)
        {
            FindName(nameof(KeyRest));
            Shell.GotFocus += (_, e) => { if (windowActive && !returning && !ReferenceEquals(e.OriginalSource, EarlyKeys)) WakeKeys(); };
            Shell.AddHandler(PointerPressedEvent, new PointerEventHandler((_, _) => { pressed = true; DispatcherQueue.TryEnqueue(WakeKeys); }), true);
        }
        resting = true;
        KeyRest!.Visibility = Visibility.Visible;
        KeyRest.UpdateLayout();
        KeyRest.Focus(FocusState.Programmatic);
    }
    // The rest ends once another part of the window has the keyboard.
    private void WakeKeys()
    {
        if (resting && HasFocus(Shell) && !HasFocus(KeyRest)) EndRest();
    }
    private void EndRest()
    {
        resting = false;
        KeyRest.Visibility = Visibility.Collapsed;
    }
    // The window gives the keyboard to some part of it when it comes back. Only a click says where it goes.
    private void RestAgain()
    {
        if (!resting) return;
        (pressed, returning) = (false, true);
        DispatcherQueue.TryEnqueue(() =>
        {
            returning = false;
            if (resting && !pressed && windowActive && !dialogOpen && !HasFocus(KeyRest)) KeyRest.Focus(FocusState.Programmatic);
        });
    }
}
