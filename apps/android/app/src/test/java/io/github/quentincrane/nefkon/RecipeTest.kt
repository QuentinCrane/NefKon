package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class RecipeTest {
    @Test fun legacyV10AndV12CsvRecipesMigrateCleanly() {
        val old10 = Recipe.parse("41,0,0,0,0,0,0,0,0,0,1,2,3,4,3,2")
        assertEquals(3, old10.turns)
        assertEquals(2, old10.style)
        assertEquals(0.41f, old10.ev, 1e-4f)
        assertEquals(listOf(0.01f, 0.02f, 0.03f, 0.04f), old10.crop)
        assertEquals(listOf(0.04f, 0.01f, 0.02f, 0.03f), old10.rotate(1).crop)
        assertEquals(old10, Recipe.parse(old10.encode()))

        val old12 = Recipe.parse("42,-10,5,20,-15,10,8,12,25,30,5,6,7,8,24,10,15,18,40,22,-48,14,-12,18,5,-8,10,-25,0,15,1,3")
        assertEquals(0.42f, old12.ev, 1e-4f)
        assertEquals(0.24f, old12.mid, 1e-4f)
        assertEquals(-0.48f, old12.distortion, 1e-4f)
        assertEquals(listOf(-0.25f, 0f, 0.15f), old12.curves[0])
        assertEquals(1, old12.turns)
        assertEquals(3, old12.style)
    }

    @Test fun rotatingFourTimesRestoresCropAndPreservesOtherTools() {
        val edit = Recipe(
            crop = listOf(0.08f, 0.12f, 0.05f, 0.10f),
            mid = 0.24f,
            distortion = -0.48f,
            straighten = -3.5f,
            perspective = listOf(0.15f, -0.20f)
        )
        assertEquals(edit, edit.rotate(1).rotate(1).rotate(1).rotate(1))
        assertEquals(edit, edit.rotate(1).rotate(3))
        assertEquals(edit, Recipe.parse(edit.encode()))
    }

    @Test fun fullDesktopV2TomlRoundTripPreservesEveryFieldAndCameraFit() {
        val fitSection = """
            [edits.camera_fit]
            tone = true
            geometry = true
            curve = [0, 2000, 4000, 6000, 8000, 10000, 12000, 14000, 16000, 18000, 20000, 22000, 24000, 26000, 28000, 30000, 32000, 34000, 36000, 38000, 40000, 42000, 44000, 46000, 48000, 50000, 52000, 54000, 56000, 58000, 60000, 62000]
            matrix = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
            radial = [0.01, 0.02, -0.01]
            horizontal = 0.692
            corner_ev = 0.18
            vivid_from_portrait = true

            [edits.camera_fit.color_refinement]
            enabled = true
            coefficients = [[0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0, 0, 0], [0, 0, 0, 0, 0, 0, 0, 0]]

            [edits.camera_fit.chroma]
            enabled = true
            sigma = 512
            edge = 5568
        """.trimIndent()
        val fc = FreeCurveState().insert(0.25f, 0.30f).first.insert(0.75f, 0.85f).first
        val full = Recipe(
            ev = 0.75f, warmth = -0.25f, wbPreset = 3, wbKelvin = 5200, tint = 0.15f,
            mid = 0.10f, shadows = 0.30f, highlights = -0.20f, contrast = 0.20f, saturation = 0.15f,
            bypass = false, disabledGroups = GROUP_WB or GROUP_CURVES, style = 2,
            brightness = 0.05f, dehaze = 0.25f, hue = -12f, colorBoost = 0.20f,
            lch = listOf(0.05f, -0.10f, 0.15f), skinSoftness = 0.30f, skinTone = -0.10f,
            rawDenoise = 35, denoise = 0.40f, sharpness = 1.20f, quickSharp = 0.15f, midSharp = -0.05f,
            clarity = 0.20f, dynamicTone = 0.45f, grain = 0.30f, grainSeed = 12345L, negative = true,
            turns = 2, straighten = -3.2f, perspective = listOf(0.10f, -0.05f),
            cameraFit = CameraFitState(fitSection, tone = false, geometry = true, cornerEv = 0.18f, hasRadial = true, colorRefinement = false, vividFromPortrait = true, chroma = false),
            distortion = 0.15f, vignette = -0.20f, levels = listOf(0.04f, 0.06f), toneEnds = listOf(-0.35f, 0.40f),
            curves = listOf(listOf(0.02f, -0.03f, 0.04f), listOf(0.01f, 0f, -0.01f), listOf(0f, 0.02f, 0f), listOf(-0.02f, 0f, 0.02f)),
            freeCurves = listOf(fc, FreeCurveState(), FreeCurveState(), FreeCurveState()),
            smoothCurves = true,
            crop = listOf(0.05f, 0.06f, 0.07f, 0.08f),
            local = List(8) { if (it == 0) LocalPointState(true, 0.3f, 0.7f, 0.18f, -0.5f, 0.2f) else LocalPointState() },
            patches = List(8) { if (it == 0) ClonePatchState(true, 0.2f, 0.2f, 0.5f, 0.5f, 0.05f) else ClonePatchState() }
        )
        val toml = Mark(stars = 4, label = 6, protected = true, recipe = full, edited = true).recipeText()
        assertTrue(toml.contains("version = 2"))
        assertTrue(toml.contains("protected = true"))
        assertTrue(toml.contains("raw_denoise = 35"))
        assertTrue(toml.contains("smooth_curves = true"))
        assertTrue(toml.contains("tone = false"))

        val parsed = Recipe.parseDocument(toml)
        assertEquals(4, parsed.rating)
        assertEquals(6, parsed.label)
        assertTrue(parsed.protected)
        assertEquals(full.ev, parsed.recipe.ev, 1e-4f)
        assertEquals(full.wbKelvin, parsed.recipe.wbKelvin)
        assertEquals(full.rawDenoise, parsed.recipe.rawDenoise)
        assertEquals(full.hue, parsed.recipe.hue, 1e-4f)
        assertEquals(full.skinSoftness, parsed.recipe.skinSoftness, 1e-4f)
        assertEquals(full.grainSeed, parsed.recipe.grainSeed)
        assertEquals(full.negative, parsed.recipe.negative)
        assertEquals(full.straighten, parsed.recipe.straighten, 1e-4f)
        assertEquals(full.levels, parsed.recipe.levels)
        assertEquals(full.smoothCurves, parsed.recipe.smoothCurves)
        assertEquals(full.freeCurves[0], parsed.recipe.freeCurves[0])
        assertEquals(full.local[0], parsed.recipe.local[0])
        assertEquals(full.patches[0], parsed.recipe.patches[0])
        val fit = parsed.recipe.cameraFit
        assertNotNull(fit)
        assertFalse(fit!!.tone)
        assertTrue(fit.geometry)
        assertEquals(false, fit.colorRefinement)
        assertEquals(true, fit.vividFromPortrait)
        assertEquals(false, fit.chroma)
    }

    @Test fun naturalCubicSplineMatchesCoreMath() {
        val c = FreeCurveState().insert(0.5f, 0.75f).first
        assertEquals(27f / 64f, c.evaluateNatural(0.25f), 1e-5f)
        assertEquals(0.75f, c.evaluateNatural(0.5f), 1e-5f)
        assertEquals(59f / 64f, c.evaluateNatural(0.75f), 1e-5f)
    }

    @Test fun selectivePasteAndBatchGradeUndoPreserveFramingAndLaterEdits() {
        val original = Recipe(turns = 1, crop = listOf(0.1f, 0.1f, 0.2f, 0.2f), rawDenoise = 10)
        val sample = Recipe(ev = 0.75f, saturation = 0.3f, denoise = 0.5f, rawDenoise = 40, turns = 2)
        val afterJpeg = PasteFields.tone().apply(original, sample, isRaw = false)
        assertEquals(0.75f, afterJpeg.ev, 1e-4f)
        assertEquals(1, afterJpeg.turns)
        assertEquals(original.crop, afterJpeg.crop)
        assertEquals(10, afterJpeg.rawDenoise) // Not overwritten on non-RAW

        val afterRaw = PasteFields.tone().apply(original, sample, isRaw = true)
        assertEquals(40, afterRaw.rawDenoise)
        val modifiedLater = afterRaw.copy(turns = 3)
        val undone = PasteFields.reverseBatchGrade(PasteFields.tone(), sample, original, modifiedLater, isRaw = true)
        assertNotNull(undone)
        assertEquals(0f, undone!!.ev, 1e-4f)
        assertEquals(3, undone.turns) // Subsequent geometry edit preserved
        assertNull(PasteFields.reverseBatchGrade(PasteFields.tone(), sample, original, modifiedLater.copy(ev = 1.2f), isRaw = true))
    }

    @Test fun cropEdgeAllowsUpTo95PercentWithOppositeGuard() {
        val r = Recipe().setCropEdge(0, 0.80f).setCropEdge(2, 0.50f)
        assertEquals(0.80f, r.crop[0], 1e-4f)
        assertEquals(0.16f, r.crop[2], 1e-4f)
        assertTrue(r.crop[0] + r.crop[2] <= 0.9601f)
    }

    @Test fun shootingInfoCardAndBurstGroupingMatchDesktop() {
        val info = ShootingInfo(
            make = "NIKON CORPORATION",
            model = "NIKON Z 30",
            time = "2026:12:17 16:41:43",
            subsecond = "04",
            width = 5568,
            height = 3712,
            iso = 400,
            focal = 35.0,
            shutter = 1.0 / 500.0,
            aperture = 0.0,
            exposureBias = -0.5,
            rawSize = 1,
            imageArea = 12,
            shutterMode = 80,
            wb = "AUTO1",
            wbFineA = 0.0,
            wbFineB = 0.0,
            autoKelvin = 4240
        )
        assertEquals(
            listOf(
                "2026/12/17 16:41:43.04",
                "Nikon Z 30",
                "L(5568x3712), DX - 23.0 MB",
                "35mm - ISO 400",
                "1/500秒(自动)  - f/0",
                "-0.5EV - Auto1, 0, 0 (4240K)"
            ),
            info.cardLines(24_161_857L)
        )
        assertNotNull(info.captureTicksMs())

        val base = Recipe(ev = 0.5f, shadows = 0.1f, turns = 1)
        val tweaked = BurstLogic.applyGroupTweak(base, listOf(true, true, false, false, false, false), listOf(0.5f, 20f, 0f, 0f, 0f, 0f), true)
        assertEquals(1.0f, tweaked.ev, 1e-4f)
        assertEquals(0.3f, tweaked.shadows, 1e-4f)
        assertEquals(1, tweaked.turns)
        val reverted = BurstLogic.reverseGroupTweak(listOf(true, true, false, false, false, false), tweaked, base, tweaked.copy(turns = 2))
        assertNotNull(reverted)
        assertEquals(0.5f, reverted!!.ev, 1e-4f)
        assertEquals(2, reverted.turns)
    }

    @Test fun exportOptionsEncodeAndParseRoundTrip() {
        val opts = ExportOptions(format = 1, quality = 90, limitEdge = 2000, shortEdge = true, keepExif = true, embedXmp = false, naming = 0, prefix = "旅行_", suffix = "_交付")
        assertEquals(opts, ExportOptions.parse(opts.encode(), "export"))
        val legacyShare = ExportOptions.parse(null, "share")
        assertEquals(2048, legacyShare.limitEdge)
        assertEquals(0, legacyShare.format)
    }
}
