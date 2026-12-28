package dev.emassey0135.lumenna

import dev.emassey0135.lumenna.app.Route
import dev.emassey0135.lumenna.app.routeId

// The screens a person had open, kept as text while Android has the app closed and opened again
// from it, the same on the phone and the watch. Each app says which route a screen is and which
// screen a route is; what each is now, or that it is gone, is the core's (`App::reopened`).

/**
 * [screens], the first opened first, as Android keeps them: up to the first that has no route, which
 * is there only while the app has something open (quick add, a form, a question's choices), and what
 * was opened from it.
 */
fun <S> kept(screens: Iterable<S>, route: (S) -> Route?): ArrayList<String> =
    screens.asSequence().map(route).takeWhile { it != null }.mapTo(ArrayList()) { routeId(it!!) }

/**
 * The screens [kept] made these texts of, as they are now: one renamed by its new name, up to the
 * first whose record was deleted, or that is no longer one of this app's.
 */
fun <S : Any> AppModel.reopened(kept: List<String>, screen: (Route) -> S?): List<S> =
    reopened(kept).asSequence().map(screen).takeWhile { it != null }.mapTo(mutableListOf()) { it!! }
