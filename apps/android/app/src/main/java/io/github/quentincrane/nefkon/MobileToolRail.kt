package io.github.quentincrane.nefkon

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.material3.Text

internal fun mobileToolIcon(key:String):StudioIcon=when(key) {
    "光影" -> StudioIcon.Light
    "色彩" -> StudioIcon.Color
    "曲线" -> StudioIcon.Curve
    "LCh" -> StudioIcon.Grading
    "人像" -> StudioIcon.Portrait
    "细节" -> StudioIcon.Detail
    "局部" -> StudioIcon.Mask
    "裁切" -> StudioIcon.Crop
    "镜头" -> StudioIcon.Optics
    "效果" -> StudioIcon.Effects
    else -> StudioIcon.Presets
}

/** Touchable horizontal dock used in both the phone panel and its collapsed state.
 * Scrolling exposes every category without asking the user to guess "More".
 * Native selection semantics retain full accessible labels at larger font sizes. */
@Composable
internal fun MobileToolRail(layout:AdjustmentLayout,group:String,expanded:Boolean,
    pick:(String)->Unit,modifier:Modifier=Modifier) {
    val tools=MobileTools.list(layout)
    val current=MobileTools.selected(layout,group)
    val list=rememberLazyListState(initialFirstVisibleItemIndex=tools.indexOf(current))
    val reduced=LocalReducedMotion.current
    LaunchedEffect(layout,current.key) {
        val index=tools.indexOf(current)
        if(list.layoutInfo.visibleItemsInfo.none{it.index==index})list.scrollToItem(index)
    }
    BoxWithConstraints(modifier.fillMaxWidth().background(deskBar)) {
        val itemWidth=(maxWidth/5.2f).coerceIn(58.dp,80.dp)
        LazyRow(state=list,contentPadding=PaddingValues(horizontal=6.dp,vertical=3.dp),
            horizontalArrangement=Arrangement.spacedBy(3.dp)) {
            items(tools,key={it.key}){ tool ->
                val active=expanded && current.key==tool.key
                val bg by animateColorAsState(if(active)studioSelected else Color.Transparent,
                    if(reduced)snap() else tween(MotionTokens.SELECTION_MS),label="mobile tool selection")
                val ink=if(active)deskOrange else Color(0xffdbdcdf)
                Column(Modifier.width(itemWidth).heightIn(min=58.dp)
                    .clip(controlShape).background(bg)
                    .selectable(selected=active,onClick={pick(tool.key)},role=Role.Tab)
                    .semantics{contentDescription=tool.label}
                    .padding(horizontal=4.dp,vertical=5.dp),
                    horizontalAlignment=Alignment.CenterHorizontally,
                    verticalArrangement=Arrangement.Center) {
                    StudioGlyph(mobileToolIcon(tool.key),ink)
                    Spacer(Modifier.height(4.dp))
                    Text(tool.label,color=ink,fontSize=11.sp,lineHeight=15.sp,
                        fontWeight=if(active)FontWeight.SemiBold else FontWeight.Normal,
                        textAlign=TextAlign.Center,maxLines=2)
                }
            }
        }
    }
}
