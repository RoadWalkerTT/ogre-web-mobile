#if canImport(UIKit)
import QuartzCore
import UIKit
#if canImport(OgreMobileFFI)
import OgreMobileFFI
#endif

/// Type-safe Swift wrapper around `crates/ogre-mobile` aligning with `@ogre-wm/sdk` ergonomics.
public final class OgreMobileEngine {
    private var handle: OpaquePointer?

    public init(width: UInt32, height: UInt32, dprCap: Float = 2.0) {
        self.handle = ogre_mobile_create(width, height)
        if let h = self.handle {
            ogre_mobile_set_dpr_cap(h, dprCap)
        }
    }

    public func attach(view: UIView, width: UInt32, height: UInt32) -> Bool {
        guard let h = handle else { return false }
        let viewPtr = Unmanaged.passUnretained(view).toOpaque()
        return ogre_mobile_attach_surface(h, viewPtr, width, height) == 0
    }

    public func pause() {
        if let h = handle { ogre_mobile_pause(h) }
    }

    public func resume() {
        if let h = handle { ogre_mobile_resume(h) }
    }

    public func detachSurface() {
        if let h = handle { ogre_mobile_detach_surface(h) }
    }

    public func resize(logicalWidth: UInt32, logicalHeight: UInt32, dpr: Float) {
        if let h = handle { ogre_mobile_resize(h, logicalWidth, logicalHeight, dpr) }
    }

    public func orbitCamera(deltaYaw: Float, deltaPitch: Float, zoomDelta: Float) {
        if let h = handle { ogre_mobile_orbit_camera(h, deltaYaw, deltaPitch, zoomDelta) }
    }

    public func loadOgreMaterial(script: String) -> Int32 {
        guard let h = handle else { return -1 }
        return script.withCString { ogre_mobile_load_ogre_material(h, $0) }
    }

    public func loadGltf(data: Data) -> Int32 {
        guard let h = handle else { return -1 }
        return data.withUnsafeBytes { rawBuf in
            guard let ptr = rawBuf.bindMemory(to: UInt8.self).baseAddress else { return -1 }
            return ogre_mobile_load_gltf(h, ptr, data.count)
        }
    }

    /// Loads a `.glb` asset and automatically decodes all embedded PNG/JPEG textures via CoreGraphics,
    /// preserving each texture's sRGB vs. linear color space before uploading to Metal.
    @discardableResult
    public func loadGltfWithTextures(data: Data) -> Int32 {
        let meshCount = loadGltf(data: data)
        guard meshCount >= 0, let h = handle else { return meshCount }
        let pending = ogre_mobile_pending_image_count(h)
        defer {
            if pending > 0 {
                ogre_mobile_clear_pending_images(h)
            }
        }
        for idx in 0..<pending {
            let texId = ogre_mobile_pending_image_tex_id(h, idx)
            let srgb = ogre_mobile_pending_image_is_srgb(h, idx)
            let byteLen = ogre_mobile_pending_image_len(h, idx)
            guard texId >= 0, byteLen > 0 else { continue }
            var encoded = Data(count: byteLen)
            let copied = encoded.withUnsafeMutableBytes { rawBuf -> Int in
                guard let dst = rawBuf.bindMemory(to: UInt8.self).baseAddress else { return 0 }
                return ogre_mobile_copy_pending_image_bytes(h, idx, dst, byteLen)
            }
            guard copied == byteLen, let cgImg = UIImage(data: encoded)?.cgImage else { continue }
            let width = cgImg.width
            let height = cgImg.height
            guard width > 0, height > 0 else { continue }
            var rgba = Data(count: width * height * 4)
            let colorSpace = CGColorSpaceCreateDeviceRGB()
            let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
            let drawn = rgba.withUnsafeMutableBytes { rawBuf -> Bool in
                guard let dst = rawBuf.baseAddress,
                      let ctx = CGContext(
                        data: dst,
                        width: width,
                        height: height,
                        bitsPerComponent: 8,
                        bytesPerRow: width * 4,
                        space: colorSpace,
                        bitmapInfo: bitmapInfo
                      ) else { return false }
                ctx.draw(cgImg, in: CGRect(x: 0, y: 0, width: width, height: height))
                return true
            }
            if drawn {
                // CoreGraphics renders with premultiplied alpha; un-premultiply RGB where 0 < a < 255
                // so straight-alpha PBR blending and linear data maps stay exact.
                rgba.withUnsafeMutableBytes { rawBuf in
                    let bytes = rawBuf.bindMemory(to: UInt8.self)
                    var i = 0
                    while i + 3 < bytes.count {
                        let a = Int(bytes[i + 3])
                        if a > 0 && a < 255 {
                            bytes[i] = UInt8(min(255, (Int(bytes[i]) * 255 + a / 2) / a))
                            bytes[i + 1] = UInt8(min(255, (Int(bytes[i + 1]) * 255 + a / 2) / a))
                            bytes[i + 2] = UInt8(min(255, (Int(bytes[i + 2]) * 255 + a / 2) / a))
                        }
                        i += 4
                    }
                }
                replaceTextureRgba(
                    textureId: UInt32(texId),
                    width: UInt32(width),
                    height: UInt32(height),
                    rgbaData: rgba,
                    srgb: srgb
                )
            }
        }
        return meshCount
    }

    public func configureCompositor(
        shadows: Bool = true,
        toneMapping: Bool = true,
        exposure: Float = 1.15,
        bloom: Float = 0.22,
        fxaa: Bool = true
    ) {
        if let h = handle {
            ogre_mobile_set_compositor(h, shadows, toneMapping, exposure, bloom, fxaa)
        }
    }

    /// Switches Split-Sum HDRI preset (`0 = Studio`, `1 = Sunset`, `2 = Night`).
    public func setEnvironmentPreset(_ preset: UInt32) {
        if let h = handle { ogre_mobile_set_environment(h, preset) }
    }

    public func loadHdrEnvironment(data: Data) -> Int32 {
        guard let h = handle else { return -1 }
        return data.withUnsafeBytes { rawBuf in
            guard let ptr = rawBuf.bindMemory(to: UInt8.self).baseAddress else { return -1 }
            return ogre_mobile_load_hdr_environment(h, ptr, data.count)
        }
    }

    public func loadKtx2Texture(data: Data) -> Int32 {
        guard let h = handle else { return -1 }
        return data.withUnsafeBytes { rawBuf in
            guard let ptr = rawBuf.bindMemory(to: UInt8.self).baseAddress else { return -1 }
            return ogre_mobile_load_ktx2_texture(h, ptr, data.count)
        }
    }

    @discardableResult
    public func playAnimation(clipIndex: UInt32, blendDurationSec: Float = 0.35) -> Int32 {
        guard let h = handle else { return -1 }
        return ogre_mobile_play_animation(h, clipIndex, blendDurationSec)
    }

    public func pickScreenPoint(normX: Float, normY: Float) -> UInt64 {
        guard let h = handle else { return 0 }
        return ogre_mobile_pick_screen_point(h, normX, normY)
    }

    public func pendingImageCount() -> UInt32 {
        guard let h = handle else { return 0 }
        return ogre_mobile_pending_image_count(h)
    }

    @discardableResult
    public func replaceTextureRgba(
        textureId: UInt32,
        width: UInt32,
        height: UInt32,
        rgbaData: Data,
        srgb: Bool = true
    ) -> Int32 {
        guard let h = handle else { return -1 }
        return rgbaData.withUnsafeBytes { rawBuf in
            guard let ptr = rawBuf.bindMemory(to: UInt8.self).baseAddress else { return -1 }
            return ogre_mobile_replace_texture_rgba(h, textureId, width, height, ptr, rgbaData.count, srgb)
        }
    }

    public func setDebugDraw(wireframeAabb: Bool, lightGizmos: Bool) {
        if let h = handle { ogre_mobile_set_debug_draw(h, wireframeAabb, lightGizmos) }
    }

    @discardableResult
    public func loadOgreCompositor(script: String) -> Int32 {
        guard let h = handle else { return -1 }
        return script.withCString { ogre_mobile_load_ogre_compositor(h, $0) }
    }

    @discardableResult
    public func loadOgreParticle(
        script: String,
        x: Float = 0,
        y: Float = 0,
        z: Float = 0,
        materialId: UInt32 = 1
    ) -> Int32 {
        guard let h = handle else { return -1 }
        return script.withCString { ogre_mobile_load_ogre_particle(h, $0, x, y, z, materialId) }
    }

    @discardableResult
    public func gcGpuResources() -> UInt32 {
        guard let h = handle else { return 0 }
        return ogre_mobile_gc_gpu_resources(h)
    }

    @discardableResult
    public func renderOneFrame() -> UInt32 {
        guard let h = handle else { return 0 }
        return ogre_mobile_render_frame(h)
    }

    deinit {
        if let h = handle {
            ogre_mobile_destroy(h)
            handle = nil
        }
    }
}

/// Weak trampoline preventing CADisplayLink from retaining OgreMetalView strongly.
private final class DisplayLinkProxy: NSObject {
    weak var target: OgreMetalView?

    init(target: OgreMetalView) {
        self.target = target
    }

    @objc func onTick(_ link: CADisplayLink) {
        target?.handleDisplayLinkTick(link)
    }
}

/// UIView hosting a CAMetalLayer with safe deferred initialization (waits for non-zero bounds),
/// foreground/background lifecycle protection, and pan/pinch touch orbit gestures.
public final class OgreMetalView: UIView {
    private var engine: OgreMobileEngine?
    private var displayLink: CADisplayLink?
    private var displayLinkProxy: DisplayLinkProxy?
    private var lastPanPoint: CGPoint = .zero
    private var gesturesConfigured = false
    private var pendingEnvPreset: UInt32 = 0
    private var pendingAnimClip: UInt32 = 0
    private var pendingDebugDraw: Bool = false
    private var lastTickTimestamp: CFTimeInterval = 0
    private var smoothedFps: Double = 60.0
    private var frameCounter: UInt32 = 0

    /// Invoked periodically with `(fps, drawCalls)` on the main thread.
    public var onFrameStats: ((Double, UInt32) -> Void)?
    /// Invoked on single tap with the 64-bit picked entity handle (`0` on miss).
    public var onEntityPicked: ((UInt64) -> Void)?

    public override class var layerClass: AnyClass {
        CAMetalLayer.self
    }

    private var metalLayer: CAMetalLayer {
        guard let layer = self.layer as? CAMetalLayer else {
            fatalError("OgreMetalView backing layer must be CAMetalLayer")
        }
        return layer
    }

    private var effectiveScale: CGFloat {
        let screenScale = window?.windowScene?.screen.scale ?? traitCollection.displayScale
        return min(max(screenScale, 1.0), 2.0)
    }

    public func startEngine() {
        guard engine == nil, bounds.width >= 1.0, bounds.height >= 1.0 else { return }

        let scale = effectiveScale
        let width = UInt32(max(1.0, bounds.width * scale))
        let height = UInt32(max(1.0, bounds.height * scale))

        metalLayer.contentsScale = scale
        metalLayer.pixelFormat = .bgra8Unorm

        let eng = OgreMobileEngine(width: width, height: height, dprCap: 2.0)
        guard eng.attach(view: self, width: width, height: height) else { return }
        eng.setEnvironmentPreset(pendingEnvPreset)
        eng.playAnimation(clipIndex: pendingAnimClip, blendDurationSec: 0.0)
        eng.setDebugDraw(wireframeAabb: pendingDebugDraw, lightGizmos: pendingDebugDraw)
        self.engine = eng

        if !gesturesConfigured {
            setupGestures()
            gesturesConfigured = true
        }
        registerLifecycleObservers()

        let proxy = DisplayLinkProxy(target: self)
        let link = CADisplayLink(target: proxy, selector: #selector(DisplayLinkProxy.onTick(_:)))
        link.add(to: .main, forMode: .common)
        displayLinkProxy = proxy
        displayLink = link
    }

    private func setupGestures() {
        let pan = UIPanGestureRecognizer(target: self, action: #selector(onPan(_:)))
        let pinch = UIPinchGestureRecognizer(target: self, action: #selector(onPinch(_:)))
        let tap = UITapGestureRecognizer(target: self, action: #selector(onTap(_:)))
        addGestureRecognizer(pan)
        addGestureRecognizer(pinch)
        addGestureRecognizer(tap)
    }

    public func setEnvironmentPreset(_ preset: UInt32) {
        guard preset != pendingEnvPreset || engine == nil else { return }
        pendingEnvPreset = preset
        engine?.setEnvironmentPreset(preset)
    }

    public func playAnimation(clipIndex: UInt32, blendDurationSec: Float = 0.35) {
        guard clipIndex != pendingAnimClip || engine == nil else { return }
        pendingAnimClip = clipIndex
        engine?.playAnimation(clipIndex: clipIndex, blendDurationSec: blendDurationSec)
    }

    public func setDebugDraw(enabled: Bool) {
        guard enabled != pendingDebugDraw || engine == nil else { return }
        pendingDebugDraw = enabled
        engine?.setDebugDraw(wireframeAabb: enabled, lightGizmos: enabled)
    }

    private func registerLifecycleObservers() {
        NotificationCenter.default.removeObserver(self)
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(onAppWillResignActive),
            name: UIApplication.willResignActiveNotification,
            object: nil
        )
        NotificationCenter.default.addObserver(
            self,
            selector: #selector(onAppDidBecomeActive),
            name: UIApplication.didBecomeActiveNotification,
            object: nil
        )
    }

    public override func layoutSubviews() {
        super.layoutSubviews()
        if bounds.width < 1.0 || bounds.height < 1.0 { return }
        if engine == nil {
            startEngine()
            return
        }
        let scale = Float(effectiveScale)
        metalLayer.contentsScale = CGFloat(scale)
        engine?.resize(
            logicalWidth: UInt32(max(1.0, bounds.width)),
            logicalHeight: UInt32(max(1.0, bounds.height)),
            dpr: scale
        )
    }

    @objc private func onPan(_ gesture: UIPanGestureRecognizer) {
        let point = gesture.translation(in: self)
        if gesture.state == .began {
            lastPanPoint = point
            return
        }
        let dx = Float(point.x - lastPanPoint.x) * 0.008
        let dy = Float(point.y - lastPanPoint.y) * 0.008
        lastPanPoint = point
        engine?.orbitCamera(deltaYaw: -dx, deltaPitch: dy, zoomDelta: 0)
    }

    @objc private func onPinch(_ gesture: UIPinchGestureRecognizer) {
        let zoomDelta = Float(1.0 - gesture.scale) * 2.5
        gesture.scale = 1.0
        engine?.orbitCamera(deltaYaw: 0, deltaPitch: 0, zoomDelta: zoomDelta)
    }

    @objc private func onTap(_ gesture: UITapGestureRecognizer) {
        guard bounds.width > 0, bounds.height > 0 else { return }
        let loc = gesture.location(in: self)
        let nx = Float(loc.x / bounds.width)
        let ny = Float(loc.y / bounds.height)
        let hit = engine?.pickScreenPoint(normX: nx, normY: ny) ?? 0
        onEntityPicked?(hit)
    }

    @objc private func onAppWillResignActive() {
        engine?.pause()
    }

    @objc private func onAppDidBecomeActive() {
        engine?.resume()
    }

    fileprivate func handleDisplayLinkTick(_ link: CADisplayLink) {
        let drawCalls = engine?.renderOneFrame() ?? 0
        if lastTickTimestamp > 0 {
            let dt = link.timestamp - lastTickTimestamp
            if dt > 0.0001 {
                smoothedFps = smoothedFps * 0.9 + (1.0 / dt) * 0.1
            }
        }
        lastTickTimestamp = link.timestamp
        frameCounter &+= 1
        if frameCounter % 15 == 0 {
            onFrameStats?(smoothedFps, drawCalls)
        }
    }

    public func stopEngine() {
        NotificationCenter.default.removeObserver(self)
        displayLink?.invalidate()
        displayLink = nil
        displayLinkProxy = nil
        engine?.detachSurface()
        engine = nil
    }

    deinit {
        stopEngine()
    }
}
#endif
