using System.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Windowing;

namespace Sanukite.Desktop;

// What happens to text that cannot be saved, and how the window closes.
public sealed partial class Workspace
{
    // The timers and the Save command say why it failed and offer the way out. The timers say the same
    // reason once, and nothing where the change of another program was told.
    private async Task SaveOrTell(bool finished, bool asked = true)
    {
        try { await Save(finished); }
        catch (Exception error) when (dirty && !composing)
        {
            SaveAgainSoon();
            // The file is gone. Another program may have given it another name, and the search tells its end.
            if (waitingExternal == null && await LookedFor()) return;
            if (!dirty) return;
            bool known = waitingExternal != null || error.Message == toldReason;
            if (asked || !known) Tell(Tr("Could not save: {0}", error.Message), error.Message, InfoBarSeverity.Error);
        }
    }
    private async Task<bool> LookedFor()
    {
        if (current is not { Version.Length: > 0 } note) return false;
        var owner = vault;
        try
        {
            if (!await owner.Lacks(note.Path)) return false;
            await LookForNote(owner, note);
            return true;
        }
        // The reason for the save that failed is told then.
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { return false; }
    }
    private void Tell(string words, string reason, InfoBarSeverity severity)
    {
        (saveProblem, toldReason) = (words, reason);
        Message(words, severity, Tr("Save as another note…"), SaveAsAnother);
    }
    // A program that held the file lets it go, and a drive comes back.
    private void SaveAgainSoon() { if (!closing && !closed) Schedule(autosave, 5000); }
    // What the notice says about the open note while it cannot be saved, and the reason that it was
    // told for. The notice goes once the note is saved.
    private string? saveProblem, toldReason;
    private void ForgetProblem()
    {
        toldReason = null;
        if (saveProblem is not { } words) return;
        saveProblem = null;
        CloseNotice(words);
    }
    private void SaveWorked()
    {
        // The draft that a failed save left is gone, and its button with it.
        if (blockedReason != null) Guard(CheckDrafts);
        blockedReason = waitingExternal = null;
        refused = null;
        ForgetProblem();
    }

    // Saves over the version that the text began with. When another program or device changed other
    // lines of it meanwhile, the file gets both changes.
    // Joined when the file then says more than the note does.
    private static async Task<(Note Saved, bool Joined)> SaveOrJoin(Vault owner, Note before, Note note)
    {
        try { return (await owner.Save(note), false); }
        catch (IOException problem) when (problem is not TemporaryException)
        {
            Note joined;
            try
            {
                joined = await owner.Call<Note>("saveMerged", new()
                    { ["path"] = note.Path, ["version"] = note.Version, ["base"] = before.Text, ["text"] = note.Text });
            }
            // The first answer says why.
            catch (IOException) { throw problem; }
            // The first try left the text as a draft of the earlier version.
            try { await ForgetDraft(owner, note); }
            catch (IOException) { }
            return (joined, joined.Text != note.Text);
        }
    }
    private static async Task ForgetDraft(Vault owner, Note note)
    {
        foreach (var draft in await owner.Call<Revision[]>("drafts"))
            if (draft.Path == note.Path && draft.Version == note.Version && draft.Text == note.Text)
                await owner.Run("discard", new() { ["id"] = draft.Id });
    }

    private async Task SaveAsAnother()
    {
        if (composing || navigating || closing || current == null) return;
        navigating = true;
        Editor.IsReadOnly = true;
        try { await KeepText(); }
        finally { navigating = false; Editor.IsReadOnly = false; FocusEditor(); }
    }

    // The text becomes a note of its own. A draft of it would hold back the sync of the old one.
    private async Task KeepText()
    {
        var old = current!;
        string text = Source();
        await CopyRevision(text);
        await ForgetDraft(vault, old with { Text = text });
        await CheckDrafts();
    }

    // The note that was left although it could not be saved, and why.
    private (Vault Owner, Note Note, string Reason)? unsaved;

    /// Saves before the note leaves the screen. Text that cannot be saved stays as a draft, and whoever
    /// wants to go goes. Only where not even a draft can be kept, they choose a folder for the text.
    /// False when they stay with the note.
    private async Task<bool> SaveToLeave()
    {
        unsaved = null;
        string reason;
        try
        {
            // An export holds the files until all are copied. It goes on, and the text waits for it.
            await (exporting && !closing ? Save() : Save().WaitAsync(TimeSpan.FromSeconds(5)));
            return true;
        }
        catch (Exception error) when (dirty && !composing)
        {
            reason = error is TimeoutException ? Tr("The storage location did not respond.") : error.Message;
        }
        var note = current!;
        string text = Source();
        try
        {
            await vault.Run("draft", new() { ["path"] = note.Path, ["version"] = note.Version, ["text"] = text })
                .WaitAsync(TimeSpan.FromSeconds(5));
        }
        catch (Exception)
        {
            if (!await SaveOutside(Tr("The note could not be saved"), reason, Tr("It could not be kept as a draft either. Choose a folder to save the text in."),
                Path.GetFileName(note.Path), text)) return false;
            dirty = false;
            return true;
        }
        unsaved = (vault, note, reason);
        dirty = false;
        return true;
    }
    // Says it once they are where they wanted to go.
    private void TellUnsaved()
    {
        if (unsaved is not var (owner, note, reason)) return;
        unsaved = null;
        // Whoever is still on this note goes on with text that is not saved.
        bool here = ReferenceEquals(current, note);
        if (here) dirty = true;
        string words = Tr("Could not save: {0}", reason) + "\n" +
            Tr("Your text is kept as a draft on this device. It is under “Drafts and history”.");
        if (here)
        {
            (saveProblem, toldReason) = (words, reason);
            SaveAgainSoon();
        }
        // In another vault its drafts cannot be seen.
        if (owner == vault) Message(words, InfoBarSeverity.Error, Tr("Review"), Versions);
        else Message(words, InfoBarSeverity.Error);
        if (panelsReady) Guard(CheckDrafts);
    }

    private async Task<bool> SaveOutside(string title, string reason, string hint, string name, string text)
    {
        while (await Confirm(title, Column(Label(reason), Label(hint)), Tr("Choose folder…")))
        {
            if (await PickFolder() is not { } folder) continue;
            try
            {
                await Task.Run(() => WriteNew(folder, name, text));
                return true;
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException) { reason = error.Message; }
        }
        return false;
    }

    // An existing file is never replaced.
    private static void WriteNew(string folder, string name, string text)
    {
        for (int number = 1; ; ++number)
        {
            string path = Path.Combine(folder, number == 1 ? name
                : $"{Path.GetFileNameWithoutExtension(name)} {number}{Path.GetExtension(name)}");
            FileStream file;
            try { file = new FileStream(path, FileMode.CreateNew, FileAccess.Write); }
            catch (IOException) when (File.Exists(path)) { continue; }
            using (file)
            {
                file.Write(Encoding.UTF8.GetBytes(text));
                file.Flush(flushToDisk: true);
            }
            return;
        }
    }

    private void Closing(AppWindow sender, AppWindowClosingEventArgs args)
    {
        if (closed) return;
        args.Cancel = true;
        if (!closing) Guard(CloseWindow);
    }

    // The window closes whatever it is doing. Only text that is not saved can ask first.
    private async Task CloseWindow()
    {
        closing = true;
        try
        {
            // An open dialog is canceled. A file that is copied and other work that goes on gets a few seconds to end.
            for (int i = 0; i < 100 && (dialogOpen || navigating || savingSettings || exporting || Copying); ++i)
            {
                openDialog?.Hide();
                // A link waits for the end of a word, and the window waits for the link.
                if (Copying && !dialogOpen && !navigating) await EndComposition();
                await Task.Delay(50);
            }
            await EndComposition();
            Editor.IsReadOnly = true;
            if (!await LeaveSheet() || !await SaveToLeave()) return;
            Remember();
            // Tabs that cannot be written are forgotten. The window still closes.
            try { if (!IsSmoke) prefs.Persist(); }
            catch (Exception) { }
            try { await EndAgent().WaitAsync(TimeSpan.FromSeconds(5)); }
            catch (Exception) { }
            watcher?.Dispose();
            searchToken?.Cancel();
            foreach (var timer in new[]{ autosave, naming, syntax, monitor, lookup, rewatch, syncTimer, agentTimer, leaving })
                timer.Stop();
            closed = true;
            // All is written. The next start need not wait for the end of this process.
            Running.First?.Dispose();
            settingsWindow?.Close();
            graphWindow?.Close();
            window.Close();
        }
        finally
        {
            if (!closed) { closing = false; Editor.IsReadOnly = false; }
        }
    }

    // An input method hands over what it was composing when the focus moves.
    private async Task EndComposition()
    {
        if (!composing && !sourceComposing) return;
        if (panelsReady) NoteActions.Focus(FocusState.Programmatic);
        for (int i = 0; i < 20 && (composing || sourceComposing); ++i) await Task.Delay(25);
        composing = sourceComposing = false;
    }
}
