package io.github.quentincrane.nefkon

/** Pure workspace planning from the available content area (after system bars).
 * A short phone landscape is a photo plus a narrow side tool pane, not a tablet.
 * Keep both the photo and scrollable tool hit targets usable when width changes. */
internal data class MobileWorkspacePlan(val sideDock:Boolean,val tablet:Boolean,val paneWidth:Int,
    val filmHeight:Int,val ratingVisible:Boolean) {
    companion object {
        fun forWindow(width:Int,height:Int,toolsOpen:Boolean,stripRequested:Boolean,ratingOverride:Boolean?,stripOverride:Boolean?=null):MobileWorkspacePlan {
            val tablet=width>=600 && height>=530
            val side=width>=500 && width>height*1.06f
            val film=if(!stripRequested)0 else if(tablet) {
                when {height<690->62;height<820->84;else->100}
            } else if(stripOverride!=null) {
                if(stripOverride && (height>=400 || side && height>=330))58 else 0
            } else if(side) {
                if(height>=430)58 else 0
            } else if(height>=690 || (!toolsOpen && height>=480)) {
                if(height>=780)74 else 58
            } else 0
            val rating=ratingOverride ?: (tablet || !toolsOpen || if(side)height>=460 else height>=760)
            val pane=if(!side)width else (width*.39f).toInt().coerceIn(220,352).coerceAtMost(width-220)
            return MobileWorkspacePlan(side,tablet,pane,film,rating)
        }
    }
}

internal data class MobileToolSpec(val key:String,val label:String)

/** Stable recipe group keys, independent of the presentation or orientation. */
internal object MobileTools {
    val workshop=listOf(
        MobileToolSpec("光影","光影"),MobileToolSpec("色彩","色彩"),MobileToolSpec("曲线","曲线"),
        MobileToolSpec("LCh","LCh"),MobileToolSpec("人像","人像"),MobileToolSpec("细节","细节"),
        MobileToolSpec("局部","局部"),MobileToolSpec("裁切","裁切"),MobileToolSpec("镜头","镜头"),MobileToolSpec("版本","版本")
    )
    val lightroom=listOf(
        MobileToolSpec("光影","光线"),MobileToolSpec("色彩","颜色"),MobileToolSpec("效果","效果"),
        MobileToolSpec("细节","细节"),MobileToolSpec("局部","蒙版"),MobileToolSpec("裁切","裁剪"),
        MobileToolSpec("曲线","曲线"),MobileToolSpec("LCh","分级"),MobileToolSpec("镜头","光学"),
        MobileToolSpec("人像","人像"),MobileToolSpec("版本","预设")
    )
    fun list(layout:AdjustmentLayout)=if(layout==AdjustmentLayout.Lightroom)lightroom else workshop
    fun selected(layout:AdjustmentLayout,preferred:String)=list(layout).firstOrNull{it.key==preferred}
        ?:list(layout).firstOrNull{it.key=="细节"} ?:list(layout).first()
}
