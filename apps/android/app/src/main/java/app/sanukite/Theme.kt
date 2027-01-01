package app.sanukite

import android.app.UiModeManager
import android.content.Context
import android.os.Build
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Check
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

/* The colours of every client: jade on a warm page or on dark slate. Text has a contrast of 4.5:1 or more
 * on each of its grounds, and borders of controls have 3:1. */

/** The button that makes a note is the same on light and dark pages. */
internal val CreateFill = Color(0xFFA1F3CD)
internal val CreateInk = Color(0xFF132421)

private val light = lightColorScheme(
    primary = Color(0xFF057253), onPrimary = Color.White,
    primaryContainer = Color(0xFFDDF3EA), onPrimaryContainer = Color(0xFF1F2322),
    secondary = Color(0xFF5F6F6A), onSecondary = Color.White,
    secondaryContainer = Color(0xFFDDF3EA), onSecondaryContainer = Color(0xFF1F2322),
    surface = Color(0xFFFFFEFC), onSurface = Color(0xFF1F2322), onSurfaceVariant = Color(0xFF665E5C),
    surfaceContainerLow = Color(0xFFFBFAF7), surfaceContainer = Color(0xFFF7F6F2),
    surfaceContainerHigh = Color(0xFFF1EFEA), surfaceContainerHighest = Color(0xFFECE9E4),
    outline = Color(0xFF857C79), outlineVariant = Color(0xFFECE9E4),
    background = Color(0xFFFFFEFC), onBackground = Color(0xFF1F2322), error = Color(0xFFB3261E)
)
private val dark = darkColorScheme(
    primary = Color(0xFF7AE0BA), onPrimary = Color(0xFF132421),
    primaryContainer = Color(0xFF26433A), onPrimaryContainer = Color(0xFFE6EBE9),
    secondary = Color(0xFFA4B9B4), onSecondary = Color(0xFF132421),
    secondaryContainer = Color(0xFF26433A), onSecondaryContainer = Color(0xFFE6EBE9),
    surface = Color(0xFF1A1E21), onSurface = Color(0xFFE6EBE9), onSurfaceVariant = Color(0xFFB1BBB8),
    surfaceContainerLow = Color(0xFF1D2226), surfaceContainer = Color(0xFF20262A),
    surfaceContainerHigh = Color(0xFF272E32), surfaceContainerHighest = Color(0xFF2E363A),
    outline = Color(0xFF87928F), outlineVariant = Color(0xFF333B3F),
    background = Color(0xFF1A1E21), onBackground = Color(0xFFE6EBE9), error = Color(0xFFFFB4AB)
)
/** The list beside the text is dark in both themes. */
private val sidebar = darkColorScheme(
    primary = Color(0xFF7AE0BA), onPrimary = Color(0xFF132421),
    primaryContainer = Color(0xFF31524A), onPrimaryContainer = Color(0xFFDBE9E5),
    secondaryContainer = Color(0xFF31524A), onSecondaryContainer = Color(0xFFDBE9E5),
    surface = Color(0xFF182322), onSurface = Color(0xFFDBE9E5), onSurfaceVariant = Color(0xFFA4B9B4),
    surfaceContainer = Color(0xFF22332F), surfaceContainerHigh = Color(0xFF22332F), surfaceContainerHighest = Color(0xFF22332F),
    outline = Color(0xFF6F8A83), outlineVariant = Color(0xFF31524A),
    background = Color(0xFF182322), onBackground = Color(0xFFDBE9E5), error = Color(0xFFFFB4AB)
)

/** For people who asked the system for more contrast. */
private fun ColorScheme.stronger() = copy(onSurfaceVariant = onSurface, outline = onSurfaceVariant, outlineVariant = outline)

@Composable
internal fun AppTheme(darkPage: Boolean, strong: Boolean, content: @Composable () -> Unit) {
    val colors = if (darkPage) dark else light
    MaterialTheme(colorScheme = if (strong) colors.stronger() else colors, content = content)
}

@Composable
internal fun SidebarTheme(strong: Boolean, content: @Composable () -> Unit) =
    MaterialTheme(colorScheme = if (strong) sidebar.stronger() else sidebar, content = content)

/** Android has this choice from version 14 on. Its values go from 0 for the usual look to 1. */
internal fun wantsContrast(context: Context) = Build.VERSION.SDK_INT >= 34 &&
    (context.getSystemService(UiModeManager::class.java)?.contrast ?: 0f) >= .5f

/** A choice whose border can be seen, and that shows with a mark as well that it is chosen. */
@Composable
internal fun Chip(selected: Boolean, choose: () -> Unit, label: String, modifier: Modifier = Modifier) =
    FilterChip(selected, choose, label = { Text(label) }, modifier = modifier,
        leadingIcon = if (selected) ({ Icon(Icons.Default.Check, null, Modifier.size(18.dp)) }) else null,
        border = if (selected) null else BorderStroke(1.dp, MaterialTheme.colorScheme.outline))
