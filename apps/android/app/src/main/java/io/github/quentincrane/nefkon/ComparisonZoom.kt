package io.github.quentincrane.nefkon

/** A linked comparison uses the existing shared viewport; only valid image
 * hits toggle it, and a fit-to-zoom transition keeps the tapped pixel fixed. */
internal fun comparisonTapZoom(
    current: Viewport, tapX: Float, tapY: Float, width: Float, height: Float,
    imageWidth: Int, imageHeight: Int
): Viewport? {
    val fit=MaskViewport.fit(width,height,imageWidth,imageHeight) ?: return null
    if (!tapX.isFinite() || !tapY.isFinite() || !current.zoom.isFinite() || current.zoom<1f) return null
    val shownW=fit.width*current.zoom
    val shownH=fit.height*current.zoom
    val left=width/2f+current.x*width-shownW/2f
    val top=height/2f+current.y*height-shownH/2f
    if(tapX !in left..left+shownW || tapY !in top..top+shownH) return null
    if(current.zoom>1.01f) return Viewport()
    val z=2f
    return Viewport(z,(.5f-tapX/width)*(z-1f),(.5f-tapY/height)*(z-1f))
}

/** Neutral baseline with identical geometric framing for native 1:1 focus. */
internal fun detailBaselineRecipe(edit: Recipe): Recipe =
    Recipe(turns=edit.turns, straighten=edit.straighten, crop=edit.crop,
        perspective=edit.perspective, distortion=edit.distortion,
        cameraFit=edit.cameraFit?.copy(tone=false), disabledGroups=edit.disabledGroups and GROUP_CROP, bypass=edit.bypass)
