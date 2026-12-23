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
     * `engineGeneration`, validates decoded dimensions (max 4096 per edge, 4096x4096 pixels, and
     * 128 MiB cumulative engine residency) before allocating full bitmaps, and aborts upload cleanly
     * (`-1`) if the engine was released or recreated mid-decode. Set `strictTextures = true` to
     * return `-2` if any embedded texture fails decoding or exceeds budgets.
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
            val w = boundsOpts.outWidth.toLong()
            val h = boundsOpts.outHeight.toLong()
            val pixels = w * h
            val decodedBytes = pixels * 4L
            val currentResident = synchronized(nativeLock) {
                if (enginePtr == 0L || engineGeneration != capturedGen) -1L else residentDecodedTextureBytes
            }
            if (currentResident < 0L) {
                return -1
            }
            if (w <= 0L || h <= 0L ||
                w > MAX_DECODED_TEXTURE_DIMENSION || h > MAX_DECODED_TEXTURE_DIMENSION ||
                pixels > MAX_DECODED_TEXTURE_PIXELS ||
                currentResident + decodedBytes > MAX_DECODED_TEXTURE_BYTES
            ) {
                hadDecodeFailure = true
                continue
            }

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
                val buf = ByteBuffer.allocate(rgbaBitmap.byteCount)
                rgbaBitmap.copyPixelsToBuffer(buf)
                val uploadStatus = synchronized(nativeLock) {
                    val ptr = enginePtr
                    if (ptr == 0L || engineGeneration != capturedGen) {
                        -1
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
                            residentDecodedTextureBytes += decodedBytes
                        }
                        rc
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
