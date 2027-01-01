package io.github.quentincrane.nefkon

/** Decoded original previews depend on physical pixels, not just source identity.
 * The detail zoom mode alone varies with the live thermal budget. */
internal data class VisualPreviewSpec(val mode:Int,val limit:Int) {
    fun cacheKey(photoKey:String):String =
        if(mode==2)"embedded-detail:$limit:$photoKey" else "$photoKey:$mode"
    fun allowedBy(detailLimit:Int):Boolean=mode!=2 || limit<=detailLimit
    companion object {
        fun of(mode:Int,detailLimit:Int):VisualPreviewSpec=VisualPreviewSpec(mode,when(mode){
            0->240;1->1620;2->detailLimit.coerceIn(1620,3072);3->512
            else->error("invalid preview mode")
        })
        fun exceedsDetailBudget(key:String,limit:Int):Boolean=
            key.takeIf{it.startsWith("embedded-detail:")}?.substringAfter(':')?.substringBefore(':')
                ?.toIntOrNull()?.let{it>limit}==true
    }
}

internal data class DetailFrameKey(val photoKey:String,val point:Int,val recipe:Recipe,val mode:DevelopMode,val color:Int)
internal data class DetailFrame<T>(val key:DetailFrameKey,val bitmap:T)

/** A hidden compare pane may retain exactly one matching crop, not a full
 * render. The whole cache belongs to the currently open detail workspace. */
internal fun <T> matchingDetailFrame(frame:DetailFrame<T>?,key:DetailFrameKey?):DetailFrame<T>?=
    frame?.takeIf{it.key==key}
