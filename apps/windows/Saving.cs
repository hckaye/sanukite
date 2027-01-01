using System.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Windowing;

namespace Sanukite.Desktop;

// What happens to text that cannot be saved, and how the window closes.
public sealed partial class Workspace
{
    // The timers and the Save command say why it failed and offer the way out.
    private async Task SaveOrTell(bool finished)
    {
        try { await Save(finished); }
        catch (Exception error) when (dirty && !composing)
        {
            Message(Tr("Could not save: {0}", error.Message), InfoBarSeverity.Error, Tr("Save as another note…"), SaveAsAnother);
        }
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
        foreach (var draft in await vault.Call<Revision[]>("drafts"))
            if (draft.Path == old.Path && draft.Version == old.Version && draft.Text == text)
                await vault.Run("discard", new() { ["id"] = draft.Id });
        await CheckDrafts();
    }

    /// Saves before the note leaves the screen. Text that cannot be saved stays as a draft, becomes
    /// another note or goes to a folder that the person chooses, so a full or lost disk holds
    /// nobody. False when they stay with the note.
    private async Task<bool> SaveToLeave(string leave)
    {
        string reason;
        try
        {
            await Save().WaitAsync(TimeSpan.FromSeconds(10));
            return true;
        }
        catch (Exception error) when (dirty && !composing)
        {
            reason = error is TimeoutException ? Tr("The storage location did not respond.") : error.Message;
        }
        var note = current!;
        string text = Source(), title = Tr("The note could not be saved");
        try
        {
            await vault.Run("draft", new() { ["path"] = note.Path, ["version"] = note.Version, ["text"] = text })
                .WaitAsync(TimeSpan.FromSeconds(5));
        }
        catch (Exception)
        {
            if (!await SaveOutside(title, reason, Tr("It could not be kept as a draft either. Choose a folder to save the text in."),
                Path.GetFileName(note.Path), text)) return false;
            dirty = false;
            return true;
        }
        var answer = await Ask(title, Column(Label(reason),
            Label(Tr("Your text is kept as a draft on this device. Next time, it is under “Drafts and history”."))), leave, Tr("Save as another note"));
        if (answer == ContentDialogResult.Secondary) await KeepText();
        // The reason stays: whoever is still on this note goes on with text that is not saved.
        else if (answer == ContentDialogResult.Primary) dirty = false;
        return answer != ContentDialogResult.None;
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
            // An open dialog is canceled. Work that goes on gets a few seconds to end.
            for (int i = 0; i < 100 && (dialogOpen || navigating || savingSettings); ++i)
            {
                openDialog?.Hide();
                await Task.Delay(50);
            }
            await EndComposition();
            Editor.IsReadOnly = true;
            if (!await LeaveSheet() || !await SaveToLeave(Tr("Keep the draft and close"))) return;
            Remember();
            // Tabs that cannot be written are forgotten. The window still closes.
            try { if (!IsSmoke) prefs.Persist(); }
            catch (Exception) { }
            try { await EndAgent().WaitAsync(TimeSpan.FromSeconds(5)); }
            catch (Exception) { }
            watcher?.Dispose();
            searchToken?.Cancel();
            foreach (var timer in new[]{ autosave, naming, syntax, monitor, lookup, syncTimer, agentTimer, leaving })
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
