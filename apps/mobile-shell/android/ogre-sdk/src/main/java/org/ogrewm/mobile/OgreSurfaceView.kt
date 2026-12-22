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
 */
class OgreSurfaceView(context: Context) : SurfaceView(context), SurfaceHolder.Callback {
    private var enginePtr: Long = 0L
    private var activePointerId: Int = MotionEvent.INVALID_POINTER_ID
    private var lastTouchX: Float = 0f
    private var lastTouchY: Float = 0f

    var onEntityPicked: ((Long) -> Unit)? = null

    private val tapDetector = GestureDetector(
        context,
        object : GestureDetector.SimpleOnGestureListener() {
            override fun onSingleTapUp(e: MotionEvent): Boolean {
                if (enginePtr != 0L && width > 0 && height > 0) {
                    val nx = (e.x / width.toFloat()).coerceIn(0f, 1f)
                    val ny = (e.y / height.toFloat()).coerceIn(0f, 1f)
                    val hit = nativePickScreenPoint(enginePtr, nx, ny)
                    onEntityPicked?.invoke(hit)
                }
                return true
            }
        }
    )

    private val scaleDetector = ScaleGestureDetector(
        context,
        object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
            override fun onScale(detector: ScaleGestureDetector): Boolean {
                if (enginePtr != 0L) {
                    val zoomDelta = (1.0f - detector.scaleFactor) * 2.5f
                    nativeOrbitCamera(enginePtr, 0f, 0f, zoomDelta)
                }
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
        if (enginePtr == 0L) {
            enginePtr = nativeCreate(w, h)
            nativeSetDprCap(enginePtr, 2.0f)
        }
        nativeAttachSurface(enginePtr, holder.surface, w, h)
    }

    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        if (enginePtr != 0L) {
            // SurfaceHolder.surfaceChanged already delivers physical ANativeWindow pixels.
            nativeResize(enginePtr, width.coerceAtLeast(1), height.coerceAtLeast(1), 1.0f)
        }
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        if (enginePtr != 0L) {
            nativeDetachSurface(enginePtr)
        }
    }

    fun onActivityPause() {
        if (enginePtr != 0L) nativePause(enginePtr)
    }

    fun onActivityResume() {
        if (enginePtr != 0L) nativeResume(enginePtr)
    }

    fun releaseEngine() {
        if (enginePtr != 0L) {
            nativeDetachSurface(enginePtr)
            nativeDestroy(enginePtr)
            enginePtr = 0L
        }
    }

    fun renderOneFrame(): Int {
        return if (enginePtr != 0L) nativeRenderFrame(enginePtr) else 0
    }

    fun setEnvironmentPreset(preset: Int) {
        if (enginePtr != 0L) nativeSetEnvironment(enginePtr, preset)
    }

    fun playAnimation(clipIndex: Int, blendDurationSec: Float = 0.35f): Int {
        return if (enginePtr != 0L) nativePlayAnimation(enginePtr, clipIndex, blendDurationSec) else -1
    }

    fun pickScreenPoint(normX: Float, normY: Float): Long {
        return if (enginePtr != 0L) nativePickScreenPoint(enginePtr, normX, normY) else 0L
    }

    fun loadGltf(bytes: ByteArray): Int {
        return if (enginePtr != 0L) nativeLoadGltf(enginePtr, bytes) else -1
    }

    /**
     * Loads a `.glb` asset and automatically decodes all embedded PNG/JPEG/WebP textures via
     * Android `BitmapFactory`, uploading RGBA8 pixels with each texture's exact sRGB/linear format.
     */
    fun loadGltfWithTextures(bytes: ByteArray): Int {
        if (enginePtr == 0L) return -1
        val meshCount = nativeLoadGltf(enginePtr, bytes)
        if (meshCount < 0) return meshCount
        val pending = nativePendingImageCount(enginePtr)
        if (pending > 0) {
            try {
                for (i in 0 until pending) {
                    val texId = nativePendingImageTexId(enginePtr, i)
                    val srgb = nativePendingImageIsSrgb(enginePtr, i) != 0
                    val encoded = nativePendingImageBytes(enginePtr, i)
                    if (texId < 0 || encoded.isEmpty()) continue
                    val opts = BitmapFactory.Options().apply {
                        inPremultiplied = false
                        inPreferredConfig = Bitmap.Config.ARGB_8888
                    }
                    val decoded = BitmapFactory.decodeByteArray(encoded, 0, encoded.size, opts) ?: continue
                    val rgbaBitmap = if (decoded.config == Bitmap.Config.ARGB_8888) {
                        decoded
                    } else {
                        decoded.copy(Bitmap.Config.ARGB_8888, false).also { decoded.recycle() }
                    }
                    try {
                        val buf = ByteBuffer.allocate(rgbaBitmap.byteCount)
                        rgbaBitmap.copyPixelsToBuffer(buf)
                        replaceTextureRgba(
                            texId,
                            rgbaBitmap.width,
                            rgbaBitmap.height,
                            buf.array(),
                            srgb
                        )
                    } finally {
                        rgbaBitmap.recycle()
                    }
                }
            } finally {
                nativeClearPendingImages(enginePtr)
            }
        }
        return meshCount
    }

    fun loadHdrEnvironment(bytes: ByteArray): Int {
        return if (enginePtr != 0L) nativeLoadHdrEnvironment(enginePtr, bytes) else -1
    }

    fun loadKtx2Texture(bytes: ByteArray): Int {
        return if (enginePtr != 0L) nativeLoadKtx2Texture(enginePtr, bytes) else -1
    }

    fun loadOgreMaterial(script: String): Int {
        return if (enginePtr != 0L) nativeLoadOgreMaterial(enginePtr, script) else -1
    }

    fun pendingImageCount(): Int {
        return if (enginePtr != 0L) nativePendingImageCount(enginePtr) else 0
    }

    fun replaceTextureRgba(
        textureId: Int,
        width: Int,
        height: Int,
        rgba: ByteArray,
        srgb: Boolean = true
    ): Int {
        return if (enginePtr != 0L) {
            nativeReplaceTextureRgba(enginePtr, textureId, width, height, rgba, if (srgb) 1 else 0)
        } else {
            -1
        }
    }

    fun setDebugDraw(wireframeAabb: Boolean, lightGizmos: Boolean = wireframeAabb) {
        if (enginePtr != 0L) {
            nativeSetDebugDraw(
                enginePtr,
                if (wireframeAabb) 1 else 0,
                if (lightGizmos) 1 else 0
            )
        }
    }

    fun loadOgreCompositor(script: String): Int {
        return if (enginePtr != 0L) nativeLoadOgreCompositor(enginePtr, script) else -1
    }

    fun loadOgreParticle(
        script: String,
        x: Float = 0f,
        y: Float = 0f,
        z: Float = 0f,
        materialId: Int = 1
    ): Int {
        return if (enginePtr != 0L) {
            nativeLoadOgreParticle(enginePtr, script, x, y, z, materialId)
        } else {
            -1
        }
    }

    fun gcGpuResources(): Int {
        return if (enginePtr != 0L) nativeGcGpuResources(enginePtr) else 0
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        tapDetector.onTouchEvent(event)
        scaleDetector.onTouchEvent(event)
        if (enginePtr == 0L) return true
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
                        nativeOrbitCamera(enginePtr, -dx, dy, 0f)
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
        init {
            System.loadLibrary("ogre_mobile")
        }
    }
}
