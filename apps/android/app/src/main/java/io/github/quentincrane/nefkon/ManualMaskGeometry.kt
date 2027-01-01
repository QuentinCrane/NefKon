package io.github.quentincrane.nefkon

/** Android authors the same normalized EXIF-forward geometry used by desktop.
 * Existing opaque components (including raster assets) are not rewritten. */
internal enum class ManualMaskKind(val title: String) {
    Linear("线性渐变"), Radial("径向渐变"), Brush("画笔线段"), Stroke("自由画笔"), Luminance("亮度范围"), ColorRange("颜色范围")
}
internal enum class MaskCombine(val wire: String, val title: String) {
    Add("add", "添加"), Subtract("subtract", "减去"), Intersect("intersect", "相交")
}
internal data class MaskPoint(val x: Float, val y: Float) {
    fun valid() = x.isFinite() && y.isFinite() && x in 0f..1f && y in 0f..1f
}
internal data class ManualMaskGeometry(
    val kind: ManualMaskKind,
    val start: MaskPoint = MaskPoint(.25f, .5f),
    val end: MaskPoint = MaskPoint(.75f, .5f),
    val radiusX: Float = .30f,
    val radiusY: Float = .25f,
    val feather: Float = .5f,
    val flow: Float = 1f,
    val low: Float = .2f,
    val high: Float = .8f,
    val target: MaskRgb = MaskRgb(.5f,.5f,.5f),
    val tolerance: Float = .20f,
    val stroke:List<Int> = emptyList()
) {
    fun valid(): Boolean {
        fun unit(v: Float) = v.isFinite() && v in 0f..1f
        return when (kind) {
            ManualMaskKind.Linear -> start.valid() && end.valid() &&
                (start.x-end.x)*(start.x-end.x)+(start.y-end.y)*(start.y-end.y) >= .000002f
            ManualMaskKind.Radial -> start.valid() && radiusX in .001f..2f &&
                radiusY in .001f..2f && unit(feather)
            ManualMaskKind.Brush -> start.valid() && end.valid() && radiusX in .001f..0.5f &&
                unit(feather) && unit(flow)
            ManualMaskKind.Stroke -> stroke.size in 1..BrushStrokePath.STROKE_LIMIT && radiusX in .001f..0.5f && unit(feather) && unit(flow)
            ManualMaskKind.Luminance -> unit(low) && unit(high) && low <= high && unit(feather)
            ManualMaskKind.ColorRange -> target.valid() && tolerance in .001f..1f && unit(feather)
        }
    }
    fun shape(strokeFirst:Int=0): List<String> {
        require(valid())
        val formatter = RecipeDecimalFormatter()
        fun f(x: Float) = formatter.format(x)
        fun p(point: MaskPoint) = "[${f(point.x)}, ${f(point.y)}]"
        return when (kind) {
            ManualMaskKind.Linear -> listOf("kind = \"linear\"", "start = ${p(start)}", "end = ${p(end)}")
            ManualMaskKind.Radial -> listOf("kind = \"radial\"", "center = ${p(start)}", "radii = [${f(radiusX)}, ${f(radiusY)}]", "feather = ${f(feather)}")
            ManualMaskKind.Brush -> listOf("kind = \"brush\"", "start = ${p(start)}", "end = ${p(end)}", "radius = ${f(radiusX)}", "feather = ${f(feather)}", "flow = ${f(flow)}")
            ManualMaskKind.Stroke -> listOf("kind = \"stroke\"", "first = $strokeFirst", "count = ${stroke.size}", "radius = ${f(radiusX)}", "feather = ${f(feather)}", "flow = ${f(flow)}")
            ManualMaskKind.Luminance -> listOf("kind = \"luminance\"", "low = ${f(low)}", "high = ${f(high)}", "feather = ${f(feather)}")
            ManualMaskKind.ColorRange -> listOf("kind = \"color\"", "target = [${f(target.r)}, ${f(target.g)}, ${f(target.b)}]", "tolerance = ${f(tolerance)}", "feather = ${f(feather)}")
        }
    }
    companion object {
        fun from(component: DesktopMaskComponent,strokePool:List<Int> = emptyList()): ManualMaskGeometry? = runCatching {
            val fields = component.shape.associate { it.substringBefore('=').trim() to it.substringAfter('=').trim() }
            fun number(key: String) = fields.getValue(key).toFloat()
            fun point(key: String): MaskPoint {
                val raw = fields.getValue(key)
                require(raw.startsWith("[") && raw.endsWith("]"))
                val v = raw.removeSurrounding("[", "]").trim().removeSuffix(",").split(',').map { it.trim().toFloat() }
                require(v.size == 2)
                return MaskPoint(v[0],v[1])
            }
            fun rgb(key: String): MaskRgb {
                val raw = fields.getValue(key)
                require(raw.startsWith("[") && raw.endsWith("]"))
                val v = raw.removeSurrounding("[", "]").trim().removeSuffix(",").split(',').map { it.trim().toFloat() }
                require(v.size == 3)
                return MaskRgb(v[0],v[1],v[2])
            }
            when (fields["kind"]?.removeSurrounding("\"")) {
                "linear" -> ManualMaskGeometry(ManualMaskKind.Linear, start=point("start"), end=point("end"))
                "radial" -> point("radii").let { ManualMaskGeometry(ManualMaskKind.Radial,start=point("center"),radiusX=it.x,radiusY=it.y,feather=number("feather")) }
                "brush" -> ManualMaskGeometry(ManualMaskKind.Brush,start=point("start"),end=point("end"),radiusX=number("radius"),feather=number("feather"),flow=number("flow"))
                "stroke" -> component.strokeRange?.let{ r -> ManualMaskGeometry(ManualMaskKind.Stroke,radiusX=number("radius"),feather=number("feather"),flow=number("flow"),stroke=strokePool.subList(r.first,r.last+1).toList()) }
                "luminance" -> ManualMaskGeometry(ManualMaskKind.Luminance,low=number("low"),high=number("high"),feather=number("feather"))
                "color" -> ManualMaskGeometry(ManualMaskKind.ColorRange,target=rgb("target"),tolerance=number("tolerance"),feather=number("feather"))
                else -> null
            }?.takeIf { it.valid() }
        }.getOrNull()
    }
}

/** Layer/operation order is significant: incoming shapes combine in list order. */
internal fun DesktopMaskStack.addManual(geometry: ManualMaskGeometry, layer: Int? = null, combine: MaskCombine = MaskCombine.Add): Pair<Int,DesktopMaskStack> {
    require(components.size < 32)
    val index = layer ?: layers.indexOfFirst { !it.active }
    require(index in layers.indices)
    require(if (layer == null) !layers[index].active && combine == MaskCombine.Add else layers[index].active)
    val next = if(layer == null) layers.toMutableList().also { it[index] = DesktopMaskLayer(active=true) }.toList() else layers
    return index to copy(layers=next).repack(authoredComponents()+(DesktopMaskComponent(index,combine.wire,geometry.shape()) to geometry.stroke.takeIf{geometry.kind==ManualMaskKind.Stroke}))
}
internal fun DesktopMaskStack.editManual(index: Int, geometry: ManualMaskGeometry, combine: MaskCombine): DesktopMaskStack {
    require(index in components.indices)
    val old=components[index]
    require(ManualMaskGeometry.from(old,strokePool)!=null)
    return repack(authoredComponents().toMutableList().also { it[index]=old.copy(operation=combine.wire,shape=geometry.shape()) to geometry.stroke.takeIf{geometry.kind==ManualMaskKind.Stroke} })
}
internal fun DesktopMaskStack.removeComponent(index: Int): DesktopMaskStack {
    require(index in components.indices)
    val layer=components[index].layer
    val remaining=components.filterIndexed { i,_ -> i!=index }
    return if(remaining.none { it.layer==layer }) removeLayer(layer) else repack(authoredComponents().filterIndexed { i,_ -> i!=index })
}

/** Letterboxing math is independent of the UI and rejects out-of-image touches. */
internal data class MaskViewport(val left: Float,val top: Float,val width: Float,val height: Float) {
    fun point(x: Float, y: Float, clamp: Boolean = false): MaskPoint? {
        val p=MaskPoint((x-left)/width,(y-top)/height)
        return if(clamp) MaskPoint(p.x.coerceIn(0f,1f),p.y.coerceIn(0f,1f)) else p.takeIf { it.valid() }
    }
    companion object {
        fun fit(w: Float,h: Float,iw: Int,ih: Int): MaskViewport? {
            if(!w.isFinite() || !h.isFinite() || w<=0f || h<=0f || iw<=0 || ih<=0) return null
            val scale=minOf(w/iw,h/ih)
            return MaskViewport((w-iw*scale)/2f,(h-ih*scale)/2f,iw*scale,ih*scale)
        }
    }
}
