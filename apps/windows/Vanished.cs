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
        if (to == note.Path) { ScheduleCheck(); return; }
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
        string was = NoteTitle(note.Path), now = NoteTitle(to);
        // It can have its name still, in another folder.
        if (was == now) (was, now) = (PlainPath(note.Path), PlainPath(to));
        Message(Tr("“{0}” is now “{1}”.", was, now));
        if (!dirty) return;
        var draft = refused;
        await SaveOrTell(finished: false);
        // What a try at the old place left as a draft is in the file now.
        if (blockedReason != null || draft?.Path != note.Path) return;
        await ForgetDraft(owner, draft);
        await CheckDrafts();
    }

    // The note beside it opens, but what someone goes on writing belongs to the one that is gone, so
    // the keyboard rests until they choose a place for it.
    private void LeaveLost(Note note, Note beside)
    {
        var place = Here;
        int tab = session.Tabs.IndexOf(note.Path);
        bool pinned = session.Pinned.Remove(note.Path), writing = HasFocus(Editor);
        session.Tabs.Remove(note.Path);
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
            if (tab >= 0 && !session.Tabs.Contains(saved.Path)) session.Tabs.Insert(Math.Min(tab, session.Tabs.Count), saved.Path);
            if (pinned) session.Pinned.Add(saved.Path);
            LoadNote(saved, place);
            ListNote(saved.Path);
            ScheduleSync();
            if (!IsSmoke) prefs.Persist();
        });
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
