package app.sanukite

import kotlin.math.abs
import kotlin.math.roundToInt

/* Styles, pictures and tables change the height of lines after the text is there. So the place of a line is looked
 * up again with every frame until it stays, instead of being computed once. */

/** A line of the note, by an offset in it, and how many pixels below the top edge of the page it stands. */
data class Spot(val line: Int, val below: Int)

/** Where a line belongs on the page. */
internal sealed interface Aim {
    /** A part of the height of the page below its top. */
    data class At(val part: Float) : Aim
    /** Where it is when it can be seen well, or else a part of the height of the page below its top. */
    data class Show(val part: Float) : Aim
    /** This far below the top of the page, as long as the whole line can be seen there. */
    data class Below(val distance: Int) : Aim
    /** Wherever the caret is, with two lines of room around it. */
    data object Caret : Aim
}

/** The distance from the top of a page of the height [page] that a line should have. Now it stands [below] the top and
 *  has the height [line]. Under the page, [free] pixels are empty anyway. */
internal fun Aim.place(below: Int, line: Int, page: Int, free: Int): Int {
    val last = (page - line).coerceAtLeast(0)
    val room = minOf(2 * line, page / 4)
    val lowest = (last - (room - free).coerceAtLeast(0)).coerceAtLeast(0)
    val highest = minOf(room, lowest)
    fun part(share: Float) = (page * share).toInt().coerceAtMost(last)
    return when (this) {
        is Aim.At -> part(part)
        is Aim.Show -> if (below in highest..lowest) below else part(part)
        is Aim.Below -> distance.coerceIn(0, last)
        Aim.Caret -> below.coerceIn(highest, lowest)
    }
}

/** The speed with which the page goes on when a finger leaves it that went [down] so fast, in pixels a second. None for a
 *  finger slower than [least], for one that [moved] no page, and for one that took the [caret] along. */
internal fun flick(down: Float, least: Int, moved: Int, caret: Boolean): Int =
    if (moved == 0 || caret || abs(down) < least) 0 else -down.roundToInt()

/** A line on its way to its place. It is there once nothing moved for a while. */
internal class Hold(val line: Int, var aim: Aim) {
    constructor(spot: Spot) : this(spot.line, Aim.Below(spot.below))
    private var frames = 0
    private var still = 0
    fun again() {
        frames = 0
        still = 0
    }
    /** Counts one more frame. False when it was the last one. */
    fun goesOn(moved: Boolean): Boolean {
        frames++
        still = if (moved) 0 else still + 1
        // Half a second without a change is enough, and four are the most.
        return still <= 30 && frames < 240
    }
}
