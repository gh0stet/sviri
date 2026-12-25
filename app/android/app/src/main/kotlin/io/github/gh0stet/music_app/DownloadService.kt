package io.github.gh0stet.music_app

import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.util.Log
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat

/**
 * Keeps the phone awake while songs download or are copied to the computer, and shows how far they
 * are. The transfer itself runs in Rust. This only asks it how it is going, and ends when it has.
 */
class DownloadService : Service() {
    private val main = Handler(Looper.getMainLooper())
    private val notifications by lazy { getSystemService(NotificationManager::class.java) }
    private val multicast by lazy { MulticastLock(this) }
    private val cpu by lazy {
        getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "music_app:download")
    }

    // Newer Android versions treat this as another mode, but there is no better one to ask for.
    @Suppress("DEPRECATION")
    private val wifi by lazy {
        applicationContext.getSystemService(WifiManager::class.java)
            .createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "music_app:download")
    }
    private var idleChecks = 0

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        NotificationManagerCompat.from(this).createNotificationChannel(
            NotificationChannelCompat.Builder(CHANNEL, NotificationManagerCompat.IMPORTANCE_LOW)
                .setName(getString(R.string.downloads))
                .build(),
        )
        cpu.acquire()
        wifi.acquire()
        multicast.acquire()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        ServiceCompat.startForeground(
            this,
            NOTIFICATION,
            notification(),
            ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
        )
        if (intent?.action == CANCEL) Downloads.cancel()
        idleChecks = 0
        main.removeCallbacks(check)
        main.post(check)
        return START_NOT_STICKY
    }

    private val check = object : Runnable {
        override fun run() {
            // One idle moment is normal when the list of downloads changes.
            idleChecks = if (Downloads.left() == 0) idleChecks + 1 else 0
            if (idleChecks > 2) return stopSelf()
            if (idleChecks == 0) notifications.notify(NOTIFICATION, notification())
            main.postDelayed(this, 1000)
        }
    }

    /** Android ends such a service after six hours in the background. */
    override fun onTimeout(startId: Int, type: Int) {
        Downloads.pause()
        stopSelf()
    }

    override fun onDestroy() {
        main.removeCallbacks(check)
        multicast.release()
        wifi.release()
        cpu.release()
        super.onDestroy()
    }

    private fun notification(): Notification {
        val left = Downloads.left()
        val openApp = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val cancel = PendingIntent.getService(
            this,
            0,
            Intent(this, DownloadService::class.java).setAction(CANCEL),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val (icon, title) = when {
            Downloads.waiting() -> android.R.drawable.stat_sys_download to R.string.waiting
            Downloads.onlyUploads() -> android.R.drawable.stat_sys_upload to R.string.copying
            else -> android.R.drawable.stat_sys_download to R.string.downloading
        }
        return NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(icon)
            .setContentTitle(getString(title))
            .setContentText(resources.getQuantityString(R.plurals.songs_left, left, left))
            .setProgress(100, Downloads.percent(), false)
            .setContentIntent(openApp)
            .addAction(0, getString(R.string.cancel), cancel)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .build()
    }

    companion object {
        private const val CHANNEL = "downloads"
        private const val NOTIFICATION = 2001
        private const val CANCEL = "cancel"

        fun start(context: Context) {
            try {
                ContextCompat.startForegroundService(
                    context,
                    Intent(context, DownloadService::class.java),
                )
            } catch (e: IllegalStateException) {
                // Not allowed from the background. Downloads then go on for as long as Android lets
                // the app run, and continue when it is opened again.
                Log.w("DownloadService", "Downloads can stop when the screen is off", e)
            }
        }
    }
}
