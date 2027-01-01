package io.github.quentincrane.nefkon

/** The recipe field stays stable; the UI describes the processing stage.
 * A rendered image has no sensor exposure or camera white-balance parameters. */
internal enum class PhotoEditCapability(
    val exposureLabel: String,
    val exposureUnit: String,
    val exposureToggle: String,
    val exposureEnable: String,
    val autoToneLabel: String,
    val rawControls: Boolean
) {
    Raw("RAW 曝光", " EV", "启用 RAW 曝光", "启用 RAW 曝光", "自动影调", true),
    Raster("后期亮度", "", "启用后期亮度", "启用后期亮度", "自动亮度", false);

    fun setExposure(recipe: Recipe, value: Float): Recipe =
        recipe.copy(ev=value.coerceIn(-5f,5f))

    companion object {
        fun of(raw: Boolean) = if(raw) Raw else Raster
    }
}
