package io.github.gh0stet.music_app

import android.Manifest
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.view.KeyEvent
import androidx.media3.common.Player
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
    private var writeResult: MethodChannel.Result? = null
    private val songs by lazy { SongFiles(this) }

    /** Scanned while Android replaced this activity, so nobody was there to take it. */
    private var missedCode: String? = null
    private val multicast by lazy { MulticastLock(this) }

    /** Keeps the service alive while the app is open. Commands go to the service directly. */
    private var connection: ListenableFuture<MediaController>? = null

    private var platform: MethodChannel? = null

    /** What this activity gave to the service. */
    private var onState: ((Map<String, Any?>) -> Unit)? = null

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        val messenger = flutterEngine.dartExecutor.binaryMessenger
        platform = MethodChannel(messenger, "music_app/platform")
        platform?.setMethodCallHandler(::onPlatformCall)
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

    /**
     * While this activity is on screen, the volume keys are for the computer if the app controls that.
     * Everywhere else Android gives them to the phone.
     */
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        val steps = when (event.keyCode) {
            KeyEvent.KEYCODE_VOLUME_UP -> 1
            KeyEvent.KEYCODE_VOLUME_DOWN -> -1
            else -> 0
        }
        if (steps == 0 || PlaybackService.instance?.controlsComputer != true) {
            return super.dispatchKeyEvent(event)
        }
        if (event.action == KeyEvent.ACTION_DOWN) platform?.invokeMethod("volumeKey", steps)
        return true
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
                    tracks(call),
                    index = call.argument("index")!!,
                    source = call.argument<String>("source").orEmpty(),
                    unshuffled = call.argument("unshuffled"),
                    positionMs = call.argument<Number>("positionMs")?.toLong() ?: 0,
                    playing = call.argument("playing") ?: true,
                    ready = call.argument("ready") ?: true,
                )
            }
            "changeQueue" ->
                service.queue.change(tracks(call), call.argument("index")!!, call.argument("unshuffled"))
            "repeat" -> {
                service.queue.repeat = when (call.arguments as String) {
                    "all" -> Player.REPEAT_MODE_ALL
                    "one" -> Player.REPEAT_MODE_ONE
                    else -> Player.REPEAT_MODE_OFF
                }
                service.publish()
            }
            "refreshOutputs" -> service.outputs.refresh()
            "useOutput" -> service.outputs.use(call.arguments as Int)
            "volume" -> service.setVolume((call.arguments as Number).toDouble())
            "updateTracks" -> service.queue.update(tracks(call))
            "setLevelling" -> service.levelling.mode = call.arguments as String
            "jumpTo" -> service.queue.jumpTo(call.arguments as Int)
            "queue" -> return@withService result.success(service.queue.current())
            "lastQueue" -> return@withService result.success(service.lastQueue.read())
            "toggle" -> service.toggle()
            "pause" -> service.player.pause()
            "next" -> service.queue.next()
            "previous" -> service.player.seekToPrevious()
            "playsRecorded" -> service.plays.recorded(call.arguments as Int)
            "seek" -> service.player.seekTo((call.arguments as Number).toLong())
            else -> return@withService result.notImplemented()
        }
        if (call.method == "changeQueue") service.publish()
        result.success(null)
    }

    private fun tracks(call: MethodCall) = Tracks(
        ids = call.argument("ids")!!,
        paths = call.argument("paths")!!,
        titles = call.argument("titles")!!,
        artists = call.argument("artists")!!,
        covers = call.argument("covers")!!,
        trackGains = call.argument("trackGains")!!,
        albumGains = call.argument("albumGains")!!,
    )

    private fun onPlatformCall(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "openBluetooth" -> {
                startActivity(Intent(Settings.ACTION_BLUETOOTH_SETTINGS))
                result.success(null)
            }
            "openAppSettings" -> {
                startActivity(
                    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)),
                )
                result.success(null)
            }
            "dataDir" -> result.success(filesDir.path)
            "requestAudioPermission" -> requestAudioPermission(result)
            "audioFiles" -> inBackground(result) { songs.paths() }
            "requestWriteAccess" -> requestWriteAccess(call.arguments<List<String>>()!!, result)
            "openSong" -> {
                val path = call.arguments<String>()!!
                PlaybackService.instance?.letGoOf(path)
                inBackground(result) { songs.open(path) }
            }
            "closeSong" -> background.execute {
                val closed = runCatching(songs::close)
                main.post {
                    PlaybackService.instance?.letGoOf(null)
                    result.finish(closed.map { null })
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

    private fun <T> inBackground(result: MethodChannel.Result, work: () -> T) = background.execute {
        val done = runCatching(work)
        main.post { result.finish(done) }
    }

    private fun MethodChannel.Result.finish(outcome: Result<Any?>) =
        outcome.fold(::success) { error("media_store", it.message, null) }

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
        if (code == WRITE_ACCESS) return finishWriteRequest(resultCode == RESULT_OK)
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

    /** Asks if the songs at [paths] may be changed. */
    private fun requestWriteAccess(paths: List<String>, result: MethodChannel.Result) {
        finishWriteRequest(false)
        writeResult = result
        if (Build.VERSION.SDK_INT < 30) {
            val permission = Manifest.permission.WRITE_EXTERNAL_STORAGE
            if (checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED) {
                return finishWriteRequest(true)
            }
            return requestPermissions(arrayOf(permission), WRITE_ACCESS)
        }
        background.execute {
            val question = runCatching { songs.askToWrite(paths) }
            main.post {
                if (writeResult !== result) return@post
                question.mapCatching {
                    // Opening the songs will say what is wrong with them.
                    if (it == null) finishWriteRequest(true)
                    else startIntentSenderForResult(it, WRITE_ACCESS, null, 0, 0, 0)
                }.onFailure {
                    writeResult = null
                    result.error("media_store", it.message, null)
                }
            }
        }
    }

    private fun finishWriteRequest(allowed: Boolean) {
        writeResult?.success(allowed)
        writeResult = null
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
        if (code == WRITE_ACCESS) {
            return finishWriteRequest(grants.firstOrNull() == PackageManager.PERMISSION_GRANTED)
        }
        if (code != AUDIO_PERMISSION) return
        permissionResult?.success(grants.firstOrNull() == PackageManager.PERMISSION_GRANTED)
        permissionResult = null
    }

    private companion object {
        const val AUDIO_PERMISSION = 1
        const val NOTIFICATION_PERMISSION = 2
        const val SCAN = 3
        const val WRITE_ACCESS = 4
    }
}
