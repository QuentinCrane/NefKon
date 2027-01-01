package io.github.quentincrane.nefkon

/** Apply only the exact Auto fields emitted by the shared core; never copy
 * a changed style, WB, geometry, local mask, version or unrelated recipe field. */
internal object AutoToneMerge {
    private fun copyFields(target:Recipe,source:Recipe):Recipe=target.copy(
        ev=source.ev,contrast=source.contrast,highlights=source.highlights,shadows=source.shadows,
        toneEnds=source.toneEnds,saturation=source.saturation,colorBoost=source.colorBoost
    )
    fun merge(author:Recipe,canonicalBefore:Recipe,canonicalAfter:Recipe):Recipe? {
        if(copyFields(canonicalAfter,canonicalBefore)!=canonicalBefore)return null
        val mono=canonicalBefore.monochrome || canonicalBefore.style in listOf(3,9,10) ||
            (canonicalBefore.style==0 && canonicalBefore.nativePicture in listOf(4,10,11))
        if(mono && (canonicalAfter.saturation!=canonicalBefore.saturation || canonicalAfter.colorBoost!=canonicalBefore.colorBoost))return null
        return copyFields(author,canonicalAfter)
    }
    fun allowed(recipe:Recipe)=!recipe.bypass && recipe.isGroupEnabled(GROUP_EXPOSURE) && recipe.isGroupEnabled(GROUP_STYLE)
}

/** Commit only to the identical source revision, engine and draft snapshot. */
internal data class AutoToneTicket(val key:String,val revision:String,val mode:DevelopMode,val draft:Recipe) {
    fun matches(key:String?,revision:String?,mode:DevelopMode,draft:Recipe,editing:Boolean):Boolean =
        editing && this.key==key && this.revision==revision && this.mode==mode && this.draft==draft
}