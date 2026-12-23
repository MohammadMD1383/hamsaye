package org.hamsaye.app

import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import kotlin.concurrent.thread

/** Keeps the engine reachable while the app is not on screen. */
class EngineService : Service() {
    private var multicast: WifiManager.MulticastLock? = null
    private var wifi: WifiManager.WifiLock? = null
    private val net = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(n: Network) = Engine.nativeWake()
        override fun onLinkPropertiesChanged(n: Network, p: LinkProperties) = Engine.nativeWake()
    }

    override fun onBind(i: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        val n = NotificationCompat.Builder(this, "running")
            .setSmallIcon(R.drawable.ic_note)
            .setContentTitle(getString(R.string.running))
            .setContentIntent(Engine.openIntent(null))
            .setOngoing(true)
            .setSilent(true)
            .setPriority(NotificationCompat.PRIORITY_MIN)
            .build()
        val type = if (Build.VERSION.SDK_INT >= 29) ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE else 0
        ServiceCompat.startForeground(this, 1, n, type)

        val w = applicationContext.getSystemService(WifiManager::class.java)
        // without this lock Android drops the announcements other devices send
        multicast = w.createMulticastLock("hamsaye").apply { setReferenceCounted(false); acquire() }
        @Suppress("DEPRECATION")
        wifi = w.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "hamsaye").apply { setReferenceCounted(false); acquire() }

        val r = NetworkRequest.Builder().addTransportType(NetworkCapabilities.TRANSPORT_WIFI).addTransportType(NetworkCapabilities.TRANSPORT_ETHERNET)
            .removeCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET).build()
        getSystemService(ConnectivityManager::class.java).registerNetworkCallback(r, net)
        thread(name = "engine-start") {
            runCatching { Engine.start() }.onFailure { Log.e("Hamsaye", "start", it) }
        }
    }

    override fun onStartCommand(i: Intent?, flags: Int, id: Int) = START_STICKY

    override fun onDestroy() {
        runCatching { getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(net) }
        multicast?.release()
        wifi?.release()
        super.onDestroy()
    }

    companion object {
        fun start(c: Context) = runCatching { ContextCompat.startForegroundService(c, Intent(c, EngineService::class.java)) }
            .onFailure { Log.w("Hamsaye", "service: $it") }
    }
}

class BootReceiver : BroadcastReceiver() {
    override fun onReceive(c: Context, i: Intent) {
        EngineService.start(c)
    }
}
