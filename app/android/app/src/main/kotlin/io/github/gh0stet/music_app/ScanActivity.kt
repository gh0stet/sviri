package io.github.gh0stet.music_app

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.util.Size
import android.view.Gravity
import android.widget.FrameLayout
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import com.google.zxing.BinaryBitmap
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import java.util.concurrent.Executors

/** Shows the camera until it sees a pairing code. Pictures are neither kept nor sent anywhere. */
class ScanActivity : ComponentActivity() {
    private val background = Executors.newSingleThreadExecutor()
    private val preview by lazy { PreviewView(this) }

    private val permission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            if (granted) startCamera() else fail(getString(R.string.camera_refused))
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val hint = TextView(this).apply {
            setText(R.string.scan_hint)
            setTextColor(0xFFFFFFFF.toInt())
            setBackgroundColor(0x99000000.toInt())
            textSize = 16f
            gravity = Gravity.CENTER
            val padding = (24 * resources.displayMetrics.density).toInt()
            setPadding(padding, padding, padding, padding * 2)
        }
        val atBottom = FrameLayout.LayoutParams(
            FrameLayout.LayoutParams.MATCH_PARENT,
            FrameLayout.LayoutParams.WRAP_CONTENT,
            Gravity.BOTTOM,
        )
        setContentView(FrameLayout(this).apply {
            addView(preview)
            addView(hint, atBottom)
        })
        if (checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
            startCamera()
        } else if (savedInstanceState == null) {
            permission.launch(Manifest.permission.CAMERA)
        }
    }

    private fun startCamera() {
        val future = ProcessCameraProvider.getInstance(this)
        future.addListener({
            try {
                val show = Preview.Builder().build()
                show.surfaceProvider = preview.surfaceProvider
                val analysis = ImageAnalysis.Builder().setResolutionSelector(RESOLUTION).build()
                analysis.setAnalyzer(background, ::analyze)
                val camera = CameraSelector.DEFAULT_BACK_CAMERA
                future.get().bindToLifecycle(this, camera, show, analysis)
            } catch (e: Exception) {
                fail(getString(R.string.camera_failed, e.message))
            }
        }, mainExecutor)
    }

    private fun analyze(image: ImageProxy) = image.use {
        val code = read(it) ?: return@use
        if (code.startsWith("musicapp://")) runOnUiThread { finish(CODE, code) }
    }

    /** The text of a QR code in [image], if there is one. */
    private fun read(image: ImageProxy): String? {
        val gray = image.planes[0]
        val bytes = ByteArray(gray.buffer.remaining()).also(gray.buffer::get)
        // The last row can be shorter than the others.
        val rows = minOf(image.height, bytes.size / gray.rowStride)
        val source = PlanarYUVLuminanceSource(
            bytes, gray.rowStride, rows, 0, 0, image.width, rows, false,
        )
        return try {
            QRCodeReader().decode(BinaryBitmap(HybridBinarizer(source))).text
        } catch (_: ReaderException) {
            null
        }
    }

    private fun fail(message: String) = finish(ERROR, message)

    private fun finish(key: String, value: String) {
        if (isFinishing) return
        setResult(RESULT_OK, Intent().putExtra(key, value))
        finish()
    }

    override fun onDestroy() {
        background.shutdown()
        super.onDestroy()
    }

    companion object {
        const val CODE = "code"
        const val ERROR = "error"

        /** Enough to read the code from a comfortable distance. */
        private val RESOLUTION = ResolutionSelector.Builder()
            .setResolutionStrategy(
                ResolutionStrategy(
                    Size(1280, 720),
                    ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER,
                ),
            )
            .build()
    }
}
