package io.github.quentincrane.nefkon

import kotlin.math.roundToInt

/** Storage-only stroke path. Low 16 bits x, high 16 bits y, each normalized to [0,1]. */
internal object BrushStrokePath {
    const val POOL_LIMIT = 512
    const val STROKE_LIMIT = 128
    const val RAW_LIMIT = 4096
    private const val AXIS = 65535f

    fun pack(p:MaskPoint):Int {
        require(p.valid())
        return (p.x*AXIS).roundToInt() or ((p.y*AXIS).roundToInt() shl 16)
    }
    fun unpack(p:Int):MaskPoint = MaskPoint((p and 65535)/AXIS,(p ushr 16)/AXIS)

    /** Required by the shared canonical single-line hex representation. */
    fun hex(points:List<Int>):String {
        require(points.size<=POOL_LIMIT)
        val table="0123456789abcdef"
        return buildString(points.size*8) {
            points.forEach { p -> repeat(4) { byte ->
                val b=(p ushr (8*byte)) and 255
                append(table[b ushr 4]);append(table[b and 15])
            } }
        }
    }
    fun decode(hex:String):List<Int> {
        require(hex.length<=POOL_LIMIT*8 && hex.length%8==0 && hex.all{it in '0'..'9'||it in 'a'..'f'})
        fun digit(c:Char)=if(c in '0'..'9')c-'0' else c-'a'+10
        return List(hex.length/8) { i ->
            var p=0
            repeat(4){j->
                val a=i*8+j*2
                p=p or ((digit(hex[a])*16+digit(hex[a+1])) shl (8*j))
            }
            p
        }
    }

    /** Repeated coordinates do not count against raw capacity. A too-complex capture
     * rejects the whole operation; no prefix is silently persisted. */
    class Capture {
        private val points=ArrayList<Int>(64)
        var overflow=false
            private set
        fun add(p:MaskPoint) {
            if(overflow||!p.valid())return
            val value=pack(p)
            if(points.lastOrNull()==value)return
            if(points.size>=RAW_LIMIT){overflow=true;return}
            points.add(value)
        }
        fun view():List<Int> = points
        fun finish(aspect:Float,radius:Float,capacity:Int):List<Int>? =
            if(overflow)null else simplify(points,aspect,radius,capacity)
    }

    /** Aspect-scaled RDP: preserve endpoints/direction, choose first equal maximum;
     * maximum sampled centerline deviation <= 15% radius. A one-point tap is valid. */
    fun simplify(points:List<Int>,aspect:Float,radius:Float,capacity:Int):List<Int>? {
        if(points.isEmpty()||points.size>RAW_LIMIT||!aspect.isFinite()||aspect<=0f||radius !in .001f.. .5f)return null
        val limit=capacity.coerceIn(0,STROKE_LIMIT)
        if(limit==0)return null
        val unique=points.filterIndexed{i,p->i==0||p!=points[i-1]}
        if(unique.size<=2)return unique.takeIf{it.size<=limit}
        val sx=maxOf(aspect.toDouble(),1.0)/65535.0
        val sy=maxOf(1.0/aspect.toDouble(),1.0)/65535.0
        val x=DoubleArray(unique.size){(unique[it] and 65535)*sx}
        val y=DoubleArray(unique.size){(unique[it] ushr 16)*sy}
        fun distance2(i:Int,a:Int,b:Int):Double {
            val dx=x[b]-x[a];val dy=y[b]-y[a];val n=dx*dx+dy*dy
            val qx=x[i]-x[a];val qy=y[i]-y[a]
            val t=if(n>0)((qx*dx+qy*dy)/n).coerceIn(0.0,1.0) else 0.0
            val ex=qx-dx*t;val ey=qy-dy*t
            return ex*ex+ey*ey
        }
        for(frac in doubleArrayOf(.08,.12,.15)){
            val e=radius.toDouble()*frac
            val keep=BooleanArray(unique.size)
            keep[0]=true;keep[unique.lastIndex]=true
            var count=2
            val pending=ArrayDeque<Pair<Int,Int>>();pending.add(0 to unique.lastIndex)
            while(pending.isNotEmpty() && count<=limit) {
                val (a,b)=pending.removeLast()
                if(b-a<=1)continue
                var best=-1;var max=e*e
                for(i in a+1 until b) { val d=distance2(i,a,b); if(d>max){max=d;best=i} }
                if(best>=0){keep[best]=true;count++;pending.add(a to best);pending.add(best to b)}
            }
            if(count<=limit)return unique.filterIndexed{i,_->keep[i]}
        }
        return null
    }
}
