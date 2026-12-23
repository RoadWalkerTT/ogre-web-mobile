package org.ogrewm.mobile

import android.app.Activity
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.view.Choreographer
import android.view.Gravity
import android.view.ViewGroup
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView

/**
 * Android Demo Activity hosting OgreSurfaceView from `:ogre-sdk` with a live interactive HUD
 * (FPS, Draw Calls, HDRI preset switcher, skeletal cross-fade toggle, and tap picking).
 */
class MainActivity : Activity(), Choreographer.FrameCallback {
    private lateinit var ogreView: OgreSurfaceView
    private lateinit var statsLabel: TextView
    private lateinit var pickLabel: TextView
    private var running = false
    private var animClip = 0
    private var debugDrawEnabled = false
    private var lastFrameNanos = 0L
    private var smoothedFps = 60.0
    private var frameCounter = 0

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val root = FrameLayout(this)
        ogreView = OgreSurfaceView(this)
        root.addView(
            ogreView,
            FrameLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.MATCH_PARENT
            )
        )

        val hud = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(32, 24, 32, 24)
            background = GradientDrawable().apply {
                setColor(Color.argb(185, 15, 23, 42))
                cornerRadius = 24f
            }
        }

        val title = TextView(this).apply {
            text = "OgreWM Android Vulkan v1.0.3"
            setTextColor(Color.WHITE)
            textSize = 15f
            setTypeface(null, Typeface.BOLD)
        }
        statsLabel = TextView(this).apply {
            text = "FPS: 60  |  Draw Calls: 4"
            setTextColor(Color.rgb(148, 210, 255))
            textSize = 12f
            typeface = Typeface.MONOSPACE
        }
        pickLabel = TextView(this).apply {
            text = "Tap object to raycast pick"
            setTextColor(Color.rgb(203, 213, 225))
            textSize = 11f
        }

        val envRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, 12, 0, 0)
        }
        val actionRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setPadding(0, 10, 0, 0)
        }
        fun makeBtn(label: String, onClick: () -> Unit): Button = Button(this).apply {
            text = label
            isAllCaps = false
            textSize = 11f
            setTextColor(Color.WHITE)
            setPadding(22, 8, 22, 8)
            minWidth = 0
            minimumWidth = 0
            minHeight = 0
            minimumHeight = 0
            background = GradientDrawable().apply {
                setColor(Color.argb(215, 37, 99, 235))
                cornerRadius = 14f
            }
            setOnClickListener { onClick() }
        }

        val envLabels = arrayOf("Studio", "Sunset", "Night")
        envLabels.forEachIndexed { idx, name ->
            val lp = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { marginEnd = 10 }
            envRow.addView(makeBtn(name) { ogreView.setEnvironmentPreset(idx) }, lp)
        }

        lateinit var animBtn: Button
        animBtn = makeBtn("Blend: Twist") {
            animClip = if (animClip == 0) 1 else 0
            ogreView.playAnimation(animClip, 0.35f)
            animBtn.text = if (animClip == 0) "Blend: Twist" else "Blend: Wave"
            pickLabel.text = if (animClip == 0) "Anim -> Wave" else "Anim -> Twist"
        }
        actionRow.addView(
            animBtn,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ).apply { marginEnd = 10 }
        )

        lateinit var debugBtn: Button
        debugBtn = makeBtn("AABB: OFF") {
            debugDrawEnabled = !debugDrawEnabled
            ogreView.setDebugDraw(debugDrawEnabled, debugDrawEnabled)
            debugBtn.text = if (debugDrawEnabled) "AABB: ON" else "AABB: OFF"
        }
        actionRow.addView(
            debugBtn,
            LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        )

        hud.addView(title)
        hud.addView(statsLabel)
        hud.addView(pickLabel)
        hud.addView(envRow)
        hud.addView(actionRow)

        val hudLp = FrameLayout.LayoutParams(
            ViewGroup.LayoutParams.WRAP_CONTENT,
            ViewGroup.LayoutParams.WRAP_CONTENT,
            Gravity.TOP or Gravity.START
        ).apply {
            topMargin = 110
            leftMargin = 32
        }
        root.addView(hud, hudLp)

        ogreView.onEntityPicked = { handle ->
            pickLabel.text = if (handle == 0L) "Raycast miss" else "Picked #$handle"
        }

        setContentView(root)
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
        val drawCalls = ogreView.renderOneFrame()
        if (lastFrameNanos != 0L) {
            val dt = (frameTimeNanos - lastFrameNanos) / 1_000_000_000.0
            if (dt > 0.0001) {
                smoothedFps = smoothedFps * 0.9 + (1.0 / dt) * 0.1
            }
        }
        lastFrameNanos = frameTimeNanos
        frameCounter += 1
        if (frameCounter % 15 == 0) {
            statsLabel.text = "FPS: ${smoothedFps.toInt()}  |  Draw Calls: $drawCalls"
        }
        Choreographer.getInstance().postFrameCallback(this)
    }
}
