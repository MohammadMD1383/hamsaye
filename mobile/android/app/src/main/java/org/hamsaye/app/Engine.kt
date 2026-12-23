package org.hamsaye.app

import android.annotation.SuppressLint
import android.app.Application
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Environment
import android.provider.Settings
import android.util.Log
import android.webkit.MimeTypeMap
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.FileProvider
import java.io.File

class App : Application() {
    override fun onCreate() {
        super.onCreate()
        Engine.app = this
        val m = getSystemService(NotificationManager::class.java)
        m.createNotificationChannel(NotificationChannel("messages", getString(R.string.ch_messages), NotificationManager.IMPORTANCE_HIGH))
        m.createNotificationChannel(NotificationChannel("running", getString(R.string.ch_running), NotificationManager.IMPORTANCE_MIN))
    }
}

/** The bridge to the Rust engine. The engine calls [notify] and [open] by name. */
@SuppressLint("StaticFieldLeak") // the application object lives as long as the process
object Engine {
    lateinit var app: Context
    private const val TAG = "Hamsaye"

    init { System.loadLibrary("hamsaye_mobile") }

    @JvmStatic private external fun nativeStart(data: String, downloads: String, name: String, locale: String): String
    @JvmStatic external fun nativeStop()
    @JvmStatic external fun nativeOpenChat(chat: String)
    @JvmStatic external fun nativeWake()
    /** Registers a file with the engine and returns its reference as JSON, or null. */
    @JvmStatic external fun nativeAdd(path: String, name: String): String?

    /** Starts the engine if it is not running and returns the address of its interface. Not for the main thread. */
    @Synchronized
    fun start(): String {
        val name = Settings.Global.getString(app.contentResolver, Settings.Global.DEVICE_NAME) ?: Build.MODEL
        val downloads = app.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: File(app.filesDir, "downloads")
        return nativeStart(File(app.filesDir, "engine").path, downloads.path, name, app.resources.configuration.locales[0].toLanguageTag())
    }

    fun openIntent(chat: String?): PendingIntent {
        val i = Intent(app, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
        if (chat != null) i.setAction("chat:$chat").putExtra("chat", chat)
        return PendingIntent.getActivity(app, 0, i, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
    }

    @JvmStatic
    fun notify(title: String, body: String, chat: String): Boolean {
        val n = NotificationCompat.Builder(app, "messages")
            .setSmallIcon(R.drawable.ic_note)
            .setColor(app.getColor(R.color.brand))
            .setContentTitle(title)
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setContentIntent(openIntent(chat))
            .setCategory(Notification.CATEGORY_MESSAGE)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setAutoCancel(true)
            .build()
        return try {
            NotificationManagerCompat.from(app).notify(chat, 1, n)
            true
        } catch (e: SecurityException) {
            false // the person said no to notifications
        }
    }

    fun clear(chat: String) = NotificationManagerCompat.from(app).cancel(chat, 1)

    @JvmStatic
    fun open(path: String): Boolean {
        val f = File(path)
        return try {
            val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(f.extension.lowercase()) ?: "*/*"
            val uri = FileProvider.getUriForFile(app, "org.hamsaye.app.files", f)
            val view = Intent(Intent.ACTION_VIEW).setDataAndType(uri, type).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            app.startActivity(Intent.createChooser(view, f.name).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            true
        } catch (e: Exception) {
            Log.w(TAG, "open: $e")
            false
        }
    }
}
