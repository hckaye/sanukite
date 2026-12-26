package app.sanukite

import android.app.Application
import android.app.LocaleManager
import android.content.Context
import android.content.res.Configuration
import android.os.Build
import android.os.LocaleList
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import org.json.JSONObject
import uniffi.sanukite.call
import java.util.Locale

class SanukiteApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        Messages.configure(this)
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        Messages.configure(this)
    }
}

/** UI and core calls must use the same language, including when Android changes it in Settings. */
internal object Messages {
    private val japanese by lazy {
        val request = JSONObject().put("op", "messages").put("platform", "android").put("language", "ja")
        val entries = JSONObject(call(request.toString())).getJSONObject("data")
        entries.keys().asSequence().associateWith { entries.getString(it) }
    }
    var preference by mutableStateOf("")
        private set
    var language by mutableStateOf("en")
        private set
    val locale: Locale get() = Locale.forLanguageTag(language)

    fun configure(context: Context) {
        val (pref, device) = if (Build.VERSION.SDK_INT >= 33) {
            val manager = context.getSystemService(LocaleManager::class.java)
            manager?.applicationLocales?.get(0)?.language to manager?.systemLocales?.get(0)?.language
        } else {
            context.getSharedPreferences("desk", 0).getString("language", null) to
                context.resources.configuration.locales[0]?.language
        }
        preference = pref?.takeIf { it == "en" || it == "ja" }.orEmpty()
        language = if ((preference.ifEmpty { device.orEmpty() }) == "ja") "ja" else "en"
    }

    fun select(context: Context, value: String) {
        if (Build.VERSION.SDK_INT >= 33) {
            context.getSystemService(LocaleManager::class.java)?.applicationLocales = LocaleList.forLanguageTags(value)
        } else {
            context.getSharedPreferences("desk", 0).edit().putString("language", value).apply()
        }
        // Choosing the current device language explicitly may not recreate the Activity.
        configure(context.applicationContext)
    }

    fun text(message: String): String = if (language == "ja") japanese[message] ?: message else message
}

private val placeholder = Regex("""\{(\d+)\}""")

internal fun tr(message: String, vararg args: Any?): String {
    val text = Messages.text(message)
    if (args.isEmpty()) return text
    return placeholder.replace(text) { args[it.groupValues[1].toInt()].toString() }
}

/** Keep system exception text, file paths and provider responses out of the UI. */
internal fun Throwable.forDisplay(fallback: String = "Couldn’t complete the operation."): String = when (this) {
    is SecurityException -> tr("Check access permissions.")
    is Unauthorized, is FolderConflict, is FolderSizeException -> message ?: tr(fallback)
    is IllegalStateException -> message?.takeUnless { it == "Check failed." || it == "Required value was null." }
        ?: tr(fallback)
    else -> tr(fallback)
}
