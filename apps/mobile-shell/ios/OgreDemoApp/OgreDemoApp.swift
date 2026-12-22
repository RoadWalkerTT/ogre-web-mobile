#if canImport(SwiftUI) && canImport(UIKit)
import SwiftUI

public struct OgreMetalViewRepresentable: UIViewRepresentable {
    public init() {}

    public func makeUIView(context: Context) -> OgreMetalView {
        OgreMetalView(frame: .zero)
    }

    public func updateUIView(_ uiView: OgreMetalView, context: Context) {}

    public static func dismantleUIView(_ uiView: OgreMetalView, coordinator: ()) {
        uiView.stopEngine()
    }
}

@main
struct OgreDemoApp: App {
    var body: some Scene {
        WindowGroup {
            ZStack(alignment: .topLeading) {
                OgreMetalViewRepresentable()
                    .ignoresSafeArea()
                VStack(alignment: .leading, spacing: 4) {
                    Text("OgreWM iOS Metal Demo")
                        .font(.headline)
                    Text("Drag to orbit, pinch to zoom")
                        .font(.caption)
                }
                .padding(12)
                .background(.ultraThinMaterial)
                .cornerRadius(10)
                .padding()
            }
        }
    }
}
#endif
