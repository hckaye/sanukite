package app.sanukite

import android.content.Context
import android.net.ConnectivityManager
import android.os.PowerManager

/** What was said about syncs that did not work, until one works. */
internal class SyncTrouble {
    private val told = mutableListOf<Notice>()
    /** The connection is lost for now, and the next attempt can work without anybody. */
    var passes = false
        private set
    /** How long the app waits in front before it syncs again by itself, in milliseconds. */
    val pause get() = if (passes) 30_000L else 90_000L
    fun failed(passes: Boolean) { this.passes = passes }
    /** The notice for a failure, or null when the same words were said before. Every save tries again. */
    fun say(text: String): Notice? = if (told.any { it.text == text }) null else Notice(text).also { told.add(it) }
    /** A sync worked. True when the notice that is [shown] was about the trouble, and can go. */
    fun over(shown: Notice): Boolean = (shown in told).also {
        told.clear()
        passes = false
    }
}

/** Battery saver is on, or Data Saver for a network that is paid by its use. Work that nobody asked for waits then. */
internal fun Context.sparesPower(): Boolean {
    if (getSystemService(PowerManager::class.java)?.isPowerSaveMode == true) return true
    val network = getSystemService(ConnectivityManager::class.java) ?: return false
    return network.isActiveNetworkMetered &&
        network.restrictBackgroundStatus == ConnectivityManager.RESTRICT_BACKGROUND_STATUS_ENABLED
}
