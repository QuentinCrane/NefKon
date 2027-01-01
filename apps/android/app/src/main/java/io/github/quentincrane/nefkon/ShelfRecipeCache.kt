package io.github.quentincrane.nefkon

import java.util.Collections

/** Share only deeply read-only values. The recipe editing API continues to use copies. */
internal fun immutableShelfRecipe(r:Recipe):Recipe {
    fun <T> freeze(values:List<T>):List<T> = Collections.unmodifiableList(ArrayList(values))
    return r.copy(
        nativeFlexTone=r.nativeFlexTone?.let(::freeze),nativeFlexMixer=r.nativeFlexMixer?.let(::freeze),
        nativeFlexGrading=r.nativeFlexGrading?.let(::freeze),nativeFlexShared=r.nativeFlexShared?.let(::freeze),
        nativePortrait=r.nativePortrait?.let(::freeze),nativeGrain=r.nativeGrain?.let(::freeze),
        lch=freeze(r.lch),bwMix=freeze(r.bwMix),perspective=freeze(r.perspective),
        cameraFit=r.cameraFit?.let{it.copy(radial=freeze(it.radial))},levels=freeze(r.levels),toneEnds=freeze(r.toneEnds),
        curves=freeze(r.curves.map{freeze(it)}),freeCurves=freeze(r.freeCurves.map{it.copy(nodes=freeze(it.nodes))}),
        crop=freeze(r.crop),local=freeze(r.local),patches=freeze(r.patches),
        maskStack=r.maskStack.copy(layers=freeze(r.maskStack.layers),components=freeze(r.maskStack.components.map{it.copy(shape=freeze(it.shape))}),strokePool=freeze(r.maskStack.strokePool))
    )
}

/** Local to one shelf traversal. Exact raw text equality only; first unique recipe is
 * parsed normally, and only a repeated entry gets a deeply frozen shared copy. */
internal class ShelfRecipeCache(val defaultRecipe:Recipe=immutableShelfRecipe(Recipe())) {
    private class Entry(val first:Recipe,var shared:Recipe?=null)
    private val entries=LinkedHashMap<String,Entry>(8,0.75f,true)
    private fun parseOrDefault(raw:String)=runCatching{Recipe.parse(raw)}.getOrNull()?:defaultRecipe
    fun parse(raw:String?):Recipe {
        if(raw==null)return defaultRecipe
        if(raw.length>65536)return parseOrDefault(raw)
        entries[raw]?.let { entry ->
            if(entry.first===defaultRecipe)return defaultRecipe
            return entry.shared?:immutableShelfRecipe(entry.first).also{entry.shared=it}
        }
        val parsed=parseOrDefault(raw)
        if(entries.size>=4)entries.remove(entries.keys.first())
        entries[raw]=Entry(parsed)
        return parsed
    }
}

/** Equivalent to split(U+001F).any(nonempty), including embedded NUL and whitespace. */
internal fun hasShelfXmp(raw:String?):Boolean=raw?.any{it!='\u001f'}==true
