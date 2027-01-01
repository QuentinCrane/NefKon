package io.github.quentincrane.nefkon

/**
 * Non-destructive adjustment presets (built-in scene starters + user custom presets).
 * Every preset stores standard Desktop v2 TOML recipes + selective module bitmask,
 * so presets are 100% portable across Windows, macOS, and Android.
 */
data class AdjustmentPreset(
    val name: String,
    val category: String,
    val recipe: Recipe,
    val fields: PasteFields = PasteFields.tone(),
    val builtin: Boolean = false,
    val createdMs: Long = 0L,
    val sourceRaw:Boolean?=null
) {
    fun applyTo(target: Recipe, isRaw: Boolean): Recipe =
        fields.apply(target, recipe, isRaw,sourceRaw).copy(bypass = false)
}

internal fun PasteFields.encodeMask(): Int {
    var m = 0
    if (exposure) m = m or 1
    if (whiteBalance) m = m or 2
    if (curves) m = m or 4
    if (geometry) m = m or 8
    if (local) m = m or 16
    if (color) m = m or 32
    if (style) m = m or 64
    return m
}

/** Low seven bits keep the original module mask. Old apps ignore the
 * optional provenance bits, so no SQLite schema/recipe version changes. */
internal fun presetDomainBits(sourceRaw:Boolean?):Int=when(sourceRaw){true->0x80;false->0x100;null->0}
internal fun decodePresetSourceRaw(mask:Int):Boolean?=when(mask and 0x180){0->null;0x80->true;else->false}

internal fun decodePasteFieldsMask(mask: Int): PasteFields = PasteFields(
    exposure = (mask and 1) != 0,
    whiteBalance = (mask and 2) != 0,
    curves = (mask and 4) != 0,
    geometry = (mask and 8) != 0,
    local = (mask and 16) != 0,
    color = (mask and 32) != 0,
    style = (mask and 64) != 0
)

internal object BuiltinPresets {
    /** Built-in independent RAW / portrait / night / highlight recovery starters. */
    val all: List<AdjustmentPreset> = listOf(
        AdjustmentPreset(
            name = "人像自然肤色",
            category = "人像",
            recipe = Recipe(
                style = 5, // 人像
                highlights = -0.22f,
                shadows = 0.16f,
                contrast = -0.04f,
                clarity = -0.06f,
                skinSoftness = 0.22f,
                skinTone = 0.12f,
                colorBoost = 0.06f
            ),
            fields = PasteFields(color = true, style = true),
            builtin = true
        ),
        AdjustmentPreset(
            name = "高 ISO 夜景降噪",
            category = "夜景",
            recipe = Recipe(
                rawDenoise = 55,
                denoise = 0.35f,
                highlights = -0.35f,
                shadows = 0.22f,
                toneEnds = listOf(-0.08f, 0f),
                clarity = 0.08f,
                sharpness = 0.18f
            ),
            fields = PasteFields(color = true, style = true),
            builtin = true
        ),
        AdjustmentPreset(
            name = "逆光高光恢复",
            category = "高动态",
            recipe = Recipe(
                highlights = -0.65f,
                shadows = 0.42f,
                dynamicTone = 0.35f,
                toneEnds = listOf(-0.06f, -0.12f),
                clarity = 0.12f,
                dehaze = 0.10f
            ),
            fields = PasteFields(color = true, style = true),
            builtin = true
        ),
        AdjustmentPreset(
            name = "风光通透立体",
            category = "风光",
            recipe = Recipe(
                style = 6, // 风景
                dynamicTone = 0.30f,
                dehaze = 0.18f,
                colorBoost = 0.18f,
                highlights = -0.25f,
                shadows = 0.18f,
                clarity = 0.15f
            ),
            fields = PasteFields(color = true, style = true),
            builtin = true
        ),
        AdjustmentPreset(
            name = "胶片柔调质感",
            category = "胶片",
            recipe = Recipe(
                style = 1, // 柔和
                curves = listOf(listOf(0.03f, 0.0f, -0.02f), listOf(0.01f, 0f, 0f), listOf(0f, 0f, 0f), listOf(-0.01f, 0f, 0.02f)),
                saturation = -0.08f,
                grain = 0.20f,
                toneEnds = listOf(0.06f, -0.04f)
            ),
            fields = PasteFields(curves = true, color = true, style = true),
            builtin = true
        ),
        AdjustmentPreset(
            name = "黑白高反差纪实",
            category = "单色",
            recipe = Recipe(
                style = 10, // 深色调单色
                contrast = 0.18f,
                highlights = -0.18f,
                shadows = 0.12f,
                clarity = 0.20f,
                grain = 0.14f
            ),
            fields = PasteFields(color = true, style = true),
            builtin = true
        )
    )

    /** Independent Dynamic Range quick levels matching crates/core/src/looks.rs::DYNAMIC_LEVELS. */
    val dynamicLevels: List<Pair<String, Float>> = listOf(
        "关闭" to 0.0f,
        "低" to 0.25f,
        "标准" to 0.50f,
        "高" to 0.75f,
        "极高" to 1.0f
    )
}
