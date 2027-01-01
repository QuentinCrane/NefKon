package io.github.quentincrane.nefkon

import kotlin.math.abs

internal enum class CropHandle(val x:Int,val y:Int) {
    TopLeft(-1,-1),Top(0,-1),TopRight(1,-1),Left(-1,0),Move(0,0),Right(1,0),
    BottomLeft(-1,1),Bottom(0,1),BottomRight(1,1)
}

/** Display-oriented, post-geometry normalized rectangle. Recipe stores margins. */
internal data class VisualCrop(val left:Float,val top:Float,val right:Float,val bottom:Float) {
    val width get()=right-left
    val height get()=bottom-top
    fun margins()=listOf(left,top,1f-right,1f-bottom)
    fun valid()=margins().all{it.isFinite() && it>=0f && it<=.95f} &&
        width>=.0399999f && height>=.0399999f

    fun move(handle:CropHandle,dx:Float,dy:Float,ratio:Float?):VisualCrop {
        if(!valid() || !dx.isFinite() || !dy.isFinite()) return this
        val minimum=.040001f
        if(handle==CropHandle.Move) {
            val x=dx.coerceIn(maxOf(-left,.05f-right),minOf(1f-right,.95f-left))
            val y=dy.coerceIn(maxOf(-top,.05f-bottom),minOf(1f-bottom,.95f-top))
            return copy(left=left+x,right=right+x,top=top+y,bottom=bottom+y).safe(this)
        }
        if(ratio!=null && ratio.isFinite() && ratio>0f) {
            if(handle.x==0 || handle.y==0)return this // Locked ratios use corner handles.
            val ax=if(handle.x<0)right else left
            val ay=if(handle.y<0)bottom else top
            val maxWidth=if(handle.x<0)ax else 1f-ax
            val maxHeight=if(handle.y<0)ay else 1f-ay
            val low=maxOf(minimum,minimum*ratio,
                if(handle.x<0)ax-.95f else .05f-ax,
                (if(handle.y<0)ay-.95f else .05f-ay)*ratio)
            val high=minOf(maxWidth,maxHeight*ratio)
            if(low>high)return this
            // Orthogonal projection onto the ratio ray in normalized coordinates.
            val desiredW=width+dx*handle.x
            val desiredH=height+dy*handle.y
            val w=((desiredW+desiredH/ratio)/(1f+1f/(ratio*ratio))).coerceIn(low,high)
            val h=w/ratio
            return (if(handle.x<0)copy(left=ax-w) else copy(right=ax+w)).let {
                if(handle.y<0)it.copy(top=ay-h) else it.copy(bottom=ay+h)
            }.safe(this)
        }
        return copy(
            left=if(handle.x<0)(left+dx).coerceIn(0f,minOf(.95f,(right-minimum).coerceAtLeast(0f))) else left,
            right=if(handle.x>0)(right+dx).coerceIn(maxOf(.05f,(left+minimum).coerceAtMost(1f)),1f) else right,
            top=if(handle.y<0)(top+dy).coerceIn(0f,minOf(.95f,(bottom-minimum).coerceAtLeast(0f))) else top,
            bottom=if(handle.y>0)(bottom+dy).coerceIn(maxOf(.05f,(top+minimum).coerceAtMost(1f)),1f) else bottom
        ).safe(this)
    }
    private fun safe(old:VisualCrop)=copy(left=left.coerceIn(0f,1f),right=right.coerceIn(0f,1f),
        top=top.coerceIn(0f,1f),bottom=bottom.coerceIn(0f,1f)).let{if(it.valid())it else old}

    companion object {
        val Full=VisualCrop(0f,0f,1f,1f)
        fun from(margins:List<Float>):VisualCrop {
            if(margins.size!=4)return Full
            val rect=VisualCrop(margins[0],margins[1],1f-margins[2],1f-margins[3])
            return rect.takeIf{it.valid()}?:Full
        }
        fun centered(ratio:Float?):VisualCrop? {
            if(ratio==null)return Full
            if(!ratio.isFinite() || ratio<=0f)return null
            val w=minOf(1f,ratio);val h=minOf(1f,1f/ratio)
            return VisualCrop((1f-w)/2f,(1f-h)/2f,(1f+w)/2f,(1f+h)/2f).takeIf{it.valid()}
        }
    }
}

internal fun VisualCrop.hit(x:Float,y:Float,rx:Float,ry:Float,locked:Boolean):CropHandle? {
    if(!x.isFinite() || !y.isFinite() || rx<=0f || ry<=0f)return null
    val nearL=abs(x-left)<=rx;val nearR=abs(x-right)<=rx
    val nearT=abs(y-top)<=ry;val nearB=abs(y-bottom)<=ry
    val hx=if(nearL && (!nearR || abs(x-left)<=abs(x-right)))-1 else if(nearR)1 else 0
    val hy=if(nearT && (!nearB || abs(y-top)<=abs(y-bottom)))-1 else if(nearB)1 else 0
    if(hx!=0 && hy!=0)return CropHandle.entries.first{it.x==hx && it.y==hy}
    if(!locked && ((hx!=0 && y in top..bottom)||(hy!=0 && x in left..right)))
        return CropHandle.entries.first{it.x==hx && it.y==hy}
    return CropHandle.Move.takeIf{x in left..right && y in top..bottom}
}
