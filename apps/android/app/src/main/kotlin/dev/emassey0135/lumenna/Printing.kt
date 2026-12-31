package dev.emassey0135.lumenna

import android.content.Context
import android.os.Bundle
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.print.PageRange
import android.print.PrintAttributes
import android.print.PrintDocumentAdapter
import android.print.PrintManager
import android.webkit.WebView
import android.webkit.WebViewClient
import dev.emassey0135.lumenna.app.SaveFile

/** The page being printed, held while Android asks it for its sheets, and let go of when the print is done with. */
private var printing: WebView? = null

/**
 * Opens Android's print dialog on [page], a document of the core's that runs nothing: whether there is
 * anything here to print with. Laid out by the system's web view, which only a [context] of an activity's
 * may have print.
 */
internal fun printPage(context: Context, page: SaveFile): Boolean {
    val manager = context.getSystemService(PrintManager::class.java) ?: return false
    // A phone whose web view is being updated, or was taken out, has none to make.
    val web = runCatching { WebView(context) }.getOrNull() ?: return false
    val name = page.name.substringBeforeLast('.')
    web.settings.allowFileAccess = false
    web.webViewClient = object : WebViewClient() {
        override fun onPageFinished(view: WebView, url: String?) {
            manager.print(name, Letting(view.createPrintDocumentAdapter(name), view), PrintAttributes.Builder().build())
        }
    }
    printing = web
    web.loadDataWithBaseURL(null, page.bytes.decodeToString(), "text/html", "utf-8", null)
    return true
}

/** What prints [web], as [page] does, letting go of it once Android has finished, or the person has cancelled. */
private class Letting(private val page: PrintDocumentAdapter, private val web: WebView) : PrintDocumentAdapter() {
    override fun onStart() = page.onStart()

    override fun onLayout(
        old: PrintAttributes?,
        new: PrintAttributes,
        cancelled: CancellationSignal?,
        callback: LayoutResultCallback,
        extras: Bundle?,
    ) = page.onLayout(old, new, cancelled, callback, extras)

    override fun onWrite(
        pages: Array<out PageRange>,
        to: ParcelFileDescriptor,
        cancelled: CancellationSignal?,
        callback: WriteResultCallback,
    ) = page.onWrite(pages, to, cancelled, callback)

    override fun onFinish() {
        page.onFinish()
        if (printing === web) printing = null
        web.destroy()
    }
}
