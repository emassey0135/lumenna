package dev.emassey0135.lumenna

import android.os.Bundle

/**
 * What a braille device's File Manager has been asked to choose, by names alone, so an activity
 * keeps it in its saved state: Android may close the activity, or the whole app, behind the File
 * Manager, and what was chosen is given to the one made after it.
 */
data class Choosing(
    val what: What,
    /** The file kept to save ([Files.stage]), or the folder setting's key. */
    val of: String = "",
    /** The folder the setting holds now. */
    val current: String = "",
    /** What a file read in may end in. */
    val extensions: List<String> = emptyList(),
) {
    /** Where a file is saved, one to import, or the folder of a setting. */
    enum class What { SAVE, IMPORT, FOLDER }

    /** Kept in [state], for [from]. */
    fun into(state: Bundle) {
        state.putStringArrayList(KEY, ArrayList(listOf(what.name, of, current) + extensions))
    }

    companion object {
        private const val KEY = "dev.emassey0135.lumenna.choosing"

        /** What [state] kept, if anything was being chosen. */
        fun from(state: Bundle?): Choosing? {
            val kept = state?.getStringArrayList(KEY) ?: return null
            val what = What.entries.firstOrNull { it.name == kept.firstOrNull() } ?: return null
            return Choosing(what, kept.getOrElse(1) { "" }, kept.getOrElse(2) { "" }, kept.drop(3))
        }
    }
}
