package dev.emassey0135.lumenna

import dev.emassey0135.lumenna.app.BlockFormView
import dev.emassey0135.lumenna.app.DetailsView
import dev.emassey0135.lumenna.app.blockFieldValue
import dev.emassey0135.lumenna.app.taskFieldValue

/** What field [key] of the task form holds, as `DetailsEvent.Field` is sent it: the core's reading of its own key. */
fun DetailsView.value(key: String): String = taskFieldValue(fields, key)

/** What field [key] of the block form holds, as `BlockEvent.Field` is sent it: a switch's `true` or `false`. */
fun BlockFormView.value(key: String): String = blockFieldValue(values, date, key)

/** Whether a form's [key] is prose, corrected as it is typed; a date, a duration, a name or an emoji is not. */
fun isProse(key: String): Boolean = key == "title" || key == "notes"
