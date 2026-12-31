package app.sanukite

import android.content.ClipData
import android.content.Intent
import android.graphics.Bitmap
import android.util.Base64
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.Locale

/** A note as PDF, in the cache until the person says where it goes. */
class PdfFile(val name: String, val file: File, val pages: Int, val missing: List<String>, val unknown: String)

/** The core writes the PDF. [picture] reads what only the codecs of Android can read. */
internal fun Bridge.exportPdf(path: String, text: String?, font: String, code: String, cache: File,
                              picture: (String) -> Bitmap?): PdfFile {
    val base = buildList<Pair<String, Any>> {
        add("path" to path)
        if (text != null) add("text" to text)
        if (font.isNotBlank()) add("font" to font)
        if (code.isNotBlank()) add("codeFont" to code)
        if (Locale.getDefault().country in setOf("US", "CA", "MX")) add("paper" to "letter")
    }
    var made = obj("exportPdf", *base.toTypedArray())
    val pictures = made.getJSONArray("missing").strings().mapNotNull { target ->
        val bitmap = runCatching { picture(target) }.getOrNull() ?: return@mapNotNull null
        val png = ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        JSONObject().put("target", target).put("base64", Base64.encodeToString(png.toByteArray(), Base64.NO_WRAP))
    }
    if (pictures.isNotEmpty()) made = obj("exportPdf", *base.toTypedArray(), "pictures" to JSONArray(pictures))
    // Only the last one is kept, in a folder that no other file of the app is in.
    val folder = File(cache, "pdf").apply { deleteRecursively(); mkdirs() }
    val file = File(folder, made.getString("name"))
    file.writeBytes(Base64.decode(made.getString("pdf"), Base64.DEFAULT))
    return PdfFile(file.name, file, made.getInt("pages"), made.getJSONArray("missing").strings(), made.getString("unknown"))
}

/** Asks where a finished PDF goes: a file, or another app such as mail or a printer. */
@Composable internal fun PdfReady(d: Desk) {
    val pdf = d.pdf ?: return
    val context = LocalContext.current
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/pdf")) {
        if (it != null) d.savePdf(pdf, it)
    }
    AlertDialog(onDismissRequest = { d.pdf = null }, title = { Text(pdf.name) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(tr("Pages: {0}", pdf.pages))
                if (pdf.missing.isNotEmpty()) Text(tr("Not in the PDF: {0}", pdf.missing.joinToString(", ")))
                if (pdf.unknown.isNotEmpty()) Text(tr("No font on this device has some of the characters."))
            }
        },
        confirmButton = { TextButton({ save.launch(pdf.name) }) { Text(tr("Save")) } },
        dismissButton = {
            Row(Modifier) {
                TextButton({
                    // The other app may read this single file, nothing else of the Vault.
                    val shared = runCatching {
                        val uri = FileProvider.getUriForFile(context, context.packageName + ".attachments", pdf.file)
                        val send = Intent(Intent.ACTION_SEND).setType("application/pdf").putExtra(Intent.EXTRA_STREAM, uri)
                            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                        send.clipData = ClipData.newRawUri(pdf.name, uri)
                        context.startActivity(Intent.createChooser(send, pdf.name))
                    }
                    if (shared.isFailure) d.problem = tr("No app can open this file type.")
                }) { Text(tr("Share")) }
                TextButton({ d.pdf = null }) { Text(tr("Close")) }
            }
        })
}
