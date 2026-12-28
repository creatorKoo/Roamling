// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

import Foundation

public enum BuiltInPetKind: String, CaseIterable, Codable, Sendable {
    case mochi
    case ssal

    public var displayName: String {
        switch self {
        case .mochi: "Bori"
        case .ssal: "Ssal"
        }
    }

    fileprivate var manifestID: String { "roamling-\(rawValue)" }

    fileprivate var resourceName: String {
        switch self {
        case .mochi: "mochi-poses"
        case .ssal: "ssal-standard-atlas"
        }
    }
}

/// Loads an authored built-in runtime atlas, or derives a lightweight evaluation atlas
/// from a mascot's four approved key poses when no authored atlas is available.
/// Two decoded sheets for either built-in pet. The original type name remains
/// compatible with existing Bori callers.
///
/// The recolour itself is Rust behind uniffi, and `RoamlingPet` does not link
/// those bindings -- it depends on `RoamlingCore` alone. So the colours arrive
/// as finished pixels and this module stays the assembler it already is.
public struct MochiSheets {
    public let standard: PetImage
    public let extensionSheet: PetImage

    public init(standard: PetImage, extensionSheet: PetImage) {
        self.standard = standard
        self.extensionSheet = extensionSheet
    }
}

public enum MascotPetFactory {
    private static let cellWidth = 192
    private static let cellHeight = 208
    private static let columns = 8
    private static let poseDerivedRows = 4
    private static let authoredRows = 7
    private static let standardRows = 9
    private static let extensionSheetRows = 8

    private enum Pose: Int {
        case idle
        case walkRight
        case sleep
        case caught
    }

    private struct PoseCrop {
        let x: Int
        let y: Int
        let width: Int
        let height: Int
    }

    private struct FrameRecipe {
        let pose: Pose
        let mirrored: Bool
        let yOffset: Double
        let scale: Double
    }

    /// `sheets` supplies the chosen pet's recoloured pixels from the shared Rust engine.
    public static func make(
        _ kind: BuiltInPetKind = .mochi,
        images: any PetImageSourcing,
        sheets: MochiSheets? = nil
    ) -> PetAsset {
        switch kind {
        case .mochi:
            if let atlas = sheets?.standard ?? loadSheet(named: "mochi-standard-atlas", images: images),
               atlas.width == cellWidth * columns,
               atlas.height == cellHeight * standardRows {
                return makeStandardMochi(atlas: atlas, images: images, sheets: sheets)
            }
        case .ssal:
            return makeSsal(images: images, sheets: sheets)
        }

        return makePoseDerivedPet(kind, images: images)
    }

    /// Mochi ships the standard 8x9 Codex/Petdex rows plus an 8x8 extension.
    ///
    /// The two sheets are drawn by an unpublished script, and the timings below
    /// are the manifests in `assets/mochi` transcribed. They are written out
    /// rather than parsed because a built-in has no package directory to read.
    /// The Rust `built_in_mochi_from_images` holds the same list. The nine-row
    /// test pins each track's length, and checks every extension frame lands on
    /// a cell that has art rather than on one of the sheet's three spare cells.
    ///
    /// `idle` overrides the standard 1.10s. Its six frames are one long hold
    /// and a blink, so the standard timing blinks the cat continuously; the
    /// package holds frame zero for 1.2s and spends 0.5s on the blink.
    private static func makeStandardMochi(
        atlas: PetImage,
        images: any PetImageSourcing,
        sheets: MochiSheets? = nil
    ) -> PetAsset {
        let manifest = PetManifest(
            id: BuiltInPetKind.mochi.manifestID,
            displayName: BuiltInPetKind.mochi.displayName,
            description: "Roamling's built-in Bori mascot.",
            spritesheetPath: "builtin://mochi",
            frame: PetFrameManifest(
                width: cellWidth,
                height: cellHeight,
                columns: columns,
                rows: standardRows
            )
        )
        var tracks = StandardPetAnimations.tracks(columns: columns)
        let jumpRow = 4 * columns

        // A finished turn waves. The Petdex `waving` row is authored here for
        // that, and the extension sheet's longer `celebrate` answers ahead of it
        // below. `jumping` is left alone -- it opens a turn.

        tracks["idle"] = track("idle", frames: [
            (0, 1.20), (1, 0.10), (2, 0.10), (3, 0.10), (4, 0.10), (5, 0.10)
        ])

        // Without this, `.landing` falls through to jumping and the pet throws a
        // full celebration every time it is dropped.
        tracks["landing"] = track("landing", frames: [
            (jumpRow + 4, 0.10), (jumpRow + 3, 0.12),
            (jumpRow + 2, 0.10), (jumpRow, 0.18)
        ], loops: false)

        var extensionAtlas: PetImage?
        var extensionColumns = 0
        var extensionRows = 0
        if let sheet = sheets?.extensionSheet ?? loadSheet(named: "mochi-extension-atlas", images: images),
           sheet.width == cellWidth * columns,
           sheet.height == cellHeight * extensionSheetRows {
            extensionAtlas = sheet
            extensionColumns = columns
            extensionRows = extensionSheetRows

            // Frame indices continue past the package grid, so the first cell of
            // the extension sheet is 72. `gaze` is the exception: it points back
            // into the package's own review row and is played faster the closer
            // the pointer gets, so the tail flick doubles as watching.
            let base = columns * standardRows
            tracks["gaze"] = track("gaze", frames:
                (0..<6).map { (8 * columns + $0, 0.172) })
            tracks["sleeping"] = track("sleeping", frames:
                (0..<3).map { (base + $0, 0.667) })
            tracks["caught"] = track("caught", frames:
                (3..<7).map { (base + $0, 0.150) })
            tracks["sitting"] = track("sitting", frames:
                (0..<4).map { (base + columns + $0, 0.600) }, loops: false)
            // `wake` and `stretch` are one capability, and the player only
            // restarts a track when the capability changes, so this runs straight
            // through both states rather than replaying the first half. Fourteen
            // cells over two rows, ending on the seat `idle` begins with.
            let lying: [TimeInterval] = [0.20, 0.24, 0.20, 0.12, 0.12, 0.12, 0.38, 0.30]
            let rising: [TimeInterval] = [0.14, 0.14, 0.18, 0.14, 0.12, 0.08]
            var waking: [(Int, TimeInterval)] = []
            for (offset, duration) in lying.enumerated() {
                waking.append((base + columns * 2 + offset, duration))
            }
            for (offset, duration) in rising.enumerated() {
                waking.append((base + columns * 4 + offset, duration))
            }
            waking.append((0, 0.12))
            tracks["stretching"] = track("stretching", frames: waking, loops: false)
            // The two-pawed cheer: up, two sways at the top, down, 1.2s. The
            // core holds the state for as long as this track lasts.
            let cheer: [(Int, TimeInterval)] = [
                (0, 0.09), (1, 0.09), (2, 0.07), (3, 0.12), (4, 0.15),
                (5, 0.15), (4, 0.15), (5, 0.15), (6, 0.09), (7, 0.14)
            ]
            tracks["celebrate"] = track("celebrate", frames:
                cheer.map { (base + columns * 3 + $0.0, $0.1) }, loops: false)
            // One paw, waved from side to side: a hello or a goodbye.
            let wave: [(Int, TimeInterval)] = [
                (0, 0.12), (1, 0.14), (2, 0.06), (3, 0.14), (2, 0.06), (1, 0.14),
                (2, 0.06), (3, 0.14), (2, 0.06), (1, 0.14), (0, 0.14)
            ]
            tracks["greeting"] = track("greeting", frames:
                wave.map { (base + columns + 4 + $0.0, $0.1) }, loops: false)
            // Thrown: once round in 0.48s, and the other way round to the left.
            tracks["thrown"] = track("thrown", frames:
                (0..<8).map { (base + columns * 5 + $0, 0.06) })
            tracks["thrown-left"] = track("thrown-left", frames:
                (0..<8).map { (base + columns * 5 + (8 - $0) % 8, 0.06) })
            // Down in a heap, then the head goes round twice, slower and slower.
            // As long as the core sits it there (`BehaviorTiming.dizzy`).
            var reeling: [(Int, TimeInterval)] = [(0, 0.16), (1, 0.16)]
            for turn in 0..<9 { reeling.append((2 + turn % 6, 0.12)) }
            reeling += [(5, 0.16), (6, 0.18), (7, 0.22), (2, 0.24)]
            tracks["dizzy"] = track("dizzy", frames:
                reeling.map { (base + columns * 6 + $0.0, $0.1) }, loops: false)
            // Nodding along: strong-weak two-beat groove, `nodBeat` long.
            let nod: [TimeInterval] = [0.22, 0.10, 0.24, 0.18, 0.16, 0.22, 0.18, 0.18]
            tracks["nodding"] = track("nodding", frames:
                nod.enumerated().map { (base + columns * 7 + $0.offset, $0.element) })
        }

        return PetAsset(
            manifest: manifest,
            packageURL: nil,
            atlas: atlas,
            frameWidth: cellWidth,
            frameHeight: cellHeight,
            columns: columns,
            rows: standardRows,
            tracks: tracks,
            behaviorMappings: extensionAtlas == nil ? [:] : [
                "gaze": "gaze", "sleep": "sleeping", "caught": "caught",
                "sit": "sitting", "stretch": "stretching", "celebrate": "celebrate",
                "greet": "greeting", "thrown": "thrown", "thrownLeft": "thrown-left",
                "dizzy": "dizzy", "nod": "nodding"
            ],
            extensionAtlas: extensionAtlas,
            extensionColumns: extensionColumns,
            extensionRows: extensionRows
        )
    }

    private static func makeAuthoredMochi(atlas: PetImage) -> PetAsset {
        let manifest = PetManifest(
            id: BuiltInPetKind.mochi.manifestID,
            displayName: BuiltInPetKind.mochi.displayName,
            description: "Roamling's built-in Bori mascot.",
            spritesheetPath: "builtin://mochi",
            frame: PetFrameManifest(
                width: cellWidth,
                height: cellHeight,
                columns: columns,
                rows: authoredRows
            )
        )

        let idleFrames: [(Int, TimeInterval)] = [
            (0, 1.45), (1, 0.08), (2, 0.07), (3, 0.10),
            (4, 0.07), (5, 0.08), (6, 0.12), (7, 0.20)
        ]
        let walkRightFrames = (8...15).map { ($0, 0.09) }
        let walkLeftFrames = (16...23).map { ($0, 0.09) }
        let hop: [(Int, TimeInterval)] = [
            (48, 0.09), (49, 0.08), (50, 0.10),
            (51, 0.14), (52, 0.10), (53, 0.17)
        ]

        let tracks = [
            "idle": track("idle", frames: idleFrames),
            "running-right": track("running-right", frames: walkRightFrames),
            "running-left": track("running-left", frames: walkLeftFrames),
            "sleeping": track(
                "sleeping",
                frames: [(24, 0.55), (25, 0.55), (26, 0.55), (27, 0.55)]
            ),
            "caught": track(
                "caught",
                frames: [(32, 0.04), (33, 0.08), (34, 0.09), (35, 0.11)],
                loops: false
            ),
            "dragged": track(
                "dragged",
                frames: [(36, 0.10), (37, 0.10), (38, 0.10), (39, 0.10)]
            ),
            "sitting": track("sitting", frames: [(0, 0.8)]),
            "landing": track(
                "landing",
                frames: [(48, 0.08), (49, 0.08), (50, 0.10),
                         (51, 0.14), (52, 0.10), (53, 0.22)],
                loops: false
            ),
            "watching": track("watching", frames: idleFrames),
            "failed": track("failed", frames: [(24, 0.8)]),
            "celebrate": track(
                "celebrate",
                frames: hop + hop + hop + [(53, 0.16)],
                loops: false
            ),
            // The opening hop is one bound, not three: Petdex plays `jumping`
            // when a turn starts and hands back inside a second.
            "jumping": track("jumping", frames: hop, loops: false),
            "stretching": track(
                "stretching",
                frames: [(40, 0.14), (41, 0.15), (42, 0.18),
                         (43, 0.20), (44, 0.15), (45, 0.18)],
                loops: false
            ),
            "waiting": track(
                "waiting",
                frames: [(36, 0.13), (37, 0.13), (38, 0.13), (39, 0.13)]
            ),
            "working": track("working", frames: walkRightFrames),
            "running": track("running", frames: walkRightFrames),
            "waving": track(
                "waving",
                frames: [(36, 0.13), (37, 0.13), (38, 0.13), (39, 0.13)]
            ),
            "review": track("review", frames: idleFrames)
        ]

        return PetAsset(
            manifest: manifest,
            packageURL: nil,
            atlas: atlas,
            frameWidth: cellWidth,
            frameHeight: cellHeight,
            columns: columns,
            rows: authoredRows,
            tracks: tracks
        )
    }

    private static func makePoseDerivedPet(_ kind: BuiltInPetKind, images: any PetImageSourcing) -> PetAsset {
        guard let sheet = loadSheet(named: kind.resourceName, images: images),
              let atlas = makeAtlas(from: sheet, kind: kind) else {
            return PlaceholderPetFactory.make(images: images)
        }

        let manifest = PetManifest(
            id: kind.manifestID,
            displayName: kind.displayName,
            description: "Roamling's built-in \(kind.displayName) mascot.",
            spritesheetPath: "builtin://\(kind.rawValue)",
            frame: PetFrameManifest(
                width: cellWidth,
                height: cellHeight,
                columns: columns,
                rows: poseDerivedRows
            )
        )

        let tracks = [
            // The quick reversible settle reads as a tiny blink/breath without a
            // hard jump back to the resting pose.
            "idle": track(
                "idle",
                frames: [(0, 1.55), (1, 0.09), (2, 0.08), (3, 0.10), (2, 0.08), (1, 0.09)]
            ),
            "running-right": track(
                "running-right",
                frames: [(4, 0.075), (5, 0.075), (6, 0.075), (7, 0.075),
                         (8, 0.075), (7, 0.075), (6, 0.075), (5, 0.075)]
            ),
            "running-left": track(
                "running-left",
                frames: [(9, 0.075), (10, 0.075), (11, 0.075), (12, 0.075),
                         (13, 0.075), (12, 0.075), (11, 0.075), (10, 0.075)]
            ),
            "sleeping": track(
                "sleeping",
                frames: [(14, 0.52), (15, 0.52), (16, 0.52), (15, 0.52)]
            ),
            "caught": track(
                "caught",
                frames: [(17, 0.14), (18, 0.14), (19, 0.14), (18, 0.14)]
            ),
            "dragged": track("dragged", frames: [(17, 0.5)]),
            "sitting": track("sitting", frames: [(20, 0.8)]),
            "landing": track(
                "landing",
                frames: [(21, 0.10), (3, 0.08), (2, 0.08), (1, 0.08), (0, 0.3)],
                loops: false
            ),
            "watching": track("watching", frames: [(22, 0.8)]),
            "failed": track("failed", frames: [(23, 0.8)]),
            // One hop, returning to the exact resting silhouette, held for
            // `waving`'s 0.70s.
            "celebrate": track(
                "celebrate",
                frames: [(24, 0.16), (21, 0.14), (3, 0.12), (0, 0.28)],
                loops: false
            ),
            // A turn opening is one of those hops, not all three.
            "jumping": track(
                "jumping",
                frames: [(24, 0.14), (21, 0.12), (3, 0.10), (0, 0.48)],
                loops: false
            ),
            "stretching": track(
                "stretching",
                frames: [(25, 0.22), (3, 0.08), (2, 0.08), (1, 0.08), (0, 0.3)],
                loops: false
            ),
            "waiting": track(
                "waiting",
                frames: [(17, 0.17), (18, 0.17), (19, 0.17), (18, 0.17)]
            ),
            "working": track(
                "working",
                frames: [(4, 0.09), (5, 0.09), (6, 0.09), (7, 0.09),
                         (8, 0.09), (7, 0.09), (6, 0.09), (5, 0.09)]
            ),
            "running": track(
                "running",
                frames: [(4, 0.09), (5, 0.09), (6, 0.09), (7, 0.09),
                         (8, 0.09), (7, 0.09), (6, 0.09), (5, 0.09)]
            ),
            "waving": track(
                "waving",
                frames: [(17, 0.16), (18, 0.16), (19, 0.16), (18, 0.16)]
            ),
            "review": track("review", frames: [(22, 0.8)])
        ]

        return PetAsset(
            manifest: manifest,
            packageURL: nil,
            atlas: atlas,
            frameWidth: cellWidth,
            frameHeight: cellHeight,
            columns: columns,
            rows: poseDerivedRows,
            tracks: tracks
        )
    }

    /// The two Mochi sheets as they sit on disk, for a caller that wants to
    /// recolour them rather than draw them.
    ///
    /// Encoded bytes, not pixels: the recolour decodes to straight alpha and
    /// maps regions itself, and handing it an already-premultiplied image would
    /// make it undo work that was never needed.
    public static func builtInMochiSheetData() -> (standard: Data, extensionSheet: Data)? {
        guard let standard = sheetData(named: "mochi-standard-atlas"),
              let extensionSheet = sheetData(named: "mochi-extension-atlas") else { return nil }
        return (standard, extensionSheet)
    }

    public static func builtInSsalSheetData() -> (standard: Data, extensionSheet: Data)? {
        guard let standard = sheetData(named: "ssal-standard-atlas"),
              let extensionSheet = sheetData(named: "ssal-extension-atlas") else { return nil }
        return (standard, extensionSheet)
    }

    private static func makeSsal(images: any PetImageSourcing, sheets: MochiSheets?) -> PetAsset {
        func manifestData(_ name: String) -> Data? {
            guard let url = petResourceBundle.url(forResource: name, withExtension: "json", subdirectory: "BuiltInPets")
                ?? petResourceBundle.url(forResource: name, withExtension: "json") else { return nil }
            return try? Data(contentsOf: url)
        }
        guard let data = manifestData("ssal-pet"), let extraData = manifestData("ssal-roamling"),
              let original = try? JSONDecoder().decode(PetManifest.self, from: data),
              let extra = try? JSONDecoder().decode(RoamlingManifest.self, from: extraData),
              let atlas = sheets?.standard ?? loadSheet(named: "ssal-standard-atlas", images: images),
              let extensionAtlas = sheets?.extensionSheet ?? loadSheet(named: "ssal-extension-atlas", images: images)
        else { return PlaceholderPetFactory.make(images: images) }
        let manifest = PetManifest(id: original.id, displayName: BuiltInPetKind.ssal.displayName,
            description: original.description, spriteVersionNumber: original.spriteVersionNumber,
            spritesheetPath: original.spritesheetPath, frame: original.frame, animations: original.animations)
        return (try? PetLoader(images: images).loadBuiltIn(manifest: manifest, extra: extra,
            atlas: atlas, extensionAtlas: extensionAtlas)) ?? PlaceholderPetFactory.make(images: images)
    }

    private static func sheetData(named name: String) -> Data? {
        let resourceURL = ["png", "webp"].lazy.compactMap { ext in
            petResourceBundle.url(forResource: name, withExtension: ext, subdirectory: "BuiltInPets")
                ?? petResourceBundle.url(forResource: name, withExtension: ext)
        }.first
        guard let resourceURL else { return nil }
        return try? Data(contentsOf: resourceURL)
    }

    private static func loadSheet(named name: String, images: any PetImageSourcing) -> PetImage? {
        // WebP keeps the nine-row Mochi atlas under a megabyte and half the
        // size of the equivalent PNG, and ImageIO decodes both.
        let resourceURL = ["png", "webp"].lazy.compactMap { ext in
            petResourceBundle.url(forResource: name, withExtension: ext, subdirectory: "BuiltInPets")
                ?? petResourceBundle.url(forResource: name, withExtension: ext)
        }.first
        guard let resourceURL,
              let decoded = images.decode(contentsOf: resourceURL) else { return nil }
        return decoded
    }

    /// Reached only when the authored sheet for a built-in is missing or the
    /// wrong shape, which is a broken build. Kept working, but unlike the
    /// shipped sheets its pixels are not pinned -- it scales, and a hand-written
    /// nearest-neighbour blit need not land on CoreGraphics' rounding.
    private static func makeAtlas(from sheet: PetImage, kind: BuiltInPetKind) -> PetImage? {
        let crops = cropRects(for: kind)
        guard crops.count == 4,
              crops.allSatisfy({ rect in
                  rect.x >= 0 && rect.y >= 0
                      && rect.x + rect.width <= sheet.width
                      && rect.y + rect.height <= sheet.height
              }) else { return nil }

        let poses = crops.compactMap {
            sheet.cropped(x: $0.x, y: $0.y, width: $0.width, height: $0.height)
        }
        guard poses.count == crops.count else { return nil }

        var canvas = PetImageCanvas(
            width: cellWidth * columns,
            height: cellHeight * poseDerivedRows
        )
        for (index, recipe) in frameRecipes.enumerated() {
            draw(
                poses[recipe.pose.rawValue],
                inCellRow: index / columns,
                column: index % columns,
                mirrored: recipe.mirrored,
                yOffset: recipe.yOffset,
                scale: recipe.scale,
                canvas: &canvas
            )
        }
        return canvas.image()
    }

    /// `yOffset` still lifts the pose off the cell's floor; the canvas counts
    /// rows from the top, so the 5pt footing is measured from the bottom edge.
    private static func draw(
        _ image: PetImage,
        inCellRow row: Int,
        column: Int,
        mirrored: Bool,
        yOffset: Double,
        scale: Double,
        canvas: inout PetImageCanvas
    ) {
        let fit = min(
            Double(cellWidth - 10) / Double(image.width),
            Double(cellHeight - 10) / Double(image.height)
        ) * scale
        let width = Int((Double(image.width) * fit).rounded())
        let height = Int((Double(image.height) * fit).rounded())
        let cellX = column * cellWidth
        let cellBottom = (row + 1) * cellHeight
        canvas.blit(
            image,
            toX: cellX + (cellWidth - width) / 2,
            toY: cellBottom - Int((5 + yOffset).rounded()) - height,
            width: width,
            height: height,
            mirrored: mirrored
        )
    }

    private static func cropRects(for kind: BuiltInPetKind) -> [PoseCrop] {
        switch kind {
        case .mochi:
            [
                PoseCrop(x: 42, y: 332, width: 310, height: 354),
                PoseCrop(x: 408, y: 344, width: 354, height: 344),
                PoseCrop(x: 768, y: 448, width: 356, height: 242),
                PoseCrop(x: 1192, y: 330, width: 306, height: 360)
            ]
        case .ssal: [] // Ssal always uses its approved authored sheets.
        }
    }

    private static var frameRecipes: [FrameRecipe] {
        [
            // 0...3: idle settle / blink-like breathing.
            FrameRecipe(pose: .idle, mirrored: false, yOffset: 0, scale: 1),
            FrameRecipe(pose: .idle, mirrored: false, yOffset: 0.5, scale: 0.999),
            FrameRecipe(pose: .idle, mirrored: false, yOffset: 1, scale: 0.997),
            FrameRecipe(pose: .idle, mirrored: false, yOffset: 1.5, scale: 0.995),

            // 4...8: right-facing waddle, sampled on the way up and down.
            FrameRecipe(pose: .walkRight, mirrored: false, yOffset: 0, scale: 1),
            FrameRecipe(pose: .walkRight, mirrored: false, yOffset: 0.75, scale: 0.998),
            FrameRecipe(pose: .walkRight, mirrored: false, yOffset: 1.5, scale: 0.996),
            FrameRecipe(pose: .walkRight, mirrored: false, yOffset: 2.25, scale: 0.994),
            FrameRecipe(pose: .walkRight, mirrored: false, yOffset: 3, scale: 0.992),

            // 9...13: the same phase sequence, mirrored for left travel.
            FrameRecipe(pose: .walkRight, mirrored: true, yOffset: 0, scale: 1),
            FrameRecipe(pose: .walkRight, mirrored: true, yOffset: 0.75, scale: 0.998),
            FrameRecipe(pose: .walkRight, mirrored: true, yOffset: 1.5, scale: 0.996),
            FrameRecipe(pose: .walkRight, mirrored: true, yOffset: 2.25, scale: 0.994),
            FrameRecipe(pose: .walkRight, mirrored: true, yOffset: 3, scale: 0.992),

            // 14...16: slow reversible sleep breathing.
            FrameRecipe(pose: .sleep, mirrored: false, yOffset: 0, scale: 1),
            FrameRecipe(pose: .sleep, mirrored: false, yOffset: 0, scale: 1.005),
            FrameRecipe(pose: .sleep, mirrored: false, yOffset: 0, scale: 1.01),

            // 17...19: caught/waiting bounce.
            FrameRecipe(pose: .caught, mirrored: false, yOffset: 0, scale: 1),
            FrameRecipe(pose: .caught, mirrored: false, yOffset: 1, scale: 0.997),
            FrameRecipe(pose: .caught, mirrored: false, yOffset: 2, scale: 0.994),

            // 20...25: single-purpose transition anchors.
            FrameRecipe(pose: .idle, mirrored: false, yOffset: -1, scale: 1),
            FrameRecipe(pose: .idle, mirrored: false, yOffset: 10, scale: 0.98),
            FrameRecipe(pose: .idle, mirrored: false, yOffset: 0, scale: 1),
            FrameRecipe(pose: .sleep, mirrored: false, yOffset: 0, scale: 1),
            FrameRecipe(pose: .caught, mirrored: false, yOffset: 12, scale: 0.98),
            FrameRecipe(pose: .idle, mirrored: false, yOffset: 0, scale: 1.015),

            // 26...31: safe non-transparent padding for the rectangular atlas.
            FrameRecipe(pose: .idle, mirrored: false, yOffset: 0, scale: 1),
            FrameRecipe(pose: .walkRight, mirrored: false, yOffset: 0, scale: 1),
            FrameRecipe(pose: .walkRight, mirrored: true, yOffset: 0, scale: 1),
            FrameRecipe(pose: .sleep, mirrored: false, yOffset: 0, scale: 1),
            FrameRecipe(pose: .caught, mirrored: false, yOffset: 0, scale: 1),
            FrameRecipe(pose: .idle, mirrored: false, yOffset: 0, scale: 1)
        ]
    }

    private static func track(
        _ name: String,
        frames: [(Int, TimeInterval)],
        loops: Bool = true
    ) -> PetAnimationTrack {
        PetAnimationTrack(
            name: name,
            frames: frames.map { PetAnimationFrame(index: $0.0, duration: $0.1) },
            loops: loops,
            fallback: "idle"
        )
    }
}
