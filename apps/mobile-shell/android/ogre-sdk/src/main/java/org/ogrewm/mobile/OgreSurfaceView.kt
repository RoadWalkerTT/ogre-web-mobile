package org.ogrewm.mobile

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.view.GestureDetector
import java.nio.ByteBuffer
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView

/**
 * Type-safe Android SurfaceView SDK forwarding ANativeWindow lifecycle events,
 * foreground/background pauses, touch orbit/pinch gestures, and tap raycast picking
 * to `crates/ogre-mobile`.
 *
 * Threading contract:
 * - All native C ABI/JNI accesses to `enginePtr` (including `releaseEngine()`) are serialized
 *   under `nativeLock`, preventing concurrent mutation or use-after-free when host applications
 *   load assets or release the engine from background threads.
 * - Android SurfaceHolder and touch callbacks remain expected on the UI thread.
 */
class OgreSurfaceView(context: Context) : SurfaceView(context), SurfaceHolder.Callback {
    private val nativeLock = Any()
    private var enginePtr: Long = 0L
    private var engineGeneration: Long = 0L
    private var residentDecodedTextureBytes: Long = 0L
    private var activePointerId: Int = MotionEvent.INVALID_POINTER_ID
    private var lastTouchX: Float = 0f
    private var lastTouchY: Float = 0f

    var onEntityPicked: ((Long) -> Unit)? = null

    private data class PendingEmbeddedImage(
        val texId: Int,
        val srgb: Boolean,
        val encoded: ByteArray,
    )

    private inline fun <T> withEngineLock(defaultValue: T, block: (Long) -> T): T {
        synchronized(nativeLock) {
            val ptr = enginePtr
            if (ptr == 0L) return defaultValue
            return block(ptr)
        }
    }

    private val tapDetector = GestureDetector(
        context,
        object : GestureDetector.SimpleOnGestureListener() {
            override fun onSingleTapUp(e: MotionEvent): Boolean {
                if (width > 0 && height > 0) {
                    val nx = (e.x / width.toFloat()).coerceIn(0f, 1f)
                    val ny = (e.y / height.toFloat()).coerceIn(0f, 1f)
                    val hit = withEngineLock(0L) { ptr -> nativePickScreenPoint(ptr, nx, ny) }
                    if (hit != 0L) {
                        onEntityPicked?.invoke(hit)
                    } else {
                        val hasEngine = synchronized(nativeLock) { enginePtr != 0L }
                        if (hasEngine) onEntityPicked?.invoke(0L)
                    }
                }
                return true
            }
        }
    )

    private val scaleDetector = ScaleGestureDetector(
        context,
        object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
            override fun onScale(detector: ScaleGestureDetector): Boolean {
                val zoomDelta = (1.0f - detector.scaleFactor) * 2.5f
                withEngineLock(Unit) { ptr -> nativeOrbitCamera(ptr, 0f, 0f, zoomDelta) }
                return true
            }
        }
    )

    init {
        holder.addCallback(this)
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        val w = width.coerceAtLeast(1)
        val h = height.coerceAtLeast(1)
        synchronized(nativeLock) {
            if (enginePtr == 0L) {
                enginePtr = nativeCreate(w, h)
                engineGeneration += 1L
                residentDecodedTextureBytes = 0L
                nativeSetDprCap(enginePtr, 2.0f)
            }
            nativeAttachSurface(enginePtr, holder.surface, w, h)
        }
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        withEngineLock(Unit) { ptr ->
            // SurfaceHolder.surfaceChanged already delivers physical ANativeWindow pixels.
            nativeResize(ptr, width.coerceAtLeast(1), height.coerceAtLeast(1), 1.0f)
        }
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        withEngineLock(Unit) { ptr -> nativeDetachSurface(ptr) }
    }

    fun onActivityPause() {
        withEngineLock(Unit) { ptr -> nativePause(ptr) }
    }

    fun onActivityResume() {
        withEngineLock(Unit) { ptr -> nativeResume(ptr) }
    }

    fun releaseEngine() {
        synchronized(nativeLock) {
            val ptr = enginePtr
            if (ptr != 0L) {
                enginePtr = 0L
                engineGeneration += 1L
                residentDecodedTextureBytes = 0L
                nativeDetachSurface(ptr)
                nativeDestroy(ptr)
            }
        }
    }

    fun renderOneFrame(): Int = withEngineLock(0) { ptr -> nativeRenderFrame(ptr) }

    fun setEnvironmentPreset(preset: Int) {
        withEngineLock(Unit) { ptr -> nativeSetEnvironment(ptr, preset) }
    }

    fun playAnimation(clipIndex: Int, blendDurationSec: Float = 0.35f): Int =
        withEngineLock(-1) { ptr -> nativePlayAnimation(ptr, clipIndex, blendDurationSec) }

    fun playSkeletonAnimation(
        skinSlot: Int,
        clipIndex: Int,
        blendDurationSec: Float = 0.35f
    ): Int = withEngineLock(-1) { ptr ->
        nativePlaySkeletonAnimation(ptr, skinSlot, clipIndex, blendDurationSec)
    }

    fun pickScreenPoint(normX: Float, normY: Float): Long =
        withEngineLock(0L) { ptr -> nativePickScreenPoint(ptr, normX, normY) }

    fun loadGltf(bytes: ByteArray): Int =
        withEngineLock(-1) { ptr -> nativeLoadGltf(ptr, bytes) }

    /**
     * Loads a `.glb` asset and automatically decodes all embedded PNG/JPEG/WebP textures via
     * Android `BitmapFactory`, uploading RGBA8 pixels with each texture's exact sRGB/linear format.
     *
     * Atomically drains and clears the native pending-image queue under `nativeLock` while capturing
     * `engineGeneration`, validates decoded dimensions fail-closed (`inJustDecodeBounds`), and
     * atomically reserves preflight bytes under `nativeLock` BEFORE calling `BitmapFactory.decodeByteArray`
     * so concurrent decodes cannot oversubscribe the shared 128 MiB decoded texture budget.
     *
     * Note: native `strictTextures = true` is **non-transactional** — it returns `-2` if any embedded
     * texture fails decoding or exceeds budgets after geometry has been committed (it does not roll
     * back committed native scene nodes; `-1` indicates handle destruction/recreation mid-decode).
     */
    fun loadGltfWithTextures(bytes: ByteArray, strictTextures: Boolean = false): Int {
        val batch = ArrayList<PendingEmbeddedImage>()
        var capturedGen = 0L
        var hadInvalidPending = false
        val meshCount = synchronized(nativeLock) {
            val ptr = enginePtr
            if (ptr == 0L) return -1
            capturedGen = engineGeneration
            val loaded = nativeLoadGltf(ptr, bytes)
            if (loaded < 0) return loaded
            val pending = nativePendingImageCount(ptr)
            if (pending > 0) {
                try {
                    for (i in 0 until pending) {
                        val texId = nativePendingImageTexId(ptr, i)
                        val srgb = nativePendingImageIsSrgb(ptr, i) != 0
                        val encoded = nativePendingImageBytes(ptr, i)
                        if (texId >= 0 && encoded.isNotEmpty()) {
                            batch.add(PendingEmbeddedImage(texId, srgb, encoded))
                        } else {
                            hadInvalidPending = true
                        }
                    }
                } finally {
                    nativeClearPendingImages(ptr)
                }
            }
            loaded
        }

        var hadDecodeFailure = hadInvalidPending
        for (item in batch) {
            val boundsOpts = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(item.encoded, 0, item.encoded.size, boundsOpts)
            val preW = boundsOpts.outWidth.toLong()
            val preH = boundsOpts.outHeight.toLong()
            if (preW <= 0L || preH <= 0L ||
                preW > MAX_DECODED_TEXTURE_DIMENSION || preH > MAX_DECODED_TEXTURE_DIMENSION
            ) {
                hadDecodeFailure = true
                continue
            }
            val prePixels = preW * preH
            val preBytes = prePixels * 4L
            if (prePixels > MAX_DECODED_TEXTURE_PIXELS || preBytes <= 0L) {
                hadDecodeFailure = true
                continue
            }

            // Atomically reserve preflight bytes under `nativeLock` BEFORE calling BitmapFactory decode
            // so concurrent invocations cannot oversubscribe peak decoder memory.
            val reserveStatus = synchronized(nativeLock) {
                if (enginePtr == 0L || engineGeneration != capturedGen) {
                    -1
                } else if (residentDecodedTextureBytes + preBytes > MAX_DECODED_TEXTURE_BYTES) {
                    -2
                } else {
                    residentDecodedTextureBytes += preBytes
                    0
                }
            }
            if (reserveStatus == -1) {
                return -1
            }
            if (reserveStatus != 0) {
                hadDecodeFailure = true
                continue
            }

            var reservedBytes = preBytes
            try {
                val opts = BitmapFactory.Options().apply {
                    inPremultiplied = false
                    inPreferredConfig = Bitmap.Config.ARGB_8888
                }
                val decoded =
                    BitmapFactory.decodeByteArray(item.encoded, 0, item.encoded.size, opts)
                if (decoded == null) {
                    hadDecodeFailure = true
                    continue
                }
                val rgbaBitmap = if (decoded.config == Bitmap.Config.ARGB_8888) {
                    decoded
                } else {
                    decoded.copy(Bitmap.Config.ARGB_8888, false).also { decoded.recycle() }
                }
                try {
                    val actualW = rgbaBitmap.width.toLong()
                    val actualH = rgbaBitmap.height.toLong()
                    val actualPixels = actualW * actualH
                    val actualBytes = actualPixels * 4L
                    if (actualW <= 0L || actualH <= 0L ||
                        actualW > MAX_DECODED_TEXTURE_DIMENSION ||
                        actualH > MAX_DECODED_TEXTURE_DIMENSION ||
                        actualPixels > MAX_DECODED_TEXTURE_PIXELS ||
                        rgbaBitmap.byteCount < actualBytes
                    ) {
                        hadDecodeFailure = true
                        continue
                    }

                    val buf = ByteBuffer.allocate(rgbaBitmap.byteCount)
                    rgbaBitmap.copyPixelsToBuffer(buf)
                    val uploadStatus = synchronized(nativeLock) {
                        val ptr = enginePtr
                        if (ptr == 0L || engineGeneration != capturedGen) {
                            -1
                        } else {
                            val delta = actualBytes - reservedBytes
                            if (delta > 0L && residentDecodedTextureBytes + delta > MAX_DECODED_TEXTURE_BYTES) {
                                -2
                            } else {
                                val rc = nativeReplaceTextureRgba(
                                    ptr,
                                    item.texId,
                                    rgbaBitmap.width,
                                    rgbaBitmap.height,
                                    buf.array(),
                                    if (item.srgb) 1 else 0
                                )
                                if (rc == 0) {
                                    residentDecodedTextureBytes =
                                        (residentDecodedTextureBytes + delta).coerceAtLeast(0L)
                                    reservedBytes = 0L
                                }
                                rc
                            }
                        }
                    }
                    if (uploadStatus == -1) {
                        return -1
                    }
                    if (uploadStatus != 0) {
                        hadDecodeFailure = true
                    }
                } finally {
                    rgbaBitmap.recycle()
                }
            } finally {
                if (reservedBytes > 0L) {
                    synchronized(nativeLock) {
                        if (engineGeneration == capturedGen) {
                            residentDecodedTextureBytes =
                                (residentDecodedTextureBytes - reservedBytes).coerceAtLeast(0L)
                        }
                    }
                    reservedBytes = 0L
                }
            }
        }
        if (strictTextures && hadDecodeFailure) {
            return -2
        }
        return meshCount
    }

    fun loadHdrEnvironment(bytes: ByteArray): Int =
        withEngineLock(-1) { ptr -> nativeLoadHdrEnvironment(ptr, bytes) }

    fun loadKtx2Texture(bytes: ByteArray): Int =
        withEngineLock(-1) { ptr -> nativeLoadKtx2Texture(ptr, bytes) }

    fun loadOgreMaterial(script: String): Int =
        withEngineLock(-1) { ptr -> nativeLoadOgreMaterial(ptr, script) }

    fun pendingImageCount(): Int =
        withEngineLock(0) { ptr -> nativePendingImageCount(ptr) }

    fun replaceTextureRgba(
        textureId: Int,
        width: Int,
        height: Int,
        rgba: ByteArray,
        srgb: Boolean = true
    ): Int = withEngineLock(-1) { ptr ->
        nativeReplaceTextureRgba(ptr, textureId, width, height, rgba, if (srgb) 1 else 0)
    }

    fun setDebugDraw(wireframeAabb: Boolean, lightGizmos: Boolean = wireframeAabb) {
        withEngineLock(Unit) { ptr ->
            nativeSetDebugDraw(
                ptr,
                if (wireframeAabb) 1 else 0,
                if (lightGizmos) 1 else 0
            )
        }
    }

    fun loadOgreCompositor(script: String): Int =
        withEngineLock(-1) { ptr -> nativeLoadOgreCompositor(ptr, script) }

    fun loadOgreParticle(
        script: String,
        x: Float = 0f,
        y: Float = 0f,
        z: Float = 0f,
        materialId: Int = 1
    ): Int = withEngineLock(-1) { ptr ->
        nativeLoadOgreParticle(ptr, script, x, y, z, materialId)
    }

    data class GpuTimings(
        val frame: Double,
        val preSkinMs: Double,
        val shadowMs: Double,
        val sceneMs: Double,
        val postMs: Double
    )

    fun configureSkyboxAndMsaa(
        skyboxEnabled: Boolean = true,
        skyboxRoughness: Float = 0.15f,
        msaaSamples: Int = 4
    ) {
        withEngineLock(Unit) { ptr ->
            nativeSetCompositorV2(
                ptr,
                if (skyboxEnabled) 1 else 0,
                skyboxRoughness,
                msaaSamples
            )
        }
    }

    fun setGpuProfilingEnabled(enabled: Boolean): Boolean =
        withEngineLock(false) { ptr ->
            nativeSetGpuProfiling(ptr, if (enabled) 1 else 0) != 0
        }

    fun getGpuTimings(): GpuTimings? =
        withEngineLock(null) { ptr ->
            val values = nativeGetGpuTimings(ptr)
            if (values != null && values.size >= 5) {
                GpuTimings(values[0], values[1], values[2], values[3], values[4])
            } else {
                null
            }
        }

    fun residentAssetBytes(): Long =
        withEngineLock(0L) { ptr -> nativeResidentAssetBytes(ptr) }

    fun gcGpuResources(): Int =
        withEngineLock(0) { ptr -> nativeGcGpuResources(ptr) }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        tapDetector.onTouchEvent(event)
        scaleDetector.onTouchEvent(event)
        if (synchronized(nativeLock) { enginePtr == 0L }) return true
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                activePointerId = event.getPointerId(0)
                lastTouchX = event.x
                lastTouchY = event.y
            }
            MotionEvent.ACTION_POINTER_DOWN -> {
                // Pause single-finger orbit during multi-touch pinch.
                activePointerId = MotionEvent.INVALID_POINTER_ID
            }
            MotionEvent.ACTION_MOVE -> {
                if (!scaleDetector.isInProgress && event.pointerCount == 1 && activePointerId != MotionEvent.INVALID_POINTER_ID) {
                    val idx = event.findPointerIndex(activePointerId)
                    if (idx >= 0) {
                        val x = event.getX(idx)
                        val y = event.getY(idx)
                        val dx = (x - lastTouchX) * 0.008f
                        val dy = (y - lastTouchY) * 0.008f
                        lastTouchX = x
                        lastTouchY = y
                        withEngineLock(Unit) { ptr -> nativeOrbitCamera(ptr, -dx, dy, 0f) }
                    }
                }
            }
            MotionEvent.ACTION_POINTER_UP -> {
                val upIndex = event.actionIndex
                val remainingIdx = if (upIndex == 0) 1 else 0
                if (event.pointerCount == 2 && remainingIdx < event.pointerCount) {
                    activePointerId = event.getPointerId(remainingIdx)
                    lastTouchX = event.getX(remainingIdx)
                    lastTouchY = event.getY(remainingIdx)
                } else {
                    activePointerId = MotionEvent.INVALID_POINTER_ID
                }
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                activePointerId = MotionEvent.INVALID_POINTER_ID
            }
        }
        return true
    }

    private external fun nativeCreate(width: Int, height: Int): Long
    private external fun nativeAttachSurface(enginePtr: Long, surface: Surface, width: Int, height: Int): Int
    private external fun nativePause(enginePtr: Long)
    private external fun nativeResume(enginePtr: Long)
    private external fun nativeDetachSurface(enginePtr: Long)
    private external fun nativeResize(enginePtr: Long, width: Int, height: Int, dpr: Float)
    private external fun nativeSetDprCap(enginePtr: Long, dprCap: Float)
    private external fun nativeOrbitCamera(enginePtr: Long, deltaYaw: Float, deltaPitch: Float, zoomDelta: Float)
    private external fun nativeRenderFrame(enginePtr: Long): Int
    private external fun nativeSetEnvironment(enginePtr: Long, preset: Int)
    private external fun nativePlayAnimation(enginePtr: Long, clipIndex: Int, blendDurationSec: Float): Int
    private external fun nativePlaySkeletonAnimation(enginePtr: Long, skinSlot: Int, clipIndex: Int, blendDurationSec: Float): Int
    private external fun nativePickScreenPoint(enginePtr: Long, normX: Float, normY: Float): Long
    private external fun nativeLoadGltf(enginePtr: Long, data: ByteArray): Int
    private external fun nativeLoadHdrEnvironment(enginePtr: Long, data: ByteArray): Int
    private external fun nativeLoadKtx2Texture(enginePtr: Long, data: ByteArray): Int
    private external fun nativeLoadOgreMaterial(enginePtr: Long, script: String): Int
    private external fun nativePendingImageCount(enginePtr: Long): Int
    private external fun nativePendingImageTexId(enginePtr: Long, index: Int): Int
    private external fun nativePendingImageIsSrgb(enginePtr: Long, index: Int): Int
    private external fun nativePendingImageBytes(enginePtr: Long, index: Int): ByteArray
    private external fun nativeClearPendingImages(enginePtr: Long)
    private external fun nativeReplaceTextureRgba(
        enginePtr: Long,
        textureId: Int,
        width: Int,
        height: Int,
        rgba: ByteArray,
        srgb: Int
    ): Int
    private external fun nativeSetDebugDraw(enginePtr: Long, wireframeAabb: Int, lightGizmos: Int)
    private external fun nativeLoadOgreCompositor(enginePtr: Long, script: String): Int
    private external fun nativeLoadOgreParticle(
        enginePtr: Long,
        script: String,
        x: Float,
        y: Float,
        z: Float,
        materialId: Int
    ): Int
    private external fun nativeSetCompositorV2(
        enginePtr: Long,
        skyboxEnabled: Int,
        skyboxRoughness: Float,
        msaaSamples: Int
    )
    private external fun nativeSetGpuProfiling(enginePtr: Long, enabled: Int): Int
    private external fun nativeGetGpuTimings(enginePtr: Long): DoubleArray?
    private external fun nativeResidentAssetBytes(enginePtr: Long): Long
    private external fun nativeGcGpuResources(enginePtr: Long): Int
    private external fun nativeDestroy(enginePtr: Long)

    companion object {
        private const val MAX_DECODED_TEXTURE_DIMENSION: Long = 4096L
        private const val MAX_DECODED_TEXTURE_PIXELS: Long = 4096L * 4096L
        private const val MAX_DECODED_TEXTURE_BYTES: Long = 128L * 1024L * 1024L

        init {
            System.loadLibrary("ogre_mobile")
        }
    }
}
