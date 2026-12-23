package org.hamsaye.app

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.ContentValues
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.os.PowerManager
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.os.SystemClock
import android.provider.Settings
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.webkit.CookieManager
import android.webkit.PermissionRequest
import android.webkit.RenderProcessGoneDetail
import android.webkit.URLUtil
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout
import android.widget.Toast
import android.window.OnBackInvokedDispatcher
import androidx.core.content.IntentCompat
import androidx.core.net.toUri
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import kotlin.concurrent.thread

/** One full-screen web view onto the engine's interface, plus what only Android can do for it. */
class MainActivity : Activity() {
    private lateinit var root: FrameLayout
    private var web: WebView? = null
    private var base = ""
    private var deaths = 0
    private var lastDeath = 0L
    private var files: ValueCallback<Array<Uri>>? = null
    private var asking: PermissionRequest? = null
    private var pending: (() -> Unit)? = null

    override fun onCreate(saved: Bundle?) {
        super.onCreate(saved)
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        root = FrameLayout(this).apply { setBackgroundColor(getColor(R.color.ground)) }
        setContentView(root)
        ViewCompat.setOnApplyWindowInsetsListener(root) { v, i ->
            val b = i.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout() or WindowInsetsCompat.Type.ime())
            v.setPadding(b.left, b.top, b.right, b.bottom)
            WindowInsetsCompat.CONSUMED
        }
        if (Build.VERSION.SDK_INT >= 33) onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT) { back() }
        EngineService.start(this)
        handle(intent)
        load()
    }

    private fun load() = thread {
        val r = runCatching { Engine.start() }
        runOnUiThread {
            if (isDestroyed) return@runOnUiThread
            r.onSuccess { url ->
                base = url.toUri().let { "${it.scheme}://${it.authority}/" }
                show(url)
                welcome()
            }.onFailure { Toast.makeText(this, "${getString(R.string.failed)}: ${it.message}", Toast.LENGTH_LONG).show() }
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    private fun show(url: String) {
        web?.let { root.removeView(it); it.destroy() }
        val w = WebView(this)
        web = w
        w.setBackgroundColor(Color.TRANSPARENT)
        w.overScrollMode = View.OVER_SCROLL_NEVER
        w.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            mediaPlaybackRequiresUserGesture = false
            allowFileAccess = false
            allowContentAccess = false
            setSupportZoom(false)
            textZoom = 100
        }
        w.webViewClient = object : WebViewClient() {
            override fun shouldOverrideUrlLoading(v: WebView, r: WebResourceRequest): Boolean {
                if (r.url.toString().startsWith(base)) return false
                if (r.url.scheme in setOf("http", "https", "mailto", "tel")) runCatching { startActivity(Intent(Intent.ACTION_VIEW, r.url)) }
                return true
            }
            override fun onPageFinished(v: WebView, u: String) { pending?.invoke() }
            override fun onRenderProcessGone(v: WebView, d: RenderProcessGoneDetail): Boolean {
                // usually Android took the memory back; the engine still has everything.
                // A web view that keeps crashing is broken, and trying forever would only drain the battery.
                val now = SystemClock.elapsedRealtime()
                deaths = if (now - lastDeath < 60_000) deaths + 1 else 1
                lastDeath = now
                if (deaths < 4) return true.also { show(url) }
                root.removeView(v)
                v.destroy()
                web = null
                Toast.makeText(this@MainActivity, R.string.webview, Toast.LENGTH_LONG).show()
                return true
            }
        }
        w.webChromeClient = object : WebChromeClient() {
            override fun onPermissionRequest(r: PermissionRequest) {
                val need = r.resources.mapNotNull {
                    when (it) {
                        PermissionRequest.RESOURCE_AUDIO_CAPTURE -> Manifest.permission.RECORD_AUDIO
                        PermissionRequest.RESOURCE_VIDEO_CAPTURE -> Manifest.permission.CAMERA
                        else -> null
                    }
                }
                if (need.all(::has)) return grant(r)
                asking = r
                requestPermissions(need.toTypedArray(), MEDIA)
            }
            override fun onShowFileChooser(v: WebView, cb: ValueCallback<Array<Uri>>, p: FileChooserParams): Boolean {
                files?.onReceiveValue(null)
                files = cb
                val types = p.acceptTypes.filter { it.contains('/') }.toTypedArray()
                val i = Intent(Intent.ACTION_GET_CONTENT).addCategory(Intent.CATEGORY_OPENABLE).setType(types.singleOrNull() ?: "*/*")
                    .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, p.mode == FileChooserParams.MODE_OPEN_MULTIPLE)
                if (types.size > 1) i.putExtra(Intent.EXTRA_MIME_TYPES, types)
                return runCatching { startActivityForResult(i, FILES); true }.getOrElse { files = null; false }
            }
        }
        w.setDownloadListener { u, _, disposition, mime, _ -> save(u, URLUtil.guessFileName(u, disposition, mime), mime) }
        root.addView(w, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        w.loadUrl(url)
    }

    private fun has(p: String) = checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED
    private fun grant(r: PermissionRequest) {
        val ok = r.resources.filter {
            (it == PermissionRequest.RESOURCE_AUDIO_CAPTURE && has(Manifest.permission.RECORD_AUDIO)) || (it == PermissionRequest.RESOURCE_VIDEO_CAPTURE && has(Manifest.permission.CAMERA))
        }
        if (r.origin.toString().startsWith(base.trimEnd('/')) && ok.isNotEmpty()) r.grant(ok.toTypedArray()) else r.deny()
    }

    override fun onRequestPermissionsResult(code: Int, p: Array<out String>, g: IntArray) {
        if (code == MEDIA) { asking?.let(::grant); asking = null }
        if (code == NOTES) battery()
    }

    @Deprecated("plain Activity")
    override fun onActivityResult(code: Int, result: Int, data: Intent?) {
        if (code != FILES) return
        val c = data?.clipData
        val l = when {
            result != RESULT_OK -> null
            c != null -> Array(c.itemCount) { c.getItemAt(it).uri }
            else -> data?.data?.let { arrayOf(it) }
        }
        files?.onReceiveValue(l)
        files = null
    }

    /** First start: ask for notifications, then for permission to stay connected in the background. */
    private fun welcome() {
        if (Build.VERSION.SDK_INT >= 33 && !has(Manifest.permission.POST_NOTIFICATIONS)) requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), NOTES) else battery()
    }
    @SuppressLint("BatteryLife") // a messenger without a push server has to stay reachable itself
    private fun battery() {
        val s = getPreferences(MODE_PRIVATE)
        if (s.getBoolean("asked", false) || getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName)) return
        // not on the very first start: the person has not even seen the app yet
        if (!s.getBoolean("seen", false)) return s.edit().putBoolean("seen", true).apply()
        s.edit().putBoolean("asked", true).apply()
        runCatching { startActivity(Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, "package:$packageName".toUri())) }
    }

    override fun onNewIntent(i: Intent) {
        super.onNewIntent(i)
        handle(i)
    }

    private fun handle(i: Intent) {
        val chat = i.getStringExtra("chat")
        if (chat != null) {
            Engine.clear(chat)
            whenReady("hamsayeOpen(${JSONObject.quote(chat)})")
        }
        val shared = when (i.action) {
            Intent.ACTION_SEND -> listOfNotNull(IntentCompat.getParcelableExtra(i, Intent.EXTRA_STREAM, Uri::class.java))
            Intent.ACTION_SEND_MULTIPLE -> IntentCompat.getParcelableArrayListExtra(i, Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
            else -> return
        }
        val text = i.getStringExtra(Intent.EXTRA_TEXT).orEmpty()
        i.action = null
        thread {
            runCatching { Engine.start() }
            val refs = JSONArray()
            shared.forEach { u -> runCatching { copy(u)?.let { (f, n) -> Engine.nativeAdd(f.path, n)?.let { r -> refs.put(JSONObject(r)) } } } }
            val o = JSONObject().put("text", text).put("files", refs)
            runOnUiThread { if (refs.length() > 0 || text.isNotEmpty()) whenReady("hamsayeShare($o)") }
        }
    }

    /** What another app shares can only be read now, so it is copied into the app. */
    private fun copy(u: Uri): Pair<File, String>? {
        val name = contentResolver.query(u, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null } ?: u.lastPathSegment ?: "file"
        val dir = File(filesDir, "shared/${System.nanoTime()}").apply { mkdirs() }
        val f = File(dir, name.replace('/', '_'))
        contentResolver.openInputStream(u)?.use { a -> f.outputStream().use { a.copyTo(it, 1 shl 20) } } ?: return null
        return f to name
    }

    /** Runs [js] as soon as the page answers true to it; the page may still be loading. */
    private fun whenReady(js: String, tries: Int = 60) {
        val w = web
        if (isDestroyed || tries == 0) return
        val again = { root.postDelayed({ whenReady(js, tries - 1) }, 250); Unit }
        if (w == null) return again()
        w.evaluateJavascript("(function(){try{return $js===true}catch(e){return false}})()") { if (it != "true") again() }
    }

    private fun save(url: String, name: String, mime: String) = thread {
        val r = runCatching {
            val c = URL(url).openConnection() as HttpURLConnection
            c.setRequestProperty("Cookie", CookieManager.getInstance().getCookie(url))
            c.inputStream.use { from ->
                if (Build.VERSION.SDK_INT >= 29) {
                    val v = ContentValues().apply { put(MediaStore.Downloads.DISPLAY_NAME, name); put(MediaStore.Downloads.MIME_TYPE, mime); put(MediaStore.Downloads.IS_PENDING, 1) }
                    val u = contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, v)!!
                    contentResolver.openOutputStream(u)!!.use { from.copyTo(it, 1 shl 20) }
                    v.clear(); v.put(MediaStore.Downloads.IS_PENDING, 0)
                    contentResolver.update(u, v, null, null)
                } else {
                    File(getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS), name).outputStream().use { from.copyTo(it, 1 shl 20) }
                }
            }
        }
        runOnUiThread { Toast.makeText(this, if (r.isSuccess) "✓ $name" else "✗ $name", Toast.LENGTH_SHORT).show() }
    }

    override fun onResume() {
        super.onResume()
        web?.onResume()
        thread { Engine.nativeWake() }
    }
    override fun onPause() {
        web?.onPause()
        super.onPause()
    }

    @SuppressLint("GestureBackNavigation") // Android 13 and later call back() through the dispatcher set up in onCreate
    @Deprecated("plain Activity")
    override fun onBackPressed() = back()

    private fun back() {
        val w = web ?: return finish()
        w.evaluateJavascript("(window.hamsayeBack?hamsayeBack():false)") { if (it != "true") moveTaskToBack(true) }
    }

    override fun onDestroy() {
        files?.onReceiveValue(null)
        web?.let { root.removeView(it); it.destroy() }
        web = null
        super.onDestroy()
    }

    private companion object { const val FILES = 1; const val MEDIA = 2; const val NOTES = 3 }
}
