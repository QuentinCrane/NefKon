package io.github.quentincrane.nefkon

internal enum class EditorAnalysisKind { Tone, WhiteBalance }

/** The estimate's native contract is the four independent white-balance fields only. */
internal object AutoWhiteBalance {
    fun allowed(author:Recipe):Boolean = !author.bypass && author.isGroupEnabled(GROUP_WB)
    fun merge(author:Recipe,estimate:AwbResult):Recipe? {
        if(!allowed(author) || estimate.kelvin !in 2500..10000 ||
            !estimate.warmth.isFinite() || estimate.warmth !in -1f..1f ||
            !estimate.tint.isFinite() || estimate.tint !in -1f..1f)return null
        return author.copy(wbPreset=1,wbKelvin=estimate.kelvin,warmth=estimate.warmth,tint=estimate.tint)
    }
}

/** A superseded request can never publish, even if the same recipe/photo is
 * selected again after cancellation. Both analysis commands share one slot. */
internal data class EditorAnalysisRequest(
    val generation:Long,val kind:EditorAnalysisKind,val source:AutoToneTicket
) {
    fun canCommit(active:EditorAnalysisRequest?,generation:Long,key:String?,revision:String?,mode:DevelopMode,draft:Recipe,editing:Boolean):Boolean =
        active==this && this.generation==generation && source.matches(key,revision,mode,draft,editing)
}
