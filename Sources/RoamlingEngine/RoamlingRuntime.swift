// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

import Foundation
import RoamlingCore
import RoamlingCoreRs
import RoamlingPet

@MainActor
public final class RoamlingRuntime: PetOverlayInputHandling {
    private enum DefaultsKey {
        static let roaming = "roamling.roaming"
        static let avoidPointer = "roamling.avoidPointer"
        static let interactions = "roamling.interactions"
        static let scale = "roamling.scale"
        static let runtimeTuning = "roamling.runtimeTuning"
        static let petPackagePath = "roamling.petPackagePath"
        static let builtInPet = "roamling.builtInPet"
        static let positionX = "roamling.position.x"
        static let positionY = "roamling.position.y"
        static let hasPosition = "roamling.position.exists"
        /// The first list-shaped setting: comma-separated app identifiers, the
        /// same key and the same format on Windows. An absent key gets the
        /// platform defaults; a stored empty string is the user's choice to
        /// watch nothing.
        static let workApps = "roamling.workApps"
        static let workAppLabelPrefix = "roamling.workAppLabel."
        /// Fifteen numbers, five per region. Same key and same text on
        /// Windows, written by the core so a settings file means one thing on
        /// either platform. Absent means the sheet as drawn.
        static let palette = "roamling.palette"
        static let ssalPalette = "roamling.ssalPalette"
    }

    private static let defaultWorkApps = [
        "com.microsoft.Word",
        "com.microsoft.Powerpoint",
        "com.microsoft.Excel",
    ]

    public var isRoamingEnabled: Bool {
        didSet {
            defaults.set(isRoamingEnabled, forKey: DefaultsKey.roaming)
            core.setRoamingEnabled(isRoamingEnabled, at: now())
        }
    }

    public var isPointerAvoidanceEnabled: Bool {
        didSet {
            defaults.set(isPointerAvoidanceEnabled, forKey: DefaultsKey.avoidPointer)
            core.setPointerAvoidanceEnabled(isPointerAvoidanceEnabled)
        }
    }

    public var areInteractionsEnabled: Bool {
        didSet {
            defaults.set(areInteractionsEnabled, forKey: DefaultsKey.interactions)
            if core.setInteractionsEnabled(areInteractionsEnabled) {
                overlay.setEffects([])
                overlay.setInteractionEnabled(false)
            }
        }
    }

    /// A presentation-only switch. It deliberately has no defaults key, so a
    /// fresh launch always brings the pet back.
    public var isHidden = false {
        didSet {
            core.setHidden(isHidden)
            overlay.setVisible(!isHidden)
        }
    }

    /// The apps the user has called work. The pet greets, sits beside and
    /// waves goodbye to these and no others.
    public private(set) var workApps: [String]
    /// What the pet is wearing. The shipped colours until a line says otherwise.
    private var palette: FfiPalette = RustCore.builtInPalette()
    /// Decoded sheets and their region maps, kept across colour changes.
    private var paletteSource: PaletteSheets?
    /// The last recolour, so redrawing the same colours costs nothing.
    private var recoloredSheets: MochiSheets?
    private var ssalPalette: FfiPalette = RustCore.builtInSsalPalette()
    private var ssalPaletteSource: SsalPaletteSheets?
    private var ssalRecoloredSheets: MochiSheets?

    public private(set) var asset: PetAsset
    public private(set) var installedPets: [PetDescriptor]
    public private(set) var selectedBuiltInPet: BuiltInPetKind?
    public private(set) var tuning: RuntimeTuning

    public var currentPetPackagePath: String? { asset.packageURL?.standardizedFileURL.path }
    public var petDisplayName: String { asset.manifest.displayName }
    public var petCoverage: AnimationResolver.Coverage { asset.resolver.coverage }
    public var scale: Double { overlay.scale }

    /// What the pet is doing and where it is standing. Read-only, and read by
    /// tests -- the app watches the pet through the overlay instead.
    public var behaviorState: BehaviorState { core.state }
    /// The picture the last tick chose, for tests that need to see it.
    public private(set) var currentCapability: PetCapability?
    public var position: WorldPoint { core.position }
    /// How many random numbers the pet has spent. Read only by the recorded
    /// session, where it is the fastest way to see two runs part company.
    public var randomDraws: UInt64 { core.randomDraws }
    /// Whether the director still has a walk in progress. Read by the test
    /// that pins arrival, which has to know when settling happened.
    public var isPlacementTravelling: Bool { core.isPlacementTravelling }
    /// In the order they were handed over, which is the order they are shown.
    public var agentIntegrations: [any AgentIntegration] { agents }

    public func agentIntegration(id: String) -> (any AgentIntegration)? {
        agents.first { $0.id == id }
    }

    private let services: PlatformServices
    private let defaults: UserDefaults
    private let now: @Sendable () -> TimeInterval

    private var displayProvider: any DisplayProviding { services.display }
    private var displayChanges: any DisplayChangeObserving { services.displayChanges }
    private var safeZoneProvider: any SafeZoneProviding { services.safeZone }
    private var userIdleProvider: any UserIdleProviding { services.userIdle }
    private var captureProvider: any CaptureProviding { services.capture }
    private var pointerProvider: any PointerProviding { services.pointer }
    private var windowProvider: any WindowProviding { services.window }
    private var focusProvider: any FocusProviding { services.focus }
    private var overlay: any PetOverlayProviding { services.overlay }

    private let catalog: PetCatalog
    private let loader: PetLoader
    private let agents: [any AgentIntegration]

    /// The activity source with no agent behind it. Everything it decides is
    /// in `focus_activity.rs`; this side only samples and forwards.
    private let focusActivity = RustFocusActivity()
    private var focusSampledAt: TimeInterval = -.infinity
    /// Twice a second, the cadence the idle provider already samples at. Both
    /// answers this reads are cached by the OS, so the cost is a comparison.
    private static let focusSampleInterval: TimeInterval = 0.5

    private var displays: [DisplaySnapshot]
    /// Stored in the services so the providers see every move of the origin.
    private var coordinateSpace: DesktopCoordinateSpace {
        get { services.coordinateSpace.current }
        set { services.coordinateSpace.current = newValue }
    }
    private var world: DesktopWorldSnapshot
    private var animationPlayer: PetAnimationPlayer

    /// Everything the pet decides. What is left on this side is the timer, the
    /// defaults, the diagnostics file, the agent subscriptions and the sprite
    /// sheet -- none of which is a decision. `docs/history/windows.md` unit 6c.
    private let core: RustPetLoop

    private var tickTimer: Timer?
    private var activityTasks: [Task<Void, Never>] = []
    private var screenObserver: DisplayChangeSubscription?
    // The capture path. Everything the two-hour outage of 2026-09-15 taught
    // is encoded in these (`docs/capture.md` §3): a failure does not wipe the
    // last good field, a field is only trusted for `fieldLifetime`, a request
    // that does not come back is given up on at `captureDeadline`, and only the
    // request that currently owns the slot may write to it.
    private var cachedLuminance: LuminanceField?
    /// When the field in `cachedLuminance` was actually produced. Separate from
    /// the attempt time so a run of failures cannot masquerade as freshness.
    private var luminanceSucceededAt: TimeInterval = -.infinity
    private var luminanceAttemptedAt: TimeInterval = -.infinity
    private var luminanceStartedAt: TimeInterval = -.infinity
    private var luminanceTask: Task<Void, Never>?
    /// Ownership of the in-flight slot. Bumped whenever the slot is given up on
    /// or torn down, so a completion arriving for an older number is ignored
    /// instead of overwriting whatever came after it.
    private var captureGeneration: UInt64 = 0
    /// Consecutive requests given up on. Drives the backoff: an abandoned call
    /// may still be running inside the OS, and starting another every few
    /// seconds would pile them up.
    private var consecutiveCaptureTimeouts = 0
    /// How long a capture may take before it is given up on. Judged on the
    /// tick, against the injected clock -- not `Task.sleep`, which would be real
    /// time in a test and one more cancellation race in the app.
    private static let captureDeadline: TimeInterval = 5
    /// How long a field is trusted after it was produced. Twice the slowest
    /// refresh cadence: a policy value to tune on real use, not a proven bound.
    private static let fieldLifetime: TimeInterval = 12
    private static let captureBackoffCeiling: TimeInterval = 60
    private var running = false

    /// - Parameters:
    ///   - defaults: Where the user's settings live. A test passes a throwaway
    ///     suite so it neither reads the running app's preferences nor writes
    ///     to them.
    ///   - catalog: Pass `PetCatalog(roots: [])` to keep a test off whatever
    ///     pets happen to be installed on the machine.
    ///   - clock: The monotonic clock everything schedules against. A test
    ///     steps it by hand and calls `tick()`, so a minute of pet behaviour
    ///     costs no wall time and never flakes on a slow machine.
    public init(
        services: PlatformServices,
        agents: [any AgentIntegration] = [],
        defaults: UserDefaults = .standard,
        catalog: PetCatalog = PetCatalog(),
        clock: @escaping @Sendable () -> TimeInterval = { ProcessInfo.processInfo.systemUptime },
        randomSeed: UInt64 = UInt64.random(in: 1...UInt64.max)
    ) {
        self.defaults = defaults
        now = clock
        diagnosticsPath = ProcessInfo.processInfo.environment["ROAMLING_REST_LOG"]
            ?? defaults.string(forKey: "roamling.diagnosticsLog")
        defaults.register(defaults: [
            DefaultsKey.roaming: true,
            DefaultsKey.avoidPointer: true,
            DefaultsKey.interactions: true,
            DefaultsKey.scale: 1.0,
            DefaultsKey.builtInPet: BuiltInPetKind.mochi.rawValue
        ])
        let runtimeTuning = Self.loadRuntimeTuning(defaults: defaults)
        let configuredWorkApps = Self.loadWorkApps(defaults: defaults)
        Self.clearWorkAppLabels(defaults: defaults, except: configuredWorkApps)

        let descriptors = catalog.discover()
        let selectedPath = defaults.string(forKey: DefaultsKey.petPackagePath)
        // Retire the old mascot without touching an independently selected external package.
        if defaults.string(forKey: DefaultsKey.builtInPet) == "fat-mochi" {
            defaults.set(BuiltInPetKind.ssal.rawValue, forKey: DefaultsKey.builtInPet)
        }
        let selectedBuiltInPet = defaults.string(forKey: DefaultsKey.builtInPet)
            .flatMap(BuiltInPetKind.init(rawValue:)) ?? .mochi
        let initialAsset = Self.loadInitialAsset(
            descriptors: descriptors,
            selectedPath: selectedPath,
            builtInPet: selectedBuiltInPet,
            images: services.images,
            loader: PetLoader(images: services.images)
        )

        let displaySet = services.display.currentDisplaySet()
        let initialWorld = DesktopWorldSnapshot(displays: displaySet.displays)
        // Before anything asks the overlay where it is: the providers convert
        // through this box, and the overlay is about to be positioned.
        services.coordinateSpace.current = displaySet.coordinateSpace
        services.overlay.setScale(defaults.double(forKey: DefaultsKey.scale))
        services.overlay.setHitRegionScale(runtimeTuning.hitRegionScale)
        let initialPosition = Self.initialPosition(
            defaults: defaults,
            world: initialWorld,
            objectSize: services.overlay.objectSize
        )

        self.services = services
        self.agents = agents
        self.catalog = catalog
        loader = PetLoader(images: services.images)
        installedPets = descriptors
        asset = initialAsset
        self.selectedBuiltInPet = initialAsset.packageURL == nil ? selectedBuiltInPet : nil
        displays = displaySet.displays
        world = initialWorld
        tuning = runtimeTuning
        animationPlayer = PetAnimationPlayer(asset: initialAsset)
        core = RustPetLoop(
            position: initialPosition,
            tuning: runtimeTuning,
            seed: randomSeed
        )
        workApps = configuredWorkApps
        if let line = defaults.string(forKey: DefaultsKey.palette),
           let stored = RustCore.paletteFromText(line) {
            palette = stored
        }
        if let line = defaults.string(forKey: DefaultsKey.ssalPalette),
           let stored = RustCore.paletteFromText(line) {
            ssalPalette = stored
        }
        isRoamingEnabled = defaults.bool(forKey: DefaultsKey.roaming)
        isPointerAvoidanceEnabled = defaults.bool(forKey: DefaultsKey.avoidPointer)
        areInteractionsEnabled = defaults.bool(forKey: DefaultsKey.interactions)

        core.setDisplays(displaySet.displays)
        core.setObjectSize(services.overlay.objectSize)
        core.setFlags(
            roaming: isRoamingEnabled,
            avoidance: isPointerAvoidanceEnabled,
            interactions: areInteractionsEnabled
        )
        core.setAnimationDurations(
            caught: Self.caughtTransitionDuration(of: initialAsset),
            dragged: Self.draggedCycleDuration(of: initialAsset)
        )
        announceGestures(of: initialAsset)
        core.setNextWanderAt(now() + 2.2)
        // The first asset was made before the stored colour was read, in the
        // bundle's own colours. Without this the menu ticked the remembered
        // colour over a pet that was not wearing it -- and picking it again
        // did nothing, because `apply(palette:)` saw no change.
        if self.selectedBuiltInPet == .ssal {
            refreshSsalColours()
        } else if !isPaletteDefault { reinstallBuiltInPetForPalette() }
    }

    /// Brings the pet up. `drivingTicks` is false for a caller that owns the
    /// clock itself: the timer is the only part of this the runtime does not
    /// have to own, and a caller stepping `tick()` by hand cannot share the run
    /// loop with a timer that steps it too. The recorded-session test needs
    /// that, and so will a shell whose platform already has a frame loop.
    public func start(drivingTicks: Bool = true) {
        guard !running else { return }
        running = true
        // One line per process, so the append-only diagnostics file shows
        // where each run begins. Without it two launches read as one timeline
        // and a fresh process's first successful capture looked like recovery.
        //
        // Written to the file only, not into the in-memory log: it marks a
        // boundary between processes, and the in-memory log is one process by
        // definition. Putting it in the buffer also made it the first entry,
        // which is what every displayed timestamp is relative to.
        let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? "dev"
        appendToDiagnosticsFile(
            timestamp: now(),
            category: "launch",
            message: "pid=\(ProcessInfo.processInfo.processIdentifier) version=\(version)"
        )
        overlay.inputHandler = self
        overlay.setPosition(core.position)
        renderCurrentFrame()
        overlay.setVisible(!isHidden)

        screenObserver = displayChanges.observeDisplayChanges { [weak self] in
            self?.handleDisplayChange()
        }
        startActivitySources()
        if drivingTicks { scheduleNextTick(after: 0.02) }
    }

    public func stop() {
        guard running else { return }
        running = false
        tickTimer?.invalidate()
        tickTimer = nil
        activityTasks.forEach { $0.cancel() }
        dropCapture(reason: "stopped", at: now())
        activityTasks.removeAll()
        agents.forEach { $0.stopReceiving() }
        screenObserver?.cancel()
        screenObserver = nil
        core.clearClickReaction(clearCaughtTransition: false)
        overlay.setInteractionEnabled(false)
        persistPosition()
        overlay.setVisible(false)
    }

    public func reloadCatalog() {
        installedPets = catalog.discover()
    }

    /// The apps the user has had in front lately, most recent first, so the
    /// menu can offer them. This app is never among them.
    public var recentApplications: [String] { focusActivity.recentApplications }

    /// What to call an app identifier in the menu, including a name learned
    /// before this launch when the app is not currently running.
    public func applicationDisplayName(for identifier: String) -> String? {
        // Bundle identifiers keep their case; only Windows lowercases case-insensitive exe names.
        let key = DefaultsKey.workAppLabelPrefix + identifier
        if let label = windowProvider.applicationDisplayName(for: identifier),
           !label.isEmpty, label != identifier {
            if workApps.contains(identifier), defaults.string(forKey: key) != label {
                defaults.set(label, forKey: key)
            }
            return label
        }
        guard let stored = defaults.string(forKey: key),
              !stored.isEmpty, stored != identifier else { return nil }
        return stored
    }

    /// Adds or removes one app. Written as a comma-separated string, including
    /// an empty one so "watch nothing" stays distinct from an absent key and
    /// its defaults.
    public func toggleWorkApp(_ identifier: String) {
        if let index = workApps.firstIndex(of: identifier) {
            workApps.remove(at: index)
        } else {
            workApps.append(identifier)
        }
        defaults.set(workApps.joined(separator: ","), forKey: DefaultsKey.workApps)
    }

    @discardableResult
    public func loadPet(at packageURL: URL) -> Result<Void, Error> {
        do {
            let newAsset = try loader.load(packageAt: packageURL)
            install(asset: newAsset)
            selectedBuiltInPet = nil
            defaults.set(packageURL.standardizedFileURL.path, forKey: DefaultsKey.petPackagePath)
            return .success(())
        } catch {
            return .failure(error)
        }
    }

    public func useBuiltInPet(_ kind: BuiltInPetKind) {
        install(asset: MascotPetFactory.make(kind, images: services.images, sheets: kind == .ssal ? ssalSheets() : mochiSheets()))
        selectedBuiltInPet = kind
        defaults.set(kind.rawValue, forKey: DefaultsKey.builtInPet)
        defaults.removeObject(forKey: DefaultsKey.petPackagePath)
    }

    // ------------------------------------------------------------- palette
    //
    // The Rust types stay behind this wall. `RoamlingShell` renders the menu
    // and depends on this module, not on the generated bindings, so what it
    // sees is plain Swift -- the same reason `RustCore` exists at all.

    /// One row of the colour submenu.
    public struct PaletteOption {
        /// The `Localizable.strings` key, so the words stay in the two files.
        public let key: String
        /// What the row's dot should be painted, built from the same
        /// arithmetic the recolour uses -- otherwise the dot shows a colour
        /// the cat is not wearing.
        public let swatch: PaletteRGB
        public let isSelected: Bool
    }

    public struct PaletteRGB: Equatable, Sendable {
        public let red: UInt8
        public let green: UInt8
        public let blue: UInt8

        public init(red: UInt8, green: UInt8, blue: UInt8) {
            self.red = red
            self.green = green
            self.blue = blue
        }

        fileprivate init(_ colour: FfiColour) {
            self.init(red: colour.red, green: colour.green, blue: colour.blue)
        }

        fileprivate var ffi: FfiColour {
            FfiColour(red: red, green: green, blue: blue)
        }
    }

    /// The three things a cat is made of, each steerable on its own.
    public enum PalettePart: CaseIterable, Sendable {
        case marking
        case body
        case eye

        fileprivate func targets(of palette: FfiPalette) -> FfiPaletteTargets {
            switch self {
            case .marking: return palette.marking
            case .body: return palette.body
            case .eye: return palette.eye
            }
        }

        /// The string key naming this part in the menu.
        public var menuKey: String {
            switch self {
            case .marking: return "palette.section.marking"
            case .body: return "palette.section.body"
            case .eye: return "palette.section.eye"
            }
        }
    }

    public var paletteOptions: [PaletteOption] {
        RustCore.palettePresets().map { preset in
            PaletteOption(
                key: preset.key,
                swatch: PaletteRGB(RustCore.paletteMiddle(preset.palette.marking)),
                isSelected: preset.palette == palette
            )
        }
    }

    /// Whether the current colours are the ones the sheet was drawn in.
    public var isPaletteDefault: Bool { palette == RustCore.builtInPalette() }

    public func paletteOptions(for kind: BuiltInPetKind) -> [PaletteOption] {
        let presets = kind == .ssal ? RustCore.ssalPalettePresets() : RustCore.palettePresets()
        let selected = kind == .ssal ? ssalPalette : palette
        return presets.map {
            PaletteOption(key: $0.key, swatch: PaletteRGB(RustCore.paletteMiddle($0.palette.marking)),
                isSelected: selectedBuiltInPet == kind && currentPetPackagePath == nil && $0.palette == selected)
        }
    }

    public func selectPalettePreset(at index: Int, for kind: BuiltInPetKind = .mochi) {
        if kind == .ssal {
            let presets = RustCore.ssalPalettePresets()
            guard presets.indices.contains(index) else { return }
            ssalPalette = presets[index].palette
            ssalRecoloredSheets = nil
            if ssalPalette == RustCore.builtInSsalPalette() {
                defaults.removeObject(forKey: DefaultsKey.ssalPalette)
            } else {
                defaults.set(RustCore.paletteToText(ssalPalette), forKey: DefaultsKey.ssalPalette)
            }
            if selectedBuiltInPet != .ssal || currentPetPackagePath != nil { useBuiltInPet(.ssal) }
            else { refreshSsalColours() }
            return
        }
        let presets = RustCore.palettePresets()
        guard presets.indices.contains(index) else { return }
        apply(palette: presets[index].palette)
        // The colours are the built-in Mochi's submenu, and a row with a
        // submenu has no click of its own, so choosing a colour is also how
        // that pet is chosen. `apply` skipped the reinstall while another pet
        // was showing; this does it once, with the new colours already set.
        if selectedBuiltInPet != .mochi || currentPetPackagePath != nil {
            useBuiltInPet(.mochi)
        }
    }

    /// Point one region at a picked colour, keeping the width of its shading.
    ///
    /// The arithmetic is the core's: a picker gives one colour and a region is
    /// five numbers, and which of the five it becomes is decided and measured
    /// there. Doing it here would be a second answer to the same question.
    public func aimPalette(_ part: PalettePart, at colour: PaletteRGB) {
        var updated = palette
        let aimed = RustCore.paletteAimedAt(part.targets(of: palette), colour.ffi)
        switch part {
        case .marking: updated.marking = aimed
        case .body: updated.body = aimed
        case .eye: updated.eye = aimed
        }
        apply(palette: updated)
    }

    /// What a part is wearing now, so a picker can open on it.
    public func paletteSwatch(_ part: PalettePart) -> PaletteRGB {
        PaletteRGB(RustCore.paletteMiddle(part.targets(of: palette)))
    }

    /// The five numbers a region is, as a window's sliders see them.
    ///
    /// Ranges match the Windows window so the same drag lands in the same
    /// place. `hueEnd` is the marking's alone -- it is what makes a rainbow,
    /// and a travelling hue on the body or the eyes reads as a mistake.
    public enum PaletteAxis: CaseIterable, Sendable {
        case hue
        case hueEnd
        case dark
        case light
        case chroma

        public var labelKey: String {
            switch self {
            case .hue: return "palette.hue"
            case .hueEnd: return "palette.hueEnd"
            case .dark: return "palette.dark"
            case .light: return "palette.light"
            case .chroma: return "palette.chroma"
            }
        }

        public var range: ClosedRange<Double> {
            switch self {
            case .hue, .hueEnd: return 0...359
            case .dark, .light: return 0...100
            case .chroma: return 0...255
            }
        }

        public func applies(to part: PalettePart) -> Bool {
            self != .hueEnd || part == .marking
        }
    }

    public func paletteValue(_ part: PalettePart, _ axis: PaletteAxis) -> Double {
        let targets = part.targets(of: palette)
        switch axis {
        case .hue: return Double(targets.hue)
        case .hueEnd: return Double(targets.hueEnd)
        case .dark: return Double(targets.lightLow)
        case .light: return Double(targets.lightHigh)
        case .chroma: return Double(targets.chroma)
        }
    }

    public func setPaletteValue(_ part: PalettePart, _ axis: PaletteAxis, _ value: Double) {
        var targets = part.targets(of: palette)
        let clamped = Float(min(max(value, axis.range.lowerBound), axis.range.upperBound))
        switch axis {
        case .hue:
            targets.hue = clamped
            // A hue that does not travel keeps its end with it, or moving the
            // colour of a plain cat would quietly start a sweep.
            if part != .marking || targets.hueEnd == targets.hue { targets.hueEnd = clamped }
        case .hueEnd: targets.hueEnd = clamped
        case .dark: targets.lightLow = clamped
        case .light: targets.lightHigh = clamped
        case .chroma: targets.chroma = clamped
        }
        var updated = palette
        switch part {
        case .marking: updated.marking = targets
        case .body: updated.body = targets
        case .eye: updated.eye = targets
        }
        apply(palette: updated)
    }

    public func resetPalette() {
        apply(palette: RustCore.builtInPalette())
    }

    private func apply(palette newPalette: FfiPalette) {
        guard newPalette != palette else { return }
        palette = newPalette
        recoloredSheets = nil
        // Same rule as the tuning panel: a value equal to the default does not
        // earn a line in the file, or the file freezes today's default.
        if isPaletteDefault {
            defaults.removeObject(forKey: DefaultsKey.palette)
        } else {
            defaults.set(RustCore.paletteToText(newPalette), forKey: DefaultsKey.palette)
        }
        reinstallBuiltInPetForPalette()
    }

    private func reinstallBuiltInPetForPalette() {
        // Each pet restores only its own palette; external packages stay untouched.
        guard currentPetPackagePath == nil,
              selectedBuiltInPet == .mochi else { return }
        install(asset: MascotPetFactory.make(.mochi, images: services.images, sheets: mochiSheets()))
    }

    /// The recoloured sheets, or nil to let the factory read the bundle.
    ///
    /// Decoding and region-mapping is the expensive half and does not depend
    /// on the palette, so the source is kept between changes. A whole recolour
    /// was measured at 38 ms (`docs/palette.md`의 "값" 절).
    private func mochiSheets() -> MochiSheets? {
        if let recoloredSheets { return recoloredSheets }
        guard !isPaletteDefault else { return nil }
        guard let source = paletteSource ?? loadPaletteSource(),
              let recoloured = source.recolored(palette: palette) else { return nil }
        let made = MochiSheets(
            standard: RustCore.petImage(recoloured.standard),
            extensionSheet: RustCore.petImage(recoloured.extension)
        )
        recoloredSheets = made
        return made
    }

    private func loadPaletteSource() -> PaletteSheets? {
        guard let data = MascotPetFactory.builtInMochiSheetData() else { return nil }
        paletteSource = RustCore.decodePaletteSheets(
            standard: data.standard,
            extensionSheet: data.extensionSheet
        )
        return paletteSource
    }

    private func ssalSheets() -> MochiSheets? {
        if let ssalRecoloredSheets { return ssalRecoloredSheets }
        if ssalPaletteSource == nil, let data = MascotPetFactory.builtInSsalSheetData() {
            ssalPaletteSource = RustCore.decodeSsalPaletteSheets(standard: data.standard, extensionSheet: data.extensionSheet)
        }
        guard let source = ssalPaletteSource else { return nil }
        let recoloured = source.recolored(palette: ssalPalette)
        let sheets = MochiSheets(standard: RustCore.petImage(recoloured.standard),
            extensionSheet: RustCore.petImage(recoloured.extension))
        ssalRecoloredSheets = sheets
        return sheets
    }

    private func refreshSsalColours() {
        guard selectedBuiltInPet == .ssal, currentPetPackagePath == nil else { return }
        // Tracks and frame geometry are identical. Keep the player's phase and core reactions.
        asset = MascotPetFactory.make(.ssal, images: services.images, sheets: ssalSheets())
        renderCurrentFrame()
    }

    public func setScale(_ newScale: Double) {
        overlay.setScale(newScale)
        defaults.set(overlay.scale, forKey: DefaultsKey.scale)
        overlay.setPosition(core.setScale(objectSize: overlay.objectSize))
    }

    /// Applies only the values currently exposed for MVP 0/0.5 validation.
    /// Rest and future activity behavior use separate milestone-specific
    /// configuration so this validated interaction preset remains stable.
    public func applyTuning(_ proposed: RuntimeTuning) {
        let normalized = proposed.normalized
        tuning = normalized
        core.applyTuning(normalized, at: now())
        overlay.setHitRegionScale(normalized.hitRegionScale)
        persistRuntimeTuning()
    }

    public func resetTuning() {
        applyTuning(.standard)
    }

    /// Brings every agent that was installed before this build up to the
    /// current handler shape, without asking again. An agent that was never
    /// opted into keeps an untouched config.
    public func repairAgentIntegrationsIfNeeded() {
        for agent in agents { _ = agent.repairIfNeeded() }
    }

    public func testAgentReaction(id: String) {
        testAgentReaction(sourceID: "\(id):test")
    }

    private func testAgentReaction(sourceID: String) {
        handleActivityEvent(CompanionEvent(
            sourceID: sourceID,
            sourceType: .agent,
            timestamp: now(),
            kind: .activityStarted,
            intensity: 0.55,
            context: .working,
            locationHint: windowProvider.currentActivityLocationHint()
        ))
        DispatchQueue.main.asyncAfter(deadline: .now() + 3) { [weak self] in
            guard let self else { return }
            self.handleActivityEvent(CompanionEvent(
                sourceID: sourceID,
                sourceType: .agent,
                timestamp: now(),
                kind: .achievement,
                intensity: 0.55,
                context: .working
            ))
        }
    }

    public func petOverlayPointerDown(at pointer: WorldPoint) {
        apply(core.pointerDown(at: pointer, now: now()))
    }

    public func petOverlayPointerDragged(to pointer: WorldPoint, distance: Double) {
        apply(core.pointerDragged(to: pointer, distance: distance, now: now()))
    }

    public func petOverlayPointerUp(at pointer: WorldPoint, wasDragged: Bool) {
        apply(core.pointerUp(at: pointer, wasDragged: wasDragged, now: now()))
    }

    /// Carries out what a click or a drag decided. Nothing here re-decides.
    private func apply(_ interaction: RustPetLoop.Interaction) {
        if let enabled = interaction.setInteractionEnabled {
            overlay.setInteractionEnabled(enabled)
        }
        updateAnimation(
            capability: interaction.capability,
            pointerDegrees: interaction.lookDirectionDegrees
        )
        overlay.setPosition(interaction.position)
        if interaction.render { renderCurrentFrame() }
        if interaction.persistPosition { persistPosition() }
        if let interval = interaction.rescheduleAfter, running {
            scheduleNextTick(after: interval)
        }
    }

    private func tickTimerFired() {
        guard running else { return }
        autoreleasepool { tick() }
        scheduleNextTick(after: core.preferredTickInterval(at: now()))
    }

    /// Advances the pet by one step and returns, without arming the next one.
    /// The app never calls this directly -- its timer does -- but it is what
    /// lets a test drive the whole loop against a clock it controls.
    ///
    /// Gather, decide, apply. Only the gathering and the applying are here now:
    /// what the pet does about any of it is `pet_runtime.rs`.
    public func tick() {
        let now = self.now()
        sampleWorkingApplication(at: now)
        // Two questions have to go back out mid-tick. This is the first: an
        // accessibility query is a synchronous round trip, so it only runs
        // while there is a window whose caret the answer would move the pet
        // away from -- and only the core knows whether there is one.
        let wantsFocus = core.beginTick(at: now)
        let focusAuthorized = focusProvider.isAuthorized
        let didQueryFocus = wantsFocus && focusAuthorized
        let queriedFocus = didQueryFocus ? focusProvider.currentFocus() : nil

        let pointer = pointerProvider.currentPointer(at: now)
        expireCaptureIfOverdue(at: now)
        core.setLuminance(judgeableLuminance(at: now))
        let output = core.finishTick(
            at: now,
            pointer: pointer.position,
            primaryButtonDown: pointer.primaryButtonDown,
            userIdleDuration: userIdleProvider.idleDuration(at: now),
            captureAuthorized: captureProvider.isAuthorized,
            focusAuthorized: focusAuthorized,
            didQueryFocus: didQueryFocus,
            queriedFocus: queriedFocus,
            pointerIsOverPet: overlay.containsPet(atWorldPoint: pointer.position),
            affectionHeld: pointer.affectionHeld
        )
        currentCapability = output.capability

        for line in output.diagnostics {
            record(line.category, line.message, at: now)
        }
        // The second question: a capture is far heavier again, and the
        // permission, the task and the throttle are all this side's.
        for request in output.luminanceRequests {
            requestLuminanceRefresh(at: now, near: request.region, every: request.interval)
        }
        if output.persistPosition { persistPosition() }

        overlay.setInteractionEnabled(output.interactionEnabled)
        // The time since the last tick was spent on the picture that was up, so
        // it is spent before the new one goes on; the other way round every new
        // track began a tick in.
        animationPlayer.update(deltaTime: output.deltaTime * output.locomotionRate)
        updateAnimation(
            capability: output.capability,
            pointerDegrees: output.lookDirectionDegrees
        )
        overlay.setEffects(core.effectFrames)
        overlay.setPosition(output.position)
        renderCurrentFrame()
    }

    /// Whether the pet is on duty, which takes a window and not merely a source.
    ///
    /// Both roaming and rest stand down while this is true, so keying it on the
    /// source alone froze the pet outright whenever an event arrived without a
    /// window to watch: nothing to sit beside, nowhere to stroll, and no seat
    /// for the decision table to call worth sleeping on. An agent it cannot
    /// locate is not a reason for the pet to stand still.
    public var isWatchingWindow: Bool { core.isWatchingWindow }

    /// Whether restarting now to put an update in place would go unnoticed.
    /// The core decides, so Windows asks the same question.
    public var isQuietForRestart: Bool { core.isQuietForRestart(at: now()) }

    /// Why the pet is doing what it is doing, kept in memory and copyable from
    /// the menu. Standing and sitting look identical from outside the app, so
    /// without this the only way to tell them apart was to add a log and ship a
    /// build.
    private var diagnostics = DiagnosticsLog()
    /// Mirrors the same entries to a file when a path is set, for a session too
    /// long to hold in the buffer.
    ///
    ///     defaults write dev.roamling.app roamling.diagnosticsLog /tmp/pet.log
    private let diagnosticsPath: String?

    public var diagnosticsText: String {
        diagnostics.text(now: now())
    }

    /// The updater's steps, in the same log as the pet's. On 2026-09-23 the
    /// moment an update replaced the bundle had to be worked out from file
    /// dates, because nothing here said so (`docs/capture.md` §2).
    public func recordUpdate(_ message: String) {
        record("update", message, at: now())
    }

    private func record(_ category: String, _ message: String, at timestamp: TimeInterval) {
        guard diagnostics.record(category, message, at: timestamp) else { return }
        appendToDiagnosticsFile(timestamp: timestamp, category: category, message: message)
    }

    /// The one place the diagnostics file is written. Append-only and never
    /// truncated, so successive launches stack up in it -- which is why the
    /// `launch` line exists.
    private func appendToDiagnosticsFile(timestamp: TimeInterval, category: String, message: String) {
        guard let path = diagnosticsPath,
              let data = String(
                format: "%.1f %@ %@\n", timestamp, category, message
              ).data(using: .utf8) else { return }
        if let handle = FileHandle(forWritingAtPath: path) {
            handle.seekToEndOfFile()
            try? handle.write(contentsOf: data)
            try? handle.close()
        } else {
            try? data.write(to: URL(fileURLWithPath: path))
        }
    }

    private func scheduleNextTick(after interval: TimeInterval) {
        tickTimer?.invalidate()
        // `.common` so the pet keeps moving through a menu tracking loop or a
        // window resize, which would otherwise starve the default mode.
        let timer = Timer(timeInterval: max(0.01, interval), repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.tickTimerFired() }
        }
        tickTimer = timer
        RunLoop.main.add(timer, forMode: .common)
    }

    private func startActivitySources() {
        for agent in agents {
            startActivitySource(
                start: agent.startReceiving,
                stream: agent.makeEventStream()
            )
        }
    }

    private func startActivitySource(
        start: () throws -> Void,
        stream: AsyncStream<CompanionEvent>
    ) {
        do {
            try start()
            activityTasks.append(Task { [weak self] in
                for await event in stream {
                    guard !Task.isCancelled else { break }
                    self?.handleActivityEvent(event)
                }
            })
        } catch {
            // Receiver state is shown in the menu. Both integrations swallow
            // loopback delivery failures and never block agent work.
        }
    }

    /// Asks the desk what the user is doing and lets the core say what that
    /// means. Both readings are cheap and cached by the OS; the throttle is
    /// here so that a sixty-per-second tick does not turn them into a poll.
    ///
    /// Whatever comes back goes down the state path. The shell adds the one
    /// platform fact the translator cannot know: where the watched window is.
    private func sampleWorkingApplication(at timestamp: TimeInterval) {
        guard timestamp - focusSampledAt >= Self.focusSampleInterval else { return }
        focusSampledAt = timestamp
        let frontmost = windowProvider.frontmostApplicationIdentifier()
        let watched = frontmost.map(workApps.contains) ?? false
        let declarations = focusActivity.observe(
            application: frontmost,
            watched: watched,
            secondsSinceKey: userIdleProvider.keyboardIdleDuration(at: timestamp),
            at: timestamp
        )
        let hint = watched ? windowProvider.currentActivityLocationHint() : nil
        for declaration in declarations {
            let located = declaration.located(at: declaration.focused ? hint : nil)
            for request in core.declareState(located, at: timestamp) {
                requestLuminanceRefresh(
                    at: timestamp,
                    near: request.region,
                    every: request.interval
                )
            }
        }
    }

    private func handleActivityEvent(_ event: CompanionEvent) {
        let now = self.now()
        // The window query costs a synchronous round trip, so the rule for
        // whether it is worth making lives with the decision and the call
        // stays here.
        let hint = event.locationHint
            ?? (RustCore.wantsWindowHint(event.kind)
                ? windowProvider.currentActivityLocationHint()
                : nil)
        let located = CompanionEvent(
            id: event.id,
            sourceID: event.sourceID,
            sourceType: event.sourceType,
            timestamp: event.timestamp,
            kind: event.kind,
            intensity: event.intensity,
            context: event.context,
            locationHint: hint,
            metadata: event.metadata
        )
        for request in core.handleActivityEvent(located, at: now) {
            requestLuminanceRefresh(at: now, near: request.region, every: request.interval)
        }
    }

    /// Accessibility stays off until the user turns it on from the menu, so the
    /// app never prompts merely because it launched.
    public var isAccessibilityAuthorized: Bool { focusProvider.isAuthorized }

    @discardableResult
    public func requestAccessibilityAuthorization() -> Bool {
        focusProvider.requestAuthorization()
    }

    /// Visual placement stays off until the user turns it on from the menu.
    public var isScreenCaptureAuthorized: Bool { captureProvider.isAuthorized }

    @discardableResult
    public func requestScreenCaptureAuthorization() -> Bool {
        captureProvider.requestAuthorization()
    }

    /// The field the core may judge by: the last one produced, only while the
    /// permission holds and it is younger than `fieldLifetime`. A stale field
    /// is worse than none -- placement treats any field as having seen the
    /// screen, and a two-hour-old one would call a paragraph empty.
    private func judgeableLuminance(at now: TimeInterval) -> LuminanceField? {
        guard captureProvider.isAuthorized,
              let field = cachedLuminance,
              now - luminanceSucceededAt <= Self.fieldLifetime else { return nil }
        return field
    }

    /// The interval already has the resting slow-down folded in: what is left
    /// here is the permission, the task and the throttle, none of which is a
    /// decision the pet makes.
    private func requestLuminanceRefresh(
        at timestamp: TimeInterval,
        near region: WorldRect,
        every interval: TimeInterval
    ) {
        guard captureProvider.isAuthorized,
              luminanceTask == nil,
              let display = world.display(containing: region.center)
                ?? world.nearestDisplay(to: region.center) else { return }
        // Doubled per consecutive timeout, capped. The abandoned calls may
        // still be running in the OS; this is what keeps them from stacking.
        let backoff = min(
            interval * pow(2.0, Double(consecutiveCaptureTimeouts)),
            Self.captureBackoffCeiling
        )
        guard timestamp - luminanceAttemptedAt >= backoff else { return }
        luminanceAttemptedAt = timestamp
        luminanceStartedAt = timestamp
        captureGeneration &+= 1
        let generation = captureGeneration
        luminanceTask = Task { [weak self] in
            guard let provider = self?.captureProvider else { return }
            let outcome = await provider.captureLuminanceField(for: display)
            self?.captureCompleted(outcome, generation: generation)
        }
    }

    /// Runs on the tick, so the deadline is judged by the same clock as
    /// everything else and a test can advance it.
    private func expireCaptureIfOverdue(at now: TimeInterval) {
        guard luminanceTask != nil, now - luminanceStartedAt >= Self.captureDeadline else { return }
        let stage = captureProvider.inFlightStage ?? "unknown"
        // Cooperative only: a ScreenCaptureKit call ignores this. What frees
        // the slot is the generation bump below, which orphans the late answer.
        luminanceTask?.cancel()
        luminanceTask = nil
        captureGeneration &+= 1
        consecutiveCaptureTimeouts += 1
        record("capture-request", "timed out (\(stage))", at: now)
    }

    private func captureCompleted(_ outcome: CaptureOutcome, generation: UInt64) {
        let now = now()
        guard generation == captureGeneration else {
            // Given up on, or torn down, since this was sent. Its answer is
            // for a slot that has moved on -- possibly to a newer request.
            record("capture-request", "late completion ignored", at: now)
            return
        }
        luminanceTask = nil
        switch outcome {
        case let .field(field):
            cachedLuminance = field
            luminanceSucceededAt = now
            consecutiveCaptureTimeouts = 0
            record("capture-request", "ok", at: now)
        case let .failed(reason):
            // The last good field stays; `judgeableLuminance` retires it by
            // age. Wiping it here is what turned one bad capture into a blind
            // pet.
            record("capture-request", "failed: \(reason)", at: now)
        }
    }

    /// Forgets the field and orphans whatever is in flight. For the two
    /// events after which the old field is wrong rather than merely stale:
    /// the displays moved, or the runtime stopped.
    private func dropCapture(reason: String, at now: TimeInterval) {
        // Only worth a line when something was actually let go of. With
        // capture off there is never a request or a field, and a display
        // change would otherwise write "dropped" about nothing.
        let hadSomething = luminanceTask != nil || cachedLuminance != nil
        luminanceTask?.cancel()
        luminanceTask = nil
        captureGeneration &+= 1
        cachedLuminance = nil
        luminanceSucceededAt = -.infinity
        if hadSomething {
            record("capture-request", "dropped: \(reason)", at: now)
        }
    }

    private func updateAnimation(capability: PetCapability, pointerDegrees: Double?) {
        animationPlayer.setCapability(capability)
        animationPlayer.setLookDirection(degrees: pointerDegrees)
    }

    private func renderCurrentFrame() {
        overlay.setFrameImage(asset.frameImage(at: animationPlayer.currentFrameIndex))
    }

    private func handleDisplayChange() {
        // Converted through the old space before the new one replaces it: the
        // pet is where it looked, not where its coordinates happen to land.
        let oldAppKitPoint = coordinateSpace.pointToAppKit(core.position)
        let displaySet = displayProvider.currentDisplaySet()
        guard !displaySet.displays.isEmpty else { return }
        displays = displaySet.displays
        coordinateSpace = displaySet.coordinateSpace
        world = DesktopWorldSnapshot(displays: displays)
        // The field was of a layout that no longer exists.
        dropCapture(reason: "display change", at: now())
        let clamped = core.handleDisplayChange(
            displays: displays,
            carrying: coordinateSpace.pointFromAppKit(oldAppKitPoint),
            at: now()
        )
        overlay.setPosition(clamped)
        persistPosition()
    }

    private func install(asset newAsset: PetAsset) {
        asset = newAsset
        core.clearClickReaction(clearCaughtTransition: true)
        overlay.setEffects([])
        animationPlayer = PetAnimationPlayer(asset: newAsset)
        core.setAnimationDurations(
            caught: Self.caughtTransitionDuration(of: newAsset),
            dragged: Self.draggedCycleDuration(of: newAsset)
        )
        announceGestures(of: newAsset)
        updateAnimation(
            capability: PetCapabilityMapping.capability(
                for: core.state,
                velocityDX: 0,
                isCaughtTransitionActive: false
            ),
            pointerDegrees: nil
        )
        renderCurrentFrame()
    }

    /// How long the pet stays in the caught pose before it starts scrabbling.
    /// Capped because a pet held still for a whole second reads as stuck.
    private static func caughtTransitionDuration(of asset: PetAsset) -> TimeInterval {
        guard let track = asset.resolver.resolve(.caught), !track.loops else { return 0 }
        return min(track.frames.reduce(0) { $0 + $1.duration }, 0.8)
    }

    /// How long the cheer and the wave last depends on what this pet drew for them.
    private func announceGestures(of asset: PetAsset) {
        if let track = asset.resolver.resolve(.celebrate) {
            core.setCelebrateTrack(name: track.name, seconds: track.frames.reduce(0) { $0 + $1.duration })
        }
        if let track = asset.resolver.resolve(.greet) {
            core.setGreetTrack(name: track.name, seconds: track.frames.reduce(0) { $0 + $1.duration })
        }
    }

    private static func draggedCycleDuration(of asset: PetAsset) -> TimeInterval {
        guard let track = asset.resolver.resolve(.dragged) else { return 0.4 }
        let duration = track.frames.reduce(0) { $0 + $1.duration }
        return min(max(duration, 0.3), 0.8)
    }

    private func persistPosition() {
        defaults.set(core.position.x, forKey: DefaultsKey.positionX)
        defaults.set(core.position.y, forKey: DefaultsKey.positionY)
        defaults.set(true, forKey: DefaultsKey.hasPosition)
    }

    /// Writes down the values the user moved and forgets the rest.
    ///
    /// Writing all eleven meant that opening the panel once sealed a machine
    /// off from every later change to any of them -- a stored value wins, so
    /// whichever defaults were current that day became permanent. It was
    /// "Reset Defaults" that wrote the file, which put the most careful users
    /// furthest out of reach.
    ///
    /// The stored form is the same JSON object as before with the untouched
    /// keys left out, so nothing needs migrating in either direction: the
    /// decoder already fills a missing key from the default, which is what it
    /// was written to do when a field is added, and a full object from an older
    /// build still reads here.
    private func persistRuntimeTuning() {
        let changed = tuning.changesFromStandard
        guard !changed.isEmpty else {
            // Removed rather than stored empty. A key that is gone lets the
            // default answer, which is the whole point, and this is where
            // "Reset Defaults" lands.
            defaults.removeObject(forKey: DefaultsKey.runtimeTuning)
            return
        }
        var stored: [String: Double] = [:]
        for (key, value) in changed { stored[key.rawValue] = value }
        guard let data = try? JSONEncoder().encode(stored) else { return }
        defaults.set(data, forKey: DefaultsKey.runtimeTuning)
    }

    /// Reads whatever is there -- every key, some of them, or none.
    private static func loadRuntimeTuning(defaults: UserDefaults) -> RuntimeTuning {
        guard let data = defaults.data(forKey: DefaultsKey.runtimeTuning),
              let decoded = try? JSONDecoder().decode(RuntimeTuning.self, from: data) else {
            return .standard
        }
        return decoded.normalized
    }

    private static func loadWorkApps(defaults: UserDefaults) -> [String] {
        guard let stored = defaults.string(forKey: DefaultsKey.workApps) else {
            return defaultWorkApps
        }
        return stored
            .split(separator: ",")
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
    }

    private static func clearWorkAppLabels(defaults: UserDefaults, except workApps: [String]) {
        for key in defaults.dictionaryRepresentation().keys
            where key.hasPrefix(DefaultsKey.workAppLabelPrefix) {
            let identifier = String(key.dropFirst(DefaultsKey.workAppLabelPrefix.count))
            if !workApps.contains(identifier) {
                defaults.removeObject(forKey: key)
            }
        }
    }

    private static func initialPosition(
        defaults: UserDefaults,
        world: DesktopWorldSnapshot,
        objectSize: WorldSize
    ) -> WorldPoint {
        if defaults.bool(forKey: DefaultsKey.hasPosition) {
            let saved = WorldPoint(
                x: defaults.double(forKey: DefaultsKey.positionX),
                y: defaults.double(forKey: DefaultsKey.positionY)
            )
            return world.clamp(saved, objectSize: objectSize)
        }
        guard let display = world.displays.first else { return .zero }
        let safe = display.visibleFrame.insetBy(
            dx: objectSize.width / 2 + 24,
            dy: objectSize.height / 2 + 18
        )
        return WorldPoint(x: safe.maxX, y: safe.maxY)
    }

    private static func loadInitialAsset(
        descriptors: [PetDescriptor],
        selectedPath: String?,
        builtInPet: BuiltInPetKind,
        images: any PetImageSourcing,
        loader: PetLoader
    ) -> PetAsset {
        if let selectedPath,
           let selected = descriptors.first(where: {
               $0.packageURL.standardizedFileURL.path == URL(fileURLWithPath: selectedPath).standardizedFileURL.path
           }),
           let loaded = try? loader.load(packageAt: selected.packageURL) {
            return loaded
        }
        return MascotPetFactory.make(builtInPet, images: images)
    }
}
