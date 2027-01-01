package io.github.quentincrane.nefkon

/** Desktop v2 local masks. Shapes are preserved verbatim as canonical TOML
 * fields so a mobile edit cannot discard an imported brush/range/gradient. */
data class DesktopMaskLayer(
    val active: Boolean = false, val disabled: Boolean = false, val invert: Boolean = false,
    val ev: Float = 0f, val contrast: Float = 0f, val highlights: Float = 0f,
    val shadows: Float = 0f, val warmth: Float = 0f, val saturation: Float = 0f
)
data class DesktopMaskComponent(
    val layer: Int = 0,
    val operation: String = "add",
    val shape: List<String> = listOf("kind = \"linear\"", "start = [0.0, 0.0]", "end = [1.0, 0.0]")
) {
    /** Canonical, ordered reference to the stack's packed freehand point pool. */
    internal val strokeRange: IntRange? get() {
        if(shape.none{it.substringBefore('=').trim()=="kind" && it.substringAfter('=').trim()=="\"stroke\""})return null
        val fields=shape.associate { it.substringBefore('=').trim() to it.substringAfter('=').trim() }
        require(fields.size==shape.size && fields.keys==setOf("kind","first","count","radius","feather","flow"))
        val first=fields.getValue("first").toInt()
        val count=fields.getValue("count").toInt()
        require(first in 0 until BrushStrokePath.POOL_LIMIT && count in 1..BrushStrokePath.STROKE_LIMIT && first+count<=BrushStrokePath.POOL_LIMIT)
        require(fields.getValue("radius").toFloat() in .001f..0.5f)
        require(fields.getValue("feather").toFloat() in 0f..1f && fields.getValue("flow").toFloat() in 0f..1f)
        return first until first+count
    }
    internal fun withStrokeRange(first:Int,count:Int):DesktopMaskComponent = copy(shape=shape.map { line ->
        when(line.substringBefore('=').trim()) {"first"->"first = $first";"count"->"count = $count";else->line}
    })

    val rasterId: String? get() {
        if (shape.none { it.substringBefore('=').trim()=="kind" && it.substringAfter('=').trim()=="\"raster\"" }) return null
        val raw=shape.single { it.substringBefore('=').trim()=="content_sha256" }.substringAfter('=').trim()
        require(raw.startsWith("[") && raw.endsWith("]"))
        val values=raw.removePrefix("[").removeSuffix("]").split(",").map { it.trim() }.filter { it.isNotEmpty() }.map { it.toInt() }
        require(values.size==32 && values.all { it in 0..255 })
        return values.joinToString("") { "%02x".format(it) }.also { require(it.any { c -> c!='0' }) }
    }
}
data class DesktopMaskStack(
    val layers: List<DesktopMaskLayer> = List(4) { DesktopMaskLayer() },
    val components: List<DesktopMaskComponent> = emptyList(),
    val strokePool: List<Int> = emptyList()
) {
    val rasterIds: List<String> get() = components.mapNotNull { it.rasterId }.distinct()
    val isEmpty: Boolean get() = this == DesktopMaskStack()
    internal fun strokePoints(component:DesktopMaskComponent):List<Int>? = component.strokeRange?.let {
        require(it.last<strokePool.size)
        strokePool.subList(it.first,it.last+1).toList()
    }
    internal fun validateStrokes() {
        require(strokePool.size<=BrushStrokePath.POOL_LIMIT)
        var next=0
        for(c in components) c.strokeRange?.let { range ->
            require(range.first==next && range.last<strokePool.size)
            next=range.last+1
        }
        require(next==strokePool.size)
    }

    /** Rewrite only stroke offsets; all other authored fields and operation order remain. */
    internal fun repack(entries:List<Pair<DesktopMaskComponent,List<Int>?>>):DesktopMaskStack {
        require(entries.size<=32)
        val pool=ArrayList<Int>()
        val next=entries.map{(c,p)->
            if(p==null){require(c.strokeRange==null);c}
            else {
                require(c.strokeRange!=null && p.size in 1..BrushStrokePath.STROKE_LIMIT &&
                    pool.size+p.size<=BrushStrokePath.POOL_LIMIT)
                c.withStrokeRange(pool.size,p.size).also{pool.addAll(p)}
            }
        }
        return copy(components=next,strokePool=pool.toList()).also{it.validateStrokes()}
    }
    internal fun authoredComponents()=components.map{it to strokePoints(it)}

    fun addRaster(assetId: String, ev: Float = 0f, invert: Boolean = false): DesktopMaskStack {
        require(assetId.matches(Regex("[0-9a-f]{64}")) && components.size<32) { "Mask capacity or invalid asset" }
        val index=layers.indexOfFirst { !it.active }
        require(index>=0) { "Maximum 4 mask layers" }
        val next=layers.toMutableList()
        next[index]=DesktopMaskLayer(active=true,invert=invert,ev=ev.coerceIn(-3f,3f))
        val values=assetId.chunked(2).joinToString(", ") { it.toInt(16).toString() }
        return copy(layers=next.toList(),components=components+DesktopMaskComponent(index,"add",listOf("kind = \"raster\"","content_sha256 = [$values]")))
    }
    fun updateLayer(index: Int, layer: DesktopMaskLayer): DesktopMaskStack {
        require(index in layers.indices && layers[index].active && layer.active)
        val next=layers.toMutableList(); next[index]=layer
        return copy(layers=next.toList())
    }
    fun removeLayer(index: Int): DesktopMaskStack {
        require(index in layers.indices)
        val next=layers.toMutableList(); next[index]=DesktopMaskLayer()
        return repack(authoredComponents().filter { it.first.layer!=index }).copy(layers=next.toList())
    }
    fun toml(number:(Float)->String):String {
        if (isEmpty) return ""
        require(layers.size==4 && components.size<=32);validateStrokes()
        return buildString {
            appendLine("[edits.masks]");appendLine("count = ${components.size}")
            if(strokePool.isNotEmpty())appendLine("stroke_pool = \"${BrushStrokePath.hex(strokePool)}\"")
            for (layer in layers) {
                appendLine();appendLine("[[edits.masks.layers]]")
                appendLine("active = ${layer.active}");appendLine("disabled = ${layer.disabled}");appendLine("invert = ${layer.invert}")
                appendLine("[edits.masks.layers.adjustments]")
                for ((key,value) in listOf("ev" to layer.ev,"contrast" to layer.contrast,"highlights" to layer.highlights,
                    "shadows" to layer.shadows,"warmth" to layer.warmth,"saturation" to layer.saturation))
                    appendLine("$key = ${number(value)}")
            }
            for (i in 0 until 32) {
                val component=components.getOrElse(i) { DesktopMaskComponent() }
                appendLine();appendLine("[[edits.masks.components]]")
                appendLine("layer = ${component.layer}");appendLine("operation = \"${component.operation}\"")
                appendLine("[edits.masks.components.shape]")
                component.shape.forEach { appendLine(it) }
            }
        }.trim()
    }
    companion object {
        /** Canonical desktop array-of-table representation obtained after native
         * recipe normalization. Reject malformed/missing fields instead of erasing. */
        fun parse(lines: List<String>): DesktopMaskStack {
            if (lines.isEmpty()) return DesktopMaskStack()
            var count:Int?=null; var strokePool:List<Int>?=null; var section=""; var li=-1; var ci=-1
            val layers=mutableListOf<DesktopMaskLayer>()
            val comps=mutableListOf<DesktopMaskComponent>()
            val shape=mutableListOf<MutableList<String>>()
            for (raw in lines) {
                val line=raw.trim(); if (line.isEmpty()) continue
                if (line.startsWith("[")) {
                    section=line
                    when(section) {
                        "[edits.masks]" -> Unit
                        "[[edits.masks.layers]]" -> { layers+=DesktopMaskLayer();li++ }
                        "[edits.masks.layers.adjustments]" -> require(li>=0)
                        "[[edits.masks.components]]" -> { comps+=DesktopMaskComponent();shape.add(mutableListOf());ci++ }
                        "[edits.masks.components.shape]" -> require(ci>=0)
                        else -> error("Unsupported mask section")
                    }
                    continue
                }
                val key=line.substringBefore('=').trim(); val value=line.substringAfter('=').trim()
                when(section) {
                    "[edits.masks]" -> when(key) {
                        "count" -> {require(count==null);count=value.toInt()}
                        "stroke_pool" -> {require(strokePool==null && value.startsWith("\"") && value.endsWith("\""));strokePool=BrushStrokePath.decode(value.removeSurrounding("\""))}
                        else -> error("Unknown mask stack field")
                    }
                    "[[edits.masks.layers]]" -> {
                        require(value=="true" || value=="false")
                        val l=layers[li];val b=value.toBoolean()
                        layers[li]=when(key) {"active"->l.copy(active=b);"disabled"->l.copy(disabled=b);"invert"->l.copy(invert=b);else->error("Unknown mask layer field")}
                    }
                    "[edits.masks.layers.adjustments]" -> {
                        val f=value.toFloat();require(f.isFinite() && f in (if(key=="ev") -3f..3f else -1f..1f))
                        val l=layers[li]
                        layers[li]=when(key) {"ev"->l.copy(ev=f);"contrast"->l.copy(contrast=f);"highlights"->l.copy(highlights=f);"shadows"->l.copy(shadows=f);"warmth"->l.copy(warmth=f);"saturation"->l.copy(saturation=f);else->error("Unknown mask adjustment")}
                    }
                    "[[edits.masks.components]]" -> {
                        val c=comps[ci];comps[ci]=when(key) {"layer"->c.copy(layer=value.toInt());"operation"->c.copy(operation=value.removeSurrounding("\"").also { require(it in listOf("add","subtract","intersect")) });else->error("Unknown mask component field")}
                    }
                    "[edits.masks.components.shape]" -> shape[ci].add(line)
                    else -> error("Invalid mask TOML")
                }
            }
            val n=checkNotNull(count); require(n in 0..32 && layers.size==4 && comps.size==32)
            val active=comps.take(n).mapIndexed { i,c -> c.copy(shape=shape[i].toList()).also { require(it.layer in 0..3 && layers[it.layer].active && it.shape.isNotEmpty());it.rasterId } }
            // Canonical desktop emits inactive slots as default linear geometry.
            // Do not silently discard meaningful extra authored shapes.
            for(i in n until 32) {
                val c=comps[i].copy(shape=shape[i].toList())
                require(c.layer==0 && c.operation=="add" && c.shape.size==3 && c.shape.map{it.substringBefore('=').trim()}.toSet()==setOf("kind","start","end") &&
                    ManualMaskGeometry.from(c)==ManualMaskGeometry(ManualMaskKind.Linear,start=MaskPoint(0f,0f),end=MaskPoint(1f,0f)))
            }
            return DesktopMaskStack(layers.toList(),active,strokePool.orEmpty()).also{it.validateStrokes()}
        }
    }
}