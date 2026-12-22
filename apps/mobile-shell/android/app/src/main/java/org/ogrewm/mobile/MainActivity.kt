package org.ogrewm.mobile

import android.app.Activity
import android.os.Bundle
import android.view.Choreographer

/**
 * Minimal Android Activity driving OgreSurfaceView via Choreographer vsync frames.
 */
class MainActivity : Activity(), Choreographer.FrameCallback {
    private lateinit var ogreView: OgreSurfaceView
    private var running = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ogreView = OgreSurfaceView(this)
        setContentView(ogreView)
    }

    override fun onResume() {
        super.onResume()
        ogreView.onActivityResume()
        running = true
        Choreographer.getInstance().postFrameCallback(this)
    }

    override fun onPause() {
        running = false
        Choreographer.getInstance().removeFrameCallback(this)
        ogreView.onActivityPause()
        super.onPause()
    }

    override fun onDestroy() {
        ogreView.releaseEngine()
        super.onDestroy()
    }

    override fun doFrame(frameTimeNanos: Long) {
        if (!running) return
        ogreView.renderOneFrame()
        Choreographer.getInstance().postFrameCallback(this)
    }
}
