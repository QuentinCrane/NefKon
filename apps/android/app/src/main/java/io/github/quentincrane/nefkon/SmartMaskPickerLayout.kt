package io.github.quentincrane.nefkon

import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties

/** Layout from the real available dialog window; no physical-device assumption. */
internal data class SmartMaskViewport(
    val width:Int,val height:Int,val side:Boolean,val sticky:Boolean,val previewWidth:Int,val previewHeight:Int
) {
    companion object {
        fun plan(w:Int,h:Int):SmartMaskViewport {
            val width=w.coerceAtLeast(0).coerceAtMost(740)
            val height=h.coerceAtLeast(0).coerceAtMost(610)
            val side=width>=520 && height>=220
            val panelWidth=if(side)width else width.coerceAtMost(500)
            val sticky=side || height>=320
            val preview=if(side) (panelWidth*.42f).toInt().coerceIn(180,panelWidth-240) else 0
            val previewHeight=if(side)0 else if(sticky)((height-100)*.36f).toInt().coerceIn(72,166) else 80
            return SmartMaskViewport(panelWidth,height,side,sticky,preview,previewHeight)
        }
    }
}

/** Result list scrolls independently from the selected overlay and the
 * persistent action row. Narrow/short windows still expose every action. */
@Composable
internal fun SmartMaskPickerScaffold(
    hasResults:Boolean,busy:Boolean,canApply:Boolean,onDismiss:()->Unit,onCancel:()->Unit,onApply:()->Unit,
    preview:@Composable ()->Unit,content:LazyListScope.()->Unit
) {
    val scroll=rememberLazyListState()
    Dialog(onDismissRequest=onDismiss,properties=DialogProperties(usePlatformDefaultWidth=false)) {
        BoxWithConstraints(Modifier.fillMaxSize().padding(8.dp),contentAlignment=Alignment.Center) {
            val plan=SmartMaskViewport.plan(maxWidth.value.toInt(),maxHeight.value.toInt())
            val reduced=LocalReducedMotion.current
            val panelWidth by animateDpAsState((if(hasResults)plan.width else minOf(plan.width,480)).dp,
                if(reduced)snap() else tween(MotionTokens.PANEL_MS),label="mask chooser width")
            val panelHeight by animateDpAsState((if(hasResults)plan.height else minOf(plan.height,320)).dp,
                if(reduced)snap() else tween(MotionTokens.PANEL_MS),label="mask chooser height")
            Surface(Modifier.size(panelWidth,panelHeight),shape=menuShape,color=deskPanel,tonalElevation=0.dp) {
                Column(Modifier.fillMaxSize()) {
                    Row(Modifier.fillMaxWidth().heightIn(min=48.dp).padding(horizontal=12.dp),verticalAlignment=Alignment.CenterVertically) {
                        StudioGlyph(StudioIcon.Mask,deskOrange)
                        Spacer(Modifier.width(8.dp))
                        Text("智能蒙版",fontSize=18.sp,fontWeight=FontWeight.SemiBold,modifier=Modifier.weight(1f))
                    }
                    HorizontalDivider(color=rule)
                    if(hasResults && plan.side)Row(Modifier.weight(1f).fillMaxWidth()) {
                        Box(Modifier.width(plan.previewWidth.dp).fillMaxHeight().background(deskDark).padding(8.dp),contentAlignment=Alignment.Center){preview()}
                        VerticalDivider(color=rule)
                        SmartMaskChoiceList(scroll,Modifier.weight(1f).fillMaxHeight(),false,plan.previewHeight,preview,content)
                    } else Column(Modifier.weight(1f).fillMaxWidth()) {
                        if(hasResults && plan.sticky){
                            Box(Modifier.fillMaxWidth().height(plan.previewHeight.dp).background(deskDark).padding(6.dp),contentAlignment=Alignment.Center){preview()}
                            HorizontalDivider(color=rule)
                        }
                        SmartMaskChoiceList(scroll,Modifier.weight(1f).fillMaxWidth(),hasResults && !plan.sticky,plan.previewHeight,preview,content)
                    }
                    HorizontalDivider(color=rule)
                    Row(Modifier.fillMaxWidth().heightIn(min=48.dp).padding(horizontal=8.dp),
                        horizontalArrangement=Arrangement.End,verticalAlignment=Alignment.CenterVertically){
                        TextButton(onClick=onCancel){Text(if(busy)"取消任务" else "关闭")}
                        TextButton(onClick=onApply,enabled=canApply){Text("添加蒙版")}
                    }
                }
            }
        }
    }
}

@Composable
private fun SmartMaskChoiceList(state:LazyListState,modifier:Modifier,inlinePreview:Boolean,previewHeight:Int,
    preview:@Composable ()->Unit,content:LazyListScope.()->Unit){
    LazyColumn(modifier,state=state,contentPadding=PaddingValues(10.dp),verticalArrangement=Arrangement.spacedBy(3.dp)){
        if(inlinePreview)item("inline-preview"){
            Box(Modifier.fillMaxWidth().height(previewHeight.dp).background(deskDark).padding(4.dp),contentAlignment=Alignment.Center){preview()}
        }
        content()
    }
}

/** Source revision, active editing context and capacity are rechecked immediately before commit. */
internal object SmartMaskApplyPolicy {
    fun allowed(expectedKey:String,activeKey:String?,comparing:Boolean,recipe:Recipe):Boolean =
        activeKey==expectedKey && !comparing && !recipe.bypass &&
            recipe.maskStack.layers.any{!it.active} && recipe.maskStack.components.size<32
}
