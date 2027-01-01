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

/** Normalized travel within an already-rendered native crop. No render key or
 * recipe changes on pan; both comparison panes share the same fractions. */
internal data class DetailPan(val x:Float=0f,val y:Float=0f)
internal object DetailPanPolicy {
    private fun travel(image:Int,viewport:Int)=((image-viewport).coerceAtLeast(0))*.5f
    fun drag(pan:DetailPan,dx:Float,dy:Float,imageW:Int,imageH:Int,viewW:Int,viewH:Int):DetailPan {
        if(imageW<=0||imageH<=0||viewW<=0||viewH<=0||!dx.isFinite()||!dy.isFinite())return pan
        fun move(value:Float,delta:Float,amount:Float):Float =
            if(amount==0f)(if(value.isFinite())value.coerceIn(-1f,1f)else 0f) else ((if(value.isFinite())value else 0f)+delta/amount).coerceIn(-1f,1f)
        return DetailPan(move(pan.x,dx,travel(imageW,viewW)),move(pan.y,dy,travel(imageH,viewH)))
    }
    /** Integer destination pixels, preserving physical 1:1 sample positions. */
    fun offset(pan:DetailPan,imageW:Int,imageH:Int,viewW:Int,viewH:Int):Pair<Int,Int> {
        fun axis(v:Float,image:Int,viewport:Int):Int {
            val t=travel(image,viewport)
            val center=(viewport-image)*.5f
            val value=if(v.isFinite())v.coerceIn(-1f,1f)else 0f
            return kotlin.math.floor((center+value*t)+.5f).toInt()
        }
        return axis(pan.x,imageW,viewW) to axis(pan.y,imageH,viewH)
    }
}

/** A matching baseline already represents the requested current crop; identical
 * keys never create a second render or bitmap. */
internal fun <T> currentDetailCandidate(current:DetailFrame<T>?,before:DetailFrame<T>?,key:DetailFrameKey?):DetailFrame<T>? =
    matchingDetailFrame(current,key) ?: matchingDetailFrame(before,key)

internal fun <T> needsDetailBaseline(compare:Boolean,current:DetailFrame<T>?,currentKey:DetailFrameKey?,
    before:DetailFrame<T>?,beforeKey:DetailFrameKey?):Boolean =
    compare && currentKey!=null && beforeKey!=null && current?.key==currentKey &&
        currentKey!=beforeKey && before?.key!=beforeKey
