package io.github.gh0stet.music_app

import android.Manifest
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.MediaStore
import android.provider.Settings
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import com.google.common.util.concurrent.ListenableFuture
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.EventChannel
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import io.flutter.plugin.common.StandardMethodCodec
import java.util.concurrent.Executors

class MainActivity : FlutterActivity() {
    private val main = Handler(Looper.getMainLooper())
    private val background = Executors.newSingleThreadExecutor()
    private var permissionResult: MethodChannel.Result? = null
    private var scanResult: MethodChannel.Result? = null

    /** Scanned while Android replaced this activity, so nobody was there to take it. */
    private var missedCode: String? = null
    private val multicast by lazy { MulticastLock(this) }

    /** Keeps the service alive while the app is open. Commands go to the service directly. */
    private var connection: ListenableFuture<MediaController>? = null

    /** What this activity gave to the service. */
    private var onState: ((Map<String, Any?>) -> Unit)? = null

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        val messenger = flutterEngine.dartExecutor.binaryMessenger
        MethodChannel(messenger, "music_app/platform").setMethodCallHandler(::onPlatformCall)
        // A queue can hold thousands of tracks. Unpack it in the background, act on the main thread.
        MethodChannel(
            messenger,
            "music_app/player",
            StandardMethodCodec.INSTANCE,
            messenger.makeBackgroundTaskQueue(),
        ).setMethodCallHandler { call, result -> main.post { onPlayerCall(call, result) } }
        EventChannel(messenger, "music_app/player_events").setStreamHandler(
            object : EventChannel.StreamHandler {
                override fun onListen(arguments: Any?, events: EventChannel.EventSink) {
                    onState = events::success
                    PlaybackService.onState = onState
                    withService { it.publish() }
                }

                override fun onCancel(arguments: Any?) = stopListening()
            },
        )
    }

    override fun cleanUpFlutterEngine(flutterEngine: FlutterEngine) {
        stopListening()
        connection?.let(MediaController::releaseFuture)
        connection = null
        super.cleanUpFlutterEngine(flutterEngine)
    }

    /**
     * After a swipe and a quick return, Android can destroy this activity when the next one already
     * runs. That one must go on listening.
     */
    private fun stopListening() {
        if (PlaybackService.onState === onState) PlaybackService.onState = null
        onState = null
    }

    override fun onStart() {
        super.onStart()
        multicast.acquire()
    }

    override fun onStop() {
        multicast.release()
        super.onStop()
    }

    override fun onDestroy() {
        background.shutdown()
        super.onDestroy()
    }

    /** Runs [action] once the service is up, starting it if needed. */
    private fun withService(action: (PlaybackService) -> Unit) {
        val future = connection ?: MediaController.Builder(
            this,
            SessionToken(this, ComponentName(this, PlaybackService::class.java)),
        ).buildAsync().also { connection = it }
        future.addListener({ PlaybackService.instance?.let(action) }, mainExecutor)
    }

    private fun onPlayerCall(call: MethodCall, result: MethodChannel.Result) = withService { service ->
        when (call.method) {
            "setQueue" -> {
                service.levelling.mode = call.argument("levelling")!!
                service.queue.play(
                    Tracks(
                        ids = call.argument("ids")!!,
                        paths = call.argument("paths")!!,
                        titles = call.argument("titles")!!,
                        artists = call.argument("artists")!!,
                        covers = call.argument("covers")!!,
                        trackGains = call.argument("trackGains")!!,
                        albumGains = call.argument("albumGains")!!,
                    ),
                    index = call.argument("index")!!,
                )
            }
            "setLevelling" -> service.levelling.mode = call.arguments as String
            "jumpTo" -> service.queue.jumpTo(call.arguments as Int)
            "queue" -> return@withService result.success(service.queue.current())
            "toggle" -> service.toggle()
            "pause" -> service.player.pause()
            "next" -> service.player.seekToNext()
            "previous" -> service.player.seekToPrevious()
            "playsRecorded" -> service.plays.recorded(call.arguments as Int)
            "seek" -> service.player.seekTo((call.arguments as Number).toLong())
            else -> return@withService result.notImplemented()
        }
        result.success(null)
    }

    private fun onPlatformCall(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "dataDir" -> result.success(filesDir.path)
            "requestAudioPermission" -> requestAudioPermission(result)
            "audioFiles" -> background.execute {
                val files = runCatching(::audioFiles)
                main.post {
                    files.fold(result::success) { result.error("media_store", it.message, null) }
                }
            }
            "deviceName" -> result.success(deviceName())
            "scanCode" -> scanCode(result)
            "missedCode" -> {
                result.success(missedCode)
                missedCode = null
            }
            "keepDownloading" -> {
                askForNotifications()
                DownloadService.start(this)
                result.success(null)
            }
            else -> result.notImplemented()
        }
    }

    private fun deviceName(): String {
        val chosen = if (Build.VERSION.SDK_INT >= 25) {
            Settings.Global.getString(contentResolver, Settings.Global.DEVICE_NAME)
        } else {
            null
        }
        return chosen?.takeIf(String::isNotBlank) ?: Build.MODEL
    }

    private fun scanCode(result: MethodChannel.Result) {
        scanResult?.success(null)
        scanResult = result
        @Suppress("DEPRECATION") // The replacement needs another kind of activity.
        startActivityForResult(Intent(this, ScanActivity::class.java), SCAN)
    }

    override fun onActivityResult(code: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(code, resultCode, data)
        if (code != SCAN) return
        val error = data?.getStringExtra(ScanActivity.ERROR)
        val found = data?.getStringExtra(ScanActivity.CODE)
        when {
            scanResult == null -> missedCode = found
            error != null -> scanResult?.error("camera", error, null)
            else -> scanResult?.success(found)
        }
        scanResult = null
    }

    /** Only for the progress of downloads. They work without it. */
    private fun askForNotifications() {
        val permission = Manifest.permission.POST_NOTIFICATIONS
        if (Build.VERSION.SDK_INT >= 33 &&
            checkSelfPermission(permission) != PackageManager.PERMISSION_GRANTED
        ) {
            requestPermissions(arrayOf(permission), NOTIFICATION_PERMISSION)
        }
    }

    private fun requestAudioPermission(result: MethodChannel.Result) {
        val permission = if (Build.VERSION.SDK_INT >= 33) {
            Manifest.permission.READ_MEDIA_AUDIO
        } else {
            Manifest.permission.READ_EXTERNAL_STORAGE
        }
        if (checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED) {
            return result.success(true)
        }
        // A second request while the dialog is open would lose the first reply.
        permissionResult?.success(false)
        permissionResult = result
        requestPermissions(arrayOf(permission), AUDIO_PERMISSION)
    }

    override fun onRequestPermissionsResult(code: Int, permissions: Array<String>, grants: IntArray) {
        super.onRequestPermissionsResult(code, permissions, grants)
        if (code != AUDIO_PERMISSION) return
        permissionResult?.success(grants.firstOrNull() == PackageManager.PERMISSION_GRANTED)
        permissionResult = null
    }

    private fun audioFiles(): List<String> {
        val volume = if (Build.VERSION.SDK_INT >= 29) MediaStore.VOLUME_EXTERNAL else "external"
        // Deprecated for opening files, but still the only way to get a path for the Rust core.
        @Suppress("DEPRECATION")
        val pathColumn = MediaStore.Audio.Media.DATA
        return contentResolver.query(
            MediaStore.Audio.Media.getContentUri(volume),
            arrayOf(pathColumn),
            "${MediaStore.Audio.Media.IS_MUSIC} != 0",
            null,
            null,
        ).use { cursor ->
            checkNotNull(cursor) { "The media index did not answer" }
            buildList(cursor.count) { while (cursor.moveToNext()) cursor.getString(0)?.let(::add) }
        }
    }

    private companion object {
        const val AUDIO_PERMISSION = 1
        const val NOTIFICATION_PERMISSION = 2
        const val SCAN = 3
    }
}
