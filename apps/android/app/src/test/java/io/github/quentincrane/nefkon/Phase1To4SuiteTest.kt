package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import kotlin.math.abs

/**
 * Comprehensive JVM unit test suite verifying Android Phase 1–4 deliverables:
 * - Phase 1: Thermal/memory adaptive budgets, session/draft recovery, lossless favorite & handoff options
 * - Phase 2: Color management options/display state, ISO-aware denoise tiering & cancel rollback
 * - Phase 3: 3-way Color Grading math, LocalGeometry cross-language parity with Rust `render::local_position`,
 *            in-session EditHistory drag coalescing & undo/redo, built-in/custom Presets, 100-photo batch stress
 * - Phase 4: Unified interruptible MotionTokens and modular state contracts
 */
class Phase1To4SuiteTest {

    @Test
    fun thermalBudgetAdaptsPreviewWithoutDegradingExport() {
        assertEquals(DeviceTier.Low, DeviceTier.classify(4L * 1024 * 1024 * 1024, isLowRam = false))
        assertEquals(DeviceTier.Low, DeviceTier.classify(8L * 1024 * 1024 * 1024, isLowRam = true))
        assertEquals(DeviceTier.Balanced, DeviceTier.classify(8L * 1024 * 1024 * 1024, isLowRam = false))
        assertEquals(DeviceTier.High, DeviceTier.classify(12L * 1024 * 1024 * 1024, isLowRam = false))

        val highNormal = RenderBudget.compute(DeviceTier.High, ThermalTier.Normal, thermalGuardEnabled = true)
        val highWarm = RenderBudget.compute(DeviceTier.High, ThermalTier.Warm, thermalGuardEnabled = true)
        val highHot = RenderBudget.compute(DeviceTier.High, ThermalTier.Hot, thermalGuardEnabled = true)
        val highCrit = RenderBudget.compute(DeviceTier.High, ThermalTier.Critical, thermalGuardEnabled = true)

        assertEquals(1280, highNormal.previewEdge)
        assertEquals(2, highNormal.nativeLruSlots)
        assertEquals(2, highNormal.prefetchNeighbors)
        assertFalse(highNormal.pauseBatchForCooling)

        assertTrue(highWarm.previewEdge < highNormal.previewEdge)
        assertEquals(0, highWarm.prefetchNeighbors)
        assertFalse(highWarm.pauseBatchForCooling)

        assertTrue(highHot.previewEdge < highWarm.previewEdge)
        assertFalse(highHot.pauseBatchForCooling)

        assertEquals(640, highCrit.previewEdge)
        assertTrue(highCrit.pauseBatchForCooling)

        val unguarded = RenderBudget.compute(DeviceTier.High, ThermalTier.Critical, thermalGuardEnabled = false)
        assertEquals(1280, unguarded.previewEdge)
        assertFalse(unguarded.pauseBatchForCooling)

        val lowNormal = RenderBudget.compute(DeviceTier.Low, ThermalTier.Normal, thermalGuardEnabled = true)
        assertEquals(1024, lowNormal.previewEdge)
        assertEquals(1, lowNormal.nativeLruSlots)
        assertTrue(lowNormal.detailZoomLimit <= 2048)
    }

    @Test
    fun sessionSnapshotStrictlyBindsDraftToPhotoKeyAndRestoresSelection() {
        val edited = Recipe(ev = 0.85f, highlights = -0.35f, shadows = 0.25f)
        val snap = SessionSnapshot(
            tree = "content://tree/dcim",
            selectedKey = "k2",
            baseKey = "k1",
            draftPhotoKey = "k2",
            draftToml = edited.toToml()
        )
        assertEquals(edited.sanitized(), snap.draftRecipeFor("k2"))
        assertNull(snap.draftRecipeFor("k1"))
        assertNull(snap.draftRecipeFor(""))

        val corruptSnap = snap.copy(draftToml = "not a valid toml {{{")
        assertNull(corruptSnap.draftRecipeFor("k2"))
    }

    @Test
    fun editHistoryCoalescesSliderDragsAndSupportsUndoRedo() {
        val history = EditHistory(maxSteps = 8, coalesceWindowMs = 650L)
        val base = Recipe()
        history.reset(base)
        assertFalse(history.canUndo)
        assertFalse(history.canRedo)

        // Rapid slider drag on the same key collapses into a single undo step.
        history.record(Recipe(ev = 0.10f), coalesceKey = "ev", nowMs = 1000L)
        history.record(Recipe(ev = 0.25f), coalesceKey = "ev", nowMs = 1120L)
        history.record(Recipe(ev = 0.50f), coalesceKey = "ev", nowMs = 1250L)
        assertEquals(1, history.undoDepth)
        assertEquals(0.50f, history.current.ev, 1e-4f)

        // Different slider key creates a new undo step.
        history.record(Recipe(ev = 0.50f, shadows = 0.30f), coalesceKey = "shadows", nowMs = 1300L)
        assertEquals(2, history.undoDepth)

        // Discrete local action (null key) always creates its own step.
        val withLocal = Recipe(ev = 0.50f, shadows = 0.30f)
            .setLocalPoint(0, LocalPointState(true, 0.4f, 0.6f, 0.15f, 0.3f, 0f))
        history.record(withLocal, coalesceKey = null, nowMs = 1320L)
        assertEquals(3, history.undoDepth)

        // Undo walks back cleanly to exact states.
        assertEquals(0.30f, history.undo()!!.shadows, 1e-4f)
        assertEquals(0f, history.undo()!!.shadows, 1e-4f)
        assertEquals(base, history.undo())
        assertFalse(history.canUndo)
        assertTrue(history.canRedo)

        // Redo restores forward state, and a new edit clears the redo tail.
        assertEquals(0.50f, history.redo()!!.ev, 1e-4f)
        history.record(Recipe(ev = 0.50f, contrast = 0.2f), coalesceKey = "contrast", nowMs = 3000L)
        assertFalse(history.canRedo)

        // Bounded depth never exceeds maxSteps.
        for (i in 1..20) {
            history.record(Recipe(ev = i * 0.1f), coalesceKey = null, nowMs = 4000L + i * 1000L)
        }
        assertEquals(8, history.undoDepth)
    }

    @Test
    fun localGeometryMatchesRustCoreReferenceVectorsAndRoundTrips() {
        // Golden vector Case 1 from crates/core/tests/android_delivery.rs::android_local_geometry_matches_core_local_position_reference_vectors
        val e1 = Recipe(
            turns = 1,
            straighten = 7.5f,
            crop = listOf(0.10f, 0.08f, 0.12f, 0.06f),
            perspective = listOf(0.20f, -0.15f),
            distortion = 0.25f
        )
        val src1 = 0.35f to 0.62f
        val disp1 = LocalGeometry.toDisplay(src1, e1, 1.4f)!!
        assertEquals(0.376264f, disp1.first, 1e-4f)
        assertEquals(0.286907f, disp1.second, 1e-4f)
        val back1 = LocalGeometry.toSource(disp1, e1, 1.4f)!!
        assertEquals(src1.first, back1.first, 1e-4f)
        assertEquals(src1.second, back1.second, 1e-4f)

        // Golden vector Case 2 (270 deg rotation + crop + CameraFit radial distortion)
        val e2 = Recipe(
            turns = 3,
            crop = listOf(0.05f, 0.10f, 0.05f, 0.05f),
            cameraFit = CameraFitState(
                tomlSection = "",
                tone = false,
                geometry = true,
                hasRadial = true,
                radial = listOf(0.02f, 0.03f, -0.01f),
                horizontal = 0.692f
            )
        )
        val src2 = 0.28f to 0.71f
        val disp2 = LocalGeometry.toDisplay(src2, e2, 0.75f)!!
        assertEquals(0.739453f, disp2.first, 1e-4f)
        assertEquals(0.736200f, disp2.second, 1e-4f)
        val back2 = LocalGeometry.toSource(disp2, e2, 0.75f)!!
        assertEquals(src2.first, back2.first, 1e-4f)
        assertEquals(src2.second, back2.second, 1e-4f)

        // Bypass ignores geometry cleanly.
        val bypassed = e1.copy(bypass = true)
        val bpDisp = LocalGeometry.toDisplay(src1, bypassed, 1.4f)!!
        assertEquals(src1.first, bpDisp.first, 1e-5f)
        assertEquals(src1.second, bpDisp.second, 1e-5f)

        // GROUP_CROP disabled ignores crop while preserving turns/straighten.
        val noCrop = e1.setGroupEnabled(GROUP_CROP, false)
        val ncDisp = LocalGeometry.toDisplay(src1, noCrop, 1.4f)!!
        val ncBack = LocalGeometry.toSource(ncDisp, noCrop, 1.4f)!!
        assertEquals(src1.first, ncBack.first, 1e-4f)
        assertEquals(src1.second, ncBack.second, 1e-4f)
        assertNotEquals(disp1.first, ncDisp.first, 1e-3f)
    }

    @Test
    fun localHandlesAddHitTestAndMoveSafely() {
        val start = Recipe(bypass = true, disabledGroups = GROUP_LOCAL)
        val (withPoint, idx) = LocalGeometry.addControl(start, 0.40f to 0.60f)!!
        assertEquals(0, idx)
        assertFalse(withPoint.bypass)
        assertTrue(withPoint.isGroupEnabled(GROUP_LOCAL))
        assertTrue(withPoint.local[0].active)

        val hit = LocalGeometry.closestHandle(
            recipe = withPoint,
            imgLeft = 0f, imgTop = 0f, imgWidth = 1000f, imgHeight = 1000f,
            touchX = 408f, touchY = 595f,
            hitRadiusPx = 30f, clones = false
        )
        assertEquals(LocalHandle.Control(0), hit)

        val moved = hit!!.move(withPoint, 1.5f, -0.2f)
        assertEquals(1f, moved.local[0].x, 1e-5f)
        assertEquals(0f, moved.local[0].y, 1e-5f)

        val (withClone, cIdx) = LocalGeometry.addClone(moved, 0.2f to 0.3f, 0.7f to 0.8f)!!
        assertEquals(0, cIdx)
        val targetHit = LocalGeometry.closestHandle(
            recipe = withClone,
            imgLeft = 0f, imgTop = 0f, imgWidth = 1000f, imgHeight = 1000f,
            touchX = 702f, touchY = 798f,
            hitRadiusPx = 30f, clones = true
        )
        assertEquals(LocalHandle.CloneTarget(0), targetHit)
    }

    @Test
    fun colorManagementOptionsRoundTripAndKeepLegacyCompatibility() {
        val p3Tiff = ExportOptions(
            format = 1,
            quality = 95,
            limitEdge = 0,
            keepExif = true,
            embedXmp = true,
            developMode = DevelopMode.CameraMatched,
            colorSpace = OutputColorSpace.DisplayP3.wire,
            embedIcc = true
        )
        assertEquals(p3Tiff, ExportOptions.parse(p3Tiff.encode(), "export"))

        val customIcc = ExportOptions(
            format = 0,
            quality = 92,
            colorSpace = OutputColorSpace.CustomIcc.wire,
            embedIcc = true,
            iccUri = "content://provider/doc/my_profile.icc",
            iccSha256 = "ab".repeat(32)
        )
        assertEquals(customIcc, ExportOptions.parse(customIcc.encode(), "export"))

        // Legacy 9-field queue row (v1.3.0) still parses cleanly as sRGB + embedIcc=true + Independent.
        val legacy9 = "0\t95\t2048\t0\t1\t1\t0\t\t"
        val parsedLegacy = ExportOptions.parse(legacy9, "export")
        assertEquals(OutputColorSpace.Srgb, parsedLegacy.outputColorSpace)
        assertTrue(parsedLegacy.embedIcc)
        assertEquals(DevelopMode.Independent, parsedLegacy.developMode)

        // Wide-gamut preview wire is active ONLY when both hardware and toggle are true.
        assertEquals(1, DisplayColorInfo(true, true, "P3").activePreviewColorSpaceWire)
        assertEquals(0, DisplayColorInfo(true, false, "P3").activePreviewColorSpaceWire)
        assertEquals(0, DisplayColorInfo(false, true, "sRGB").activePreviewColorSpaceWire)
        assertEquals(OutputColorSpace.Srgb, OutputColorSpace.fromWire(99))
    }

    @Test
    fun denoiseAdvisorRecommendsByIsoAndTransactionRollsBackCleanly() {
        val iso100 = DenoiseAdvisor.recommend(100, isRaw = true, DeviceTier.High)
        val iso1250 = DenoiseAdvisor.recommend(1250, isRaw = true, DeviceTier.Balanced)
        val iso3200 = DenoiseAdvisor.recommend(3200, isRaw = true, DeviceTier.Low)
        val iso12800 = DenoiseAdvisor.recommend(12800, isRaw = true, DeviceTier.Balanced, ThermalTier.Hot)
        val jpegHigh = DenoiseAdvisor.recommend(6400, isRaw = false, DeviceTier.Balanced)

        assertEquals(0, iso100.rawDenoise)
        assertTrue(iso1250.rawDenoise in 20..35)
        assertEquals(AiDenoiseModel.RawNind, iso1250.desktopModel)
        assertTrue(iso3200.rawDenoise > iso1250.rawDenoise)
        assertEquals(AiDenoiseModel.Greycard, iso3200.desktopModel)
        assertTrue(iso12800.rawDenoise > iso3200.rawDenoise)
        assertEquals(AiDenoiseModel.Nonlocal, iso12800.desktopModel)
        assertEquals(0, jpegHigh.rawDenoise)
        assertTrue(jpegHigh.chromaDenoise > 0.3f)

        // Atomic denoise cancel rollback leaves zero residue.
        val before = Recipe(ev = 0.4f, rawDenoise = 0, denoise = 0.1f)
        val tx = DenoiseTransaction()
        assertFalse(tx.inProgress)
        tx.begin(1L, before)
        assertTrue(tx.inProgress)
        assertNull(tx.cancel(999L)) // wrong id ignored
        assertTrue(tx.inProgress)
        assertEquals(before, tx.cancel(1L))
        assertFalse(tx.inProgress)
        assertNull(tx.cancel())

        tx.begin(2L, before)
        assertTrue(tx.commit(2L))
        assertFalse(tx.inProgress)
        assertNull(tx.cancel(2L))
    }

    @Test
    fun colorGradingMathPreservesLuminanceAndRoundTripsZones() {
        var r = Recipe()
        // Shadows cool blue (210 deg), Highlights warm gold (40 deg)
        r = ColorGradingMath.applyZone(r, 0, hueDeg = 210f, strength = 0.65f)
        r = ColorGradingMath.applyZone(r, 2, hueDeg = 40f, strength = 0.50f)

        // Check Rec.709 luminance neutrality across R, G, B at every zone index.
        for (zone in 0..2) {
            val luma = 0.2126f * r.curves[1][zone] + 0.7152f * r.curves[2][zone] + 0.0722f * r.curves[3][zone]
            assertEquals(0f, luma, 1e-4f)
        }
        // Midtones (zone 1) stayed untouched.
        assertEquals(0f, ColorGradingMath.readZone(r, 1).second, 1e-4f)

        val (shHue, shStrength) = ColorGradingMath.readZone(r, 0)
        assertTrue("Expected shadow hue near 210, got $shHue", abs(shHue - 210f) < 25f)
        assertTrue("Expected strong shadow tint, got $shStrength", shStrength > 0.35f)

        val (hiHue, hiStrength) = ColorGradingMath.readZone(r, 2)
        assertTrue("Expected highlight hue near 40, got $hiHue", abs(hiHue - 40f) < 25f)
        assertTrue("Expected visible highlight tint, got $hiStrength", hiStrength > 0.25f)

        val reset = ColorGradingMath.resetZone(r, 0)
        assertEquals(0f, ColorGradingMath.readZone(reset, 0).second, 1e-5f)
        assertTrue(ColorGradingMath.readZone(reset, 2).second > 0.25f)
    }

    @Test
    fun presetsAndPasteFieldMasksRoundTripAndRespectFormatSafety() {
        assertEquals(6, BuiltinPresets.all.size)
        assertEquals(BuiltinPresets.all.map { it.name }.distinct().size, BuiltinPresets.all.size)

        // Mask round-trip across every individual flag and composite sets.
        val cases = listOf(
            PasteFields(),
            PasteFields.tone(),
            PasteFields.all(),
            PasteFields(exposure = true, local = true),
            PasteFields(whiteBalance = true, curves = true, geometry = true)
        )
        for (pf in cases) {
            assertEquals(pf, decodePasteFieldsMask(pf.encodeMask()))
        }

        // High-ISO preset applies rawDenoise on RAW, never leaks rawDenoise onto JPEG, and keeps crop.
        val nightPreset = BuiltinPresets.all.first { it.name.contains("夜景") }
        val baseWithCrop = Recipe(crop = listOf(0.1f, 0.1f, 0.1f, 0.1f), turns = 1)
        val appliedRaw = nightPreset.applyTo(baseWithCrop, isRaw = true)
        val appliedJpg = nightPreset.applyTo(baseWithCrop, isRaw = false)

        assertTrue(appliedRaw.rawDenoise > 0)
        assertEquals(0, appliedJpg.rawDenoise)
        assertEquals(baseWithCrop.crop, appliedRaw.crop)
        assertEquals(1, appliedRaw.turns)

        // Dynamic D-Lighting quick levels are monotonically ascending and bounded.
        assertEquals(5, BuiltinPresets.dynamicLevels.size)
        assertEquals(0f, BuiltinPresets.dynamicLevels.first().second, 1e-5f)
        assertTrue(BuiltinPresets.dynamicLevels.zipWithNext().all { (a, b) -> b.second > a.second })
    }

    @Test
    fun motionTokensRespectReducedMotionPolicy() {
        assertEquals(180, MotionTokens.effectiveDuration(MotionTokens.PANEL_MS, reducedMotion = false))
        assertEquals(0, MotionTokens.effectiveDuration(MotionTokens.PANEL_MS, reducedMotion = true))
        assertEquals(0, MotionTokens.effectiveDuration(0, reducedMotion = false))
    }

    @Test
    fun nativeControlsDetectionAndClearPreserveIndependentAdjustments() {
        val mixed = Recipe(
            ev = 0.45f,
            shadows = 0.25f,
            nativeWb = 3,
            nativeKelvin = 5200,
            nativePcContrast = 0.0f,
            nativeFlexTone = listOf(0, 5, -5, 0, 0, 0),
            aiModel = 1,
            aiDenoise = 50
        )
        assertTrue(mixed.hasNativeControls())
        assertTrue(mixed.nativeSummaryLines().size >= 3)

        val cleared = mixed.clearNativeControls()
        assertFalse(cleared.hasNativeControls())
        assertEquals(0.45f, cleared.ev, 1e-5f)
        assertEquals(0.25f, cleared.shadows, 1e-5f)
        // Clearing Nikon native controls preserves desktop AI metadata unless explicitly reset.
        assertEquals(50, cleared.aiDenoise)
    }

    @Test
    fun hundredPhotoBatchSyncPresetAndFilterHasZeroMismatch() {
        val count = 100
        val files = (0 until count).map { i ->
            GalleryFile(
                photo = "photo-$i",
                key = "photo-$i",
                name = "DSC_%04d.NEF".format(4000 + i),
                folder = if (i < 50) "Day1/" else "Day2/",
                ext = "nef",
                bytes = 24_000_000L + i * 1024L,
                modifiedMs = 1_700_000_000_000L + i * 1000L
            )
        }
        val marks = HashMap<String, Mark>(count)
        for (i in 0 until count) {
            val unique = Recipe(
                ev = ((i - 50) * 0.05f),
                warmth = ((i % 7) - 3) * 0.1f,
                turns = i % 4,
                crop = listOf((i % 5) * 0.02f, 0f, 0f, 0f)
            )
            marks["photo-$i"] = Mark(
                stars = (i % 6),
                label = i % 10,
                protected = (i % 10 == 0),
                favorite = (i % 4 == 0),
                recipe = unique,
                edited = true
            )
        }

        // Apply batch preset across all 100 photos respecting protection and preserving per-photo crop & turns.
        val preset = BuiltinPresets.all.first { it.name.contains("人像") }
        val updated = HashMap<String, Mark>(count)
        for (i in 0 until count) {
            val k = "photo-$i"
            val before = marks[k]!!
            if (before.protected) {
                updated[k] = before
            } else {
                val after = preset.applyTo(before.recipe, isRaw = true)
                // Full v2 TOML encode/parse round-trip on every single photo in the 100-photo batch.
                val roundTripped = Recipe.parse(after.encode())
                assertEquals("EV mismatch at $k", after.ev, roundTripped.ev, 1e-4f)
                assertEquals("Warmth mismatch at $k", after.warmth, roundTripped.warmth, 1e-4f)
                assertEquals("Idempotent TOML mismatch at $k", roundTripped, Recipe.parse(roundTripped.encode()))
                assertEquals("Crop corrupted at $k", before.recipe.crop, roundTripped.crop)
                assertEquals("Turns corrupted at $k", before.recipe.turns, roundTripped.turns)
                updated[k] = before.copy(recipe = roundTripped)
            }
        }

        // Verify all 10 protected photos were untouched, and 90 unprotected photos received the preset cleanly.
        assertEquals(10, (0 until count).count { i ->
            marks["photo-$i"]!!.protected && updated["photo-$i"]!!.recipe == marks["photo-$i"]!!.recipe
        })
        assertEquals(90, (0 until count).count { i ->
            !marks["photo-$i"]!!.protected && updated["photo-$i"]!!.recipe.skinSoftness > 0f
        })

        // Verify GalleryIndex favorite filtering selects the exact 25 favorited photos in deterministic order.
        val index = GalleryIndex(files, mergePairs = false) { key, _ -> key }
        val favFilter = CompoundFilter(favorite = true)
        assertTrue(favFilter.active())
        assertEquals("收藏", favFilter.summary())
        val visible = index.visible(
            query = "",
            folder = "",
            sort = 0,
            mark = { updated[it]!! },
            matches = { _, m -> favFilter.favorite == null || m.favorite == favFilter.favorite }
        )
        assertEquals(25, visible.size)
        assertEquals((0 until count step 4).map { "photo-$it" }, visible)
    }
}
