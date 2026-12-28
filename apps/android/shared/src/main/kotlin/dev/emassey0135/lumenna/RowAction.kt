package dev.emassey0135.lumenna

/**
 * Something to do to a row: its name, as TalkBack and the long-press menu both say it. [kind]
 * is the core's, for a key to find the row's action of that kind.
 */
data class RowAction(
    val name: String,
    val kind: dev.emassey0135.lumenna.app.ActionKind? = null,
    val destructive: Boolean = false,
    /** Whether a row shows it by itself, before the rest (`Action.primary`). */
    val primary: Boolean = false,
    val run: () -> Unit,
)
