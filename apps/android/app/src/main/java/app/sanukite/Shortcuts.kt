package app.sanukite

import android.view.KeyEvent

/** Keys that are pressed together. */
internal data class Chord(val code: Int, val ctrl: Boolean = false, val shift: Boolean = false, val alt: Boolean = false) {
    override fun toString() = (if (ctrl) "Ctrl+" else "") + (if (alt) "Alt+" else "") + (if (shift) "Shift+" else "") + when (code) {
        in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9 -> '0' + (code - KeyEvent.KEYCODE_0)
        in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z -> 'A' + (code - KeyEvent.KEYCODE_A)
        in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12 -> "F" + (code - KeyEvent.KEYCODE_F1 + 1)
        else -> names[code]
    }

    /** The flags of the held keys, as Android counts them. */
    val modifiers get() = (if (ctrl) KeyEvent.META_CTRL_ON else 0) or (if (alt) KeyEvent.META_ALT_ON else 0) or
        (if (shift) KeyEvent.META_SHIFT_ON else 0)

    /** False for keys that type, that move in a text or that Android and every text field know already. */
    val assignable get() = when {
        code in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12 -> code != KeyEvent.KEYCODE_F10
        !ctrl && !alt -> false
        ctrl && !alt && !shift && (code in KeyEvent.KEYCODE_1..KeyEvent.KEYCODE_9 || code in clipboard) -> false
        ctrl && !alt && shift && (code == KeyEvent.KEYCODE_Z || code == KeyEvent.KEYCODE_V) -> false
        code == KeyEvent.KEYCODE_TAB -> ctrl && !alt
        else -> code in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9 || code in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z || code in names
    }

    /** What the block of digits writes, and the plus sign, which needs Shift on many layouts. */
    val plain get() = if (!ctrl || alt) this else when (code) {
        KeyEvent.KEYCODE_EQUALS, KeyEvent.KEYCODE_PLUS, KeyEvent.KEYCODE_NUMPAD_ADD -> ctrl(KeyEvent.KEYCODE_EQUALS)
        KeyEvent.KEYCODE_SEMICOLON -> if (shift) ctrl(KeyEvent.KEYCODE_EQUALS) else this
        KeyEvent.KEYCODE_NUMPAD_SUBTRACT -> ctrl(KeyEvent.KEYCODE_MINUS)
        KeyEvent.KEYCODE_NUMPAD_0 -> ctrl(KeyEvent.KEYCODE_0)
        else -> this
    }

    companion object {
        private val names = mapOf(KeyEvent.KEYCODE_COMMA to ",", KeyEvent.KEYCODE_PERIOD to ".", KeyEvent.KEYCODE_SLASH to "/",
            KeyEvent.KEYCODE_BACKSLASH to "\\", KeyEvent.KEYCODE_SEMICOLON to ";", KeyEvent.KEYCODE_APOSTROPHE to "'",
            KeyEvent.KEYCODE_LEFT_BRACKET to "[", KeyEvent.KEYCODE_RIGHT_BRACKET to "]", KeyEvent.KEYCODE_GRAVE to "`",
            KeyEvent.KEYCODE_EQUALS to "+", KeyEvent.KEYCODE_MINUS to "−", KeyEvent.KEYCODE_TAB to "Tab",
            KeyEvent.KEYCODE_ENTER to "Enter", KeyEvent.KEYCODE_PAGE_UP to "Page Up", KeyEvent.KEYCODE_PAGE_DOWN to "Page Down",
            KeyEvent.KEYCODE_MOVE_HOME to "Home", KeyEvent.KEYCODE_MOVE_END to "End",
            KeyEvent.KEYCODE_DPAD_LEFT to "←", KeyEvent.KEYCODE_DPAD_RIGHT to "→",
            KeyEvent.KEYCODE_DPAD_UP to "↑", KeyEvent.KEYCODE_DPAD_DOWN to "↓")
        private val clipboard = setOf(KeyEvent.KEYCODE_A, KeyEvent.KEYCODE_C, KeyEvent.KEYCODE_V, KeyEvent.KEYCODE_X,
            KeyEvent.KEYCODE_Y, KeyEvent.KEYCODE_Z)
        fun of(event: KeyEvent) = Chord(event.keyCode, event.isCtrlPressed || event.isMetaPressed, event.isShiftPressed, event.isAltPressed)
    }
}

/** Android knows these keys by itself, so nobody can change them. */
internal val PASTE_PLAIN = Chord(KeyEvent.KEYCODE_V, ctrl = true, shift = true)
private fun ctrl(code: Int, shift: Boolean = false, alt: Boolean = false) = Chord(code, true, shift, alt)
private fun key(code: Int, shift: Boolean = false, alt: Boolean = false) = Chord(code, false, shift, alt)

/** The commands of the main screen that have keys, in the order of the list of commands. [usual] are the keys until someone changes them. */
internal enum class Shortcut(val label: String, vararg usual: Chord) {
    NEW("New note", ctrl(KeyEvent.KEYCODE_N)),
    NEW_TAB("New tab", ctrl(KeyEvent.KEYCODE_T)),
    NEW_FOLDER("New folder", ctrl(KeyEvent.KEYCODE_N, shift = true)),
    OPEN("Open note", ctrl(KeyEvent.KEYCODE_O)),
    SEARCH("Search notes", ctrl(KeyEvent.KEYCODE_F, shift = true)),
    PROPERTIES("Properties", ctrl(KeyEvent.KEYCODE_SEMICOLON)),
    GRAPH("Graph", ctrl(KeyEvent.KEYCODE_G), ctrl(KeyEvent.KEYCODE_G, shift = true)),
    FIND("Find in note", ctrl(KeyEvent.KEYCODE_F)),
    REPLACE("Replace", ctrl(KeyEvent.KEYCODE_H)),
    NEXT_MATCH("Next match", key(KeyEvent.KEYCODE_F3)),
    PREVIOUS_MATCH("Previous match", key(KeyEvent.KEYCODE_F3, shift = true)),
    BOLD("Bold", ctrl(KeyEvent.KEYCODE_B)),
    ITALIC("Italic", ctrl(KeyEvent.KEYCODE_I)),
    STRIKE("Strikethrough", ctrl(KeyEvent.KEYCODE_X, shift = true)),
    CODE("Inline code", ctrl(KeyEvent.KEYCODE_C, shift = true)),
    TEXT("Plain text", ctrl(KeyEvent.KEYCODE_0, alt = true)),
    HEADING1("Heading 1", ctrl(KeyEvent.KEYCODE_1, alt = true)),
    HEADING2("Heading 2", ctrl(KeyEvent.KEYCODE_2, alt = true)),
    HEADING3("Heading 3", ctrl(KeyEvent.KEYCODE_3, alt = true)),
    NUMBERS("Numbered list", ctrl(KeyEvent.KEYCODE_7, shift = true)),
    BULLETS("Bulleted list", ctrl(KeyEvent.KEYCODE_8, shift = true)),
    TASKS("Insert task", ctrl(KeyEvent.KEYCODE_9, shift = true)),
    WEB_LINK("Web link", ctrl(KeyEvent.KEYCODE_K, shift = true)),
    LINK("Insert link", ctrl(KeyEvent.KEYCODE_K)),
    ACTIVATE("Toggle task", ctrl(KeyEvent.KEYCODE_ENTER), ctrl(KeyEvent.KEYCODE_L)),
    LINE_UP("Move line up", key(KeyEvent.KEYCODE_DPAD_UP, alt = true)),
    LINE_DOWN("Move line down", key(KeyEvent.KEYCODE_DPAD_DOWN, alt = true)),
    SAVE("Save", ctrl(KeyEvent.KEYCODE_S)),
    RENAME("Rename…", key(KeyEvent.KEYCODE_F2)),
    NEXT_TAB("Next tab", ctrl(KeyEvent.KEYCODE_TAB), ctrl(KeyEvent.KEYCODE_PAGE_DOWN)),
    PREVIOUS_TAB("Previous tab", ctrl(KeyEvent.KEYCODE_TAB, shift = true), ctrl(KeyEvent.KEYCODE_PAGE_UP)),
    TAB_LEFT("Move tab left", ctrl(KeyEvent.KEYCODE_PAGE_UP, shift = true)),
    TAB_RIGHT("Move tab right", ctrl(KeyEvent.KEYCODE_PAGE_DOWN, shift = true)),
    CLOSE_TAB("Close tab", ctrl(KeyEvent.KEYCODE_W)),
    REOPEN_TAB("Reopen closed tab", ctrl(KeyEvent.KEYCODE_T, shift = true)),
    BACK("Back", key(KeyEvent.KEYCODE_DPAD_LEFT, alt = true)),
    FORWARD("Forward", key(KeyEvent.KEYCODE_DPAD_RIGHT, alt = true)),
    SPLIT("Split view", ctrl(KeyEvent.KEYCODE_E, shift = true)),
    READING("Toggle reading view", ctrl(KeyEvent.KEYCODE_E)),
    FOCUS("Focus mode", key(KeyEvent.KEYCODE_F11)),
    SIDEBAR("Sidebar", ctrl(KeyEvent.KEYCODE_B, shift = true)),
    OUTLINE("Outline and links", ctrl(KeyEvent.KEYCODE_O, shift = true)),
    LARGER("Larger text", ctrl(KeyEvent.KEYCODE_EQUALS)),
    SMALLER("Smaller text", ctrl(KeyEvent.KEYCODE_MINUS)),
    DEFAULT_SIZE("Default text size", ctrl(KeyEvent.KEYCODE_0)),
    AGENT("AI panel", ctrl(KeyEvent.KEYCODE_GRAVE)),
    SETTINGS("Settings", ctrl(KeyEvent.KEYCODE_COMMA)),
    SHORTCUTS("Keyboard shortcuts", ctrl(KeyEvent.KEYCODE_SLASH)),
    MANUAL("Manual", key(KeyEvent.KEYCODE_F1)),
    COMMANDS("Commands", ctrl(KeyEvent.KEYCODE_P));

    val usual: List<Chord> = usual.toList()
    /** Commands for windows with room beside the text. */
    val needsRoom get() = this == SPLIT || this == FOCUS

    /** What the core calls the command, for those that write Markdown. */
    val format get() = when (this) {
        BOLD -> "bold"
        ITALIC -> "italic"
        STRIKE -> "strike"
        CODE -> "code"
        WEB_LINK -> "weblink"
        HEADING1 -> "heading1"
        HEADING2 -> "heading2"
        HEADING3 -> "heading3"
        TEXT -> "text"
        NUMBERS -> "numbers"
        BULLETS -> "bullets"
        TASKS -> "tasks"
        LINE_UP -> "lineUp"
        LINE_DOWN -> "lineDown"
        else -> null
    }
}

/** The one table of the keys. The main screen, the list in the app and the helper of Android all read it.
 *  [changes] has what the person chose instead of the usual keys, and null for a command without keys. */
internal class KeyTable(private val changes: Map<Shortcut, Chord?> = emptyMap()) {
    private val owners = buildMap { for (shortcut in Shortcut.entries) for (keys in of(shortcut)) putIfAbsent(keys, shortcut) }

    fun of(shortcut: Shortcut) = if (shortcut in changes) listOfNotNull(changes[shortcut]) else shortcut.usual
    fun changed(shortcut: Shortcut) = shortcut in changes
    fun find(pressed: Chord) = owners[pressed] ?: owners[pressed.plain]

    /** The command that keeps [shortcut] from having these keys. */
    fun holder(keys: List<Chord>, shortcut: Shortcut) =
        keys.firstNotNullOfOrNull { wanted -> Shortcut.entries.firstOrNull { it != shortcut && wanted in of(it) } }
    fun with(shortcut: Shortcut, keys: Chord?) =
        KeyTable(if (keys != null && listOf(keys) == shortcut.usual) changes - shortcut else changes + (shortcut to keys))
    fun without(shortcut: Shortcut) = KeyTable(changes - shortcut)

    fun save() = changes.entries.joinToString(";") { (shortcut, keys) ->
        shortcut.name + "=" + if (keys == null) "" else "${keys.code}:${keys.modifiers}"
    }

    companion object {
        /** Leaves out what another version of the app wrote and this one does not know. */
        fun load(saved: String) = KeyTable(buildMap {
            for (line in saved.split(';')) {
                val shortcut = Shortcut.entries.firstOrNull { it.name == line.substringBefore('=') } ?: continue
                val keys = line.substringAfter('=', "?")
                if (keys.isEmpty()) { put(shortcut, null); continue }
                val code = keys.substringBefore(':').toIntOrNull() ?: continue
                val held = keys.substringAfter(':').toIntOrNull() ?: continue
                val chord = Chord(code, held and KeyEvent.META_CTRL_ON != 0, held and KeyEvent.META_SHIFT_ON != 0,
                    held and KeyEvent.META_ALT_ON != 0)
                if (chord.assignable) put(shortcut, chord)
            }
        })
    }
}

/** A line of the help. The last ones belong to the text or to a list, so nobody can change their keys. */
internal class KeyLine(val label: String, val keys: String, val shortcut: Shortcut? = null)

internal fun shortcutLines(table: KeyTable, wide: Boolean = true): List<KeyLine> =
    Shortcut.entries.filter { wide || !it.needsRoom }.map { KeyLine(tr(it.label), table.of(it).joinToString(" / "), it) } + listOf(
        KeyLine(tr("Tab by its number"), "Ctrl+1–8"),
        KeyLine(tr("Last tab"), "Ctrl+9"),
        KeyLine(tr("Paste as plain text"), PASTE_PLAIN.toString()),
        KeyLine(tr("Indent"), "Tab"),
        KeyLine(tr("Outdent"), "Shift+Tab"),
        KeyLine(tr("Leave the text with the next Tab"), "Esc"),
        KeyLine(tr("Menu of a note or a tab"), "Shift+F10")
    )
