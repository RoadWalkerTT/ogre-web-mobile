#if canImport(SwiftUI) && canImport(UIKit)
import SwiftUI

public struct OgreMetalViewRepresentable: UIViewRepresentable {
    public var environmentPreset: UInt32
    public var animationClip: UInt32
    public var onFrameStats: ((Double, UInt32) -> Void)?
    public var onEntityPicked: ((UInt64) -> Void)?

    public init(
        environmentPreset: UInt32 = 0,
        animationClip: UInt32 = 0,
        onFrameStats: ((Double, UInt32) -> Void)? = nil,
        onEntityPicked: ((UInt64) -> Void)? = nil
    ) {
        self.environmentPreset = environmentPreset
        self.animationClip = animationClip
        self.onFrameStats = onFrameStats
        self.onEntityPicked = onEntityPicked
    }

    public func makeUIView(context: Context) -> OgreMetalView {
        let view = OgreMetalView(frame: .zero)
        view.onFrameStats = onFrameStats
        view.onEntityPicked = onEntityPicked
        view.setEnvironmentPreset(environmentPreset)
        view.playAnimation(clipIndex: animationClip, blendDurationSec: 0.0)
        return view
    }

    public func updateUIView(_ uiView: OgreMetalView, context: Context) {
        uiView.onFrameStats = onFrameStats
        uiView.onEntityPicked = onEntityPicked
        uiView.setEnvironmentPreset(environmentPreset)
        uiView.playAnimation(clipIndex: animationClip, blendDurationSec: 0.35)
    }

    public static func dismantleUIView(_ uiView: OgreMetalView, coordinator: ()) {
        uiView.stopEngine()
    }
}

@main
struct OgreDemoApp: App {
    @State private var envPreset: UInt32 = 0
    @State private var animClip: UInt32 = 0
    @State private var fps: Int = 60
    @State private var drawCalls: UInt32 = 0
    @State private var pickedLabel: String = "Tap object to pick"

    var body: some Scene {
        WindowGroup {
            ZStack(alignment: .topLeading) {
                OgreMetalViewRepresentable(
                    environmentPreset: envPreset,
                    animationClip: animClip,
                    onFrameStats: { measuredFps, calls in
                        fps = Int(measuredFps.rounded())
                        drawCalls = calls
                    },
                    onEntityPicked: { handle in
                        pickedLabel = handle == 0 ? "Raycast miss" : "Picked #\(handle)"
                    }
                )
                .ignoresSafeArea()

                VStack(alignment: .leading, spacing: 8) {
                    Text("OgreWM iOS Metal v0.5")
                        .font(.headline)
                    Text("FPS: \(fps)  |  Draw Calls: \(drawCalls)")
                        .font(.system(.caption, design: .monospaced))
                    Text(pickedLabel)
                        .font(.caption2)
                        .foregroundColor(.secondary)

                    Picker("HDRI", selection: $envPreset) {
                        Text("Studio").tag(UInt32(0))
                        Text("Sunset").tag(UInt32(1))
                        Text("Night").tag(UInt32(2))
                    }
                    .pickerStyle(.segmented)
                    .frame(width: 210)

                    Button(animClip == 0 ? "Blend Anim: Twist" : "Blend Anim: Wave") {
                        animClip = animClip == 0 ? 1 : 0
                    }
                    .font(.caption)
                    .buttonStyle(.borderedProminent)
                }
                .padding(12)
                .background(.ultraThinMaterial)
                .cornerRadius(12)
                .padding()
            }
        }
    }
}
#endif
