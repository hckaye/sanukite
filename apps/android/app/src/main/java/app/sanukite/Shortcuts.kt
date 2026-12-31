package app.sanukite

import android.view.KeyEvent

/** The keys of the main screen, in the order of the help. Entries of one name are one line there. */
internal enum class Shortcut(val label: String, val code: Int, val shift: Boolean = false,
                             val alt: Boolean = false, val ctrl: Boolean = true) {
    NEW("New note", KeyEvent.KEYCODE_N),
    NEW_TAB("New note", KeyEvent.KEYCODE_T),
    OPEN("Search notes", KeyEvent.KEYCODE_O),
    SEARCH("Search notes", KeyEvent.KEYCODE_F, shift = true),
    COMMANDS("Commands", KeyEvent.KEYCODE_P),
    SETTINGS("Settings", KeyEvent.KEYCODE_COMMA),
    SHORTCUTS("Keyboard shortcuts", KeyEvent.KEYCODE_SLASH),
    MANUAL("Manual", KeyEvent.KEYCODE_F1, ctrl = false),
    FIND("Find", KeyEvent.KEYCODE_F),
    NEXT_MATCH("Next match", KeyEvent.KEYCODE_F3, ctrl = false),
    PREVIOUS_MATCH("Previous match", KeyEvent.KEYCODE_F3, shift = true, ctrl = false),
    REPLACE("Replace", KeyEvent.KEYCODE_H),
    SAVE("Save", KeyEvent.KEYCODE_S),
    RENAME("Rename…", KeyEvent.KEYCODE_F2, ctrl = false),
    NEW_FOLDER("New folder", KeyEvent.KEYCODE_N, shift = true),
    CLOSE_TAB("Close tab", KeyEvent.KEYCODE_W),
    REOPEN_TAB("Reopen closed tab", KeyEvent.KEYCODE_T, shift = true),
    NEXT_TAB("Next tab", KeyEvent.KEYCODE_TAB),
    NEXT_PAGE("Next tab", KeyEvent.KEYCODE_PAGE_DOWN),
    PREVIOUS_TAB("Previous tab", KeyEvent.KEYCODE_TAB, shift = true),
    PREVIOUS_PAGE("Previous tab", KeyEvent.KEYCODE_PAGE_UP),
    TAB_LEFT("Move tab left", KeyEvent.KEYCODE_PAGE_UP, shift = true),
    TAB_RIGHT("Move tab right", KeyEvent.KEYCODE_PAGE_DOWN, shift = true),
    BACK("Back", KeyEvent.KEYCODE_DPAD_LEFT, alt = true, ctrl = false),
    FORWARD("Forward", KeyEvent.KEYCODE_DPAD_RIGHT, alt = true, ctrl = false),
    READING("Toggle reading view", KeyEvent.KEYCODE_E),
    SIDEBAR("Toggle sidebar", KeyEvent.KEYCODE_B, shift = true),
    OUTLINE("Outline and links", KeyEvent.KEYCODE_O, shift = true),
    BOLD("Bold", KeyEvent.KEYCODE_B),
    ITALIC("Italic", KeyEvent.KEYCODE_I),
    STRIKE("Strikethrough", KeyEvent.KEYCODE_X, shift = true),
    CODE("Inline code", KeyEvent.KEYCODE_C, shift = true),
    LINK("Insert link", KeyEvent.KEYCODE_K),
    WEB_LINK("Web link", KeyEvent.KEYCODE_K, shift = true),
    HEADING1("Heading 1", KeyEvent.KEYCODE_1, alt = true),
    HEADING2("Heading 2", KeyEvent.KEYCODE_2, alt = true),
    HEADING3("Heading 3", KeyEvent.KEYCODE_3, alt = true),
    TEXT("Plain text", KeyEvent.KEYCODE_0, alt = true),
    NUMBERS("Numbered list", KeyEvent.KEYCODE_7, shift = true),
    BULLETS("Bulleted list", KeyEvent.KEYCODE_8, shift = true),
    TASKS("Insert task", KeyEvent.KEYCODE_9, shift = true),
    ACTIVATE("Toggle a task or follow a link", KeyEvent.KEYCODE_ENTER),
    LARGER("Larger text", KeyEvent.KEYCODE_EQUALS),
    SMALLER("Smaller text", KeyEvent.KEYCODE_MINUS),
    DEFAULT_SIZE("Default text size", KeyEvent.KEYCODE_0),
    PROPERTIES("Properties", KeyEvent.KEYCODE_SEMICOLON),
    GRAPH("Graph view", KeyEvent.KEYCODE_G),
    GRAPH_SHIFT("Graph view", KeyEvent.KEYCODE_G, shift = true);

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
        else -> null
    }
    val keys get() = (if (ctrl) "Ctrl+" else "") + (if (alt) "Alt+" else "") + (if (shift) "Shift+" else "") + when (code) {
        in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9 -> '0' + (code - KeyEvent.KEYCODE_0)
        in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z -> 'A' + (code - KeyEvent.KEYCODE_A)
        in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12 -> "F" + (code - KeyEvent.KEYCODE_F1 + 1)
        else -> names[code]
    }

    /** The flags of the held keys, as Android counts them. */
    val modifiers get() = (if (ctrl) KeyEvent.META_CTRL_ON else 0) or (if (alt) KeyEvent.META_ALT_ON else 0) or
        (if (shift) KeyEvent.META_SHIFT_ON else 0)

    companion object {
        private val names = mapOf(KeyEvent.KEYCODE_COMMA to ",", KeyEvent.KEYCODE_SLASH to "/", KeyEvent.KEYCODE_SEMICOLON to ";",
            KeyEvent.KEYCODE_EQUALS to "+", KeyEvent.KEYCODE_MINUS to "−", KeyEvent.KEYCODE_TAB to "Tab",
            KeyEvent.KEYCODE_ENTER to "Enter",
            KeyEvent.KEYCODE_PAGE_UP to "Page Up", KeyEvent.KEYCODE_PAGE_DOWN to "Page Down",
            KeyEvent.KEYCODE_DPAD_LEFT to "←", KeyEvent.KEYCODE_DPAD_RIGHT to "→")

        fun of(code: Int, ctrl: Boolean, shift: Boolean, alt: Boolean): Shortcut? = when {
            // The plus sign needs Shift on many layouts, and the block of digits has keys of its own.
            ctrl && !alt && (code == KeyEvent.KEYCODE_EQUALS || code == KeyEvent.KEYCODE_PLUS ||
                code == KeyEvent.KEYCODE_NUMPAD_ADD || code == KeyEvent.KEYCODE_SEMICOLON && shift) -> LARGER
            ctrl && !alt && code == KeyEvent.KEYCODE_NUMPAD_SUBTRACT -> SMALLER
            ctrl && !alt && code == KeyEvent.KEYCODE_NUMPAD_0 -> DEFAULT_SIZE
            else -> entries.firstOrNull { it.code == code && it.ctrl == ctrl && it.shift == shift && it.alt == alt }
        }
    }
}

/** Names and keys for the help. The last ones belong to the text or to a list and are not in [Shortcut]. */
internal fun shortcutLines(): List<Pair<String, String>> =
    Shortcut.entries.groupBy { it.label }.map { (label, keys) -> tr(label) to keys.joinToString(" / ") { it.keys } } + listOf(
        tr("Tab by its number") to "Ctrl+1–8",
        tr("Last tab") to "Ctrl+9",
        tr("Indent") to "Tab",
        tr("Outdent") to "Shift+Tab",
        tr("Leave the text with the next Tab") to "Esc",
        tr("Menu of a note or a tab") to "Shift+F10"
    )
