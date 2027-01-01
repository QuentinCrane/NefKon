package io.github.quentincrane.nefkon

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties

/** Available dialog content dp, already constrained by safe system drawing area. */
internal data class SettingsViewport(val side:Boolean,val width:Int,val height:Int,val navWidth:Int) {
    companion object {
        fun plan(w:Int,h:Int):SettingsViewport {
            val width=w.coerceAtLeast(0);val height=h.coerceAtLeast(0)
            val side=width>=560 && height>=300
            val panelWidth=minOf(width,if(side)780 else 520)
            val panelHeight=minOf(height,if(side)640 else 740)
            return SettingsViewport(side,panelWidth,panelHeight,if(side)148 else 0)
        }
    }
}
internal object SettingsReadingPlan {
    const val MAX_CONTENT_DP=500
    fun contentWidth(available:Int):Int = available.coerceIn(0,MAX_CONTENT_DP)
    fun twoStyleChoices(width:Float,fontScale:Float):Boolean =
        width >= 300f * fontScale.coerceIn(1f,1.6f)
    fun previewTools(layout:AdjustmentLayout)=MobileTools.list(layout).take(3)
}
internal enum class SettingsPage(val title:String,val short:String) {
    Appearance("外观与工具","外观"), Workspace("图库与工作流","图库"), Viewer("查看与色彩","查看"),
    Processing("显影与导出","显影"), Shortcuts("快捷键","快捷"), Models("本地 AI 模型","AI")
}
private fun SettingsPage.icon()=when(this){
    SettingsPage.Appearance->StudioIcon.Settings
    SettingsPage.Workspace->StudioIcon.GridView
    SettingsPage.Viewer->StudioIcon.Histogram
    SettingsPage.Processing->StudioIcon.Effects
    SettingsPage.Shortcuts->StudioIcon.ListView
    SettingsPage.Models->StudioIcon.Mask
}

@Composable
private fun SettingsNavItem(page:SettingsPage,selected:Boolean,side:Boolean,choose:()->Unit) {
    val reduced=LocalReducedMotion.current
    val fill by animateColorAsState(if(selected)studioSelected else Color.Transparent,
        if(reduced)snap() else tween(MotionTokens.SELECTION_MS),label="settings category")
    val color=if(selected)deskOrange else muted
    val base=(if(side)Modifier.fillMaxWidth() else Modifier.widthIn(min=64.dp))
        .heightIn(min=54.dp).clip(controlShape).background(fill)
        .selectable(selected,onClick=choose,role=Role.Tab).semantics{contentDescription=page.title}
        .padding(horizontal=8.dp,vertical=7.dp)
    if(side)Row(base,verticalAlignment=Alignment.CenterVertically) {
        StudioGlyph(page.icon(),color);Spacer(Modifier.width(7.dp))
        Text(page.title,color=color,fontSize=12.sp,fontWeight=if(selected)FontWeight.SemiBold else FontWeight.Normal)
    } else Column(base,horizontalAlignment=Alignment.CenterHorizontally,verticalArrangement=Arrangement.Center){
        StudioGlyph(page.icon(),color);Spacer(Modifier.height(4.dp))
        Text(page.short,color=color,fontSize=11.sp,lineHeight=15.sp,textAlign=TextAlign.Center)
    }
}

/** Single scrollable selected page, fixed navigation and an always reachable Done.
 * No settings state is duplicated in the layout, and no new UI dependencies. */
@Composable
internal fun SettingsScaffold(current:Int,choose:(Int)->Unit,onDismiss:()->Unit,
    content:@Composable ()->Unit) {
    Dialog(onDismissRequest=onDismiss,properties=DialogProperties(usePlatformDefaultWidth=false)) {
        BoxWithConstraints(Modifier.fillMaxSize().padding(8.dp),contentAlignment=Alignment.Center) {
            val plan=SettingsViewport.plan(maxWidth.value.toInt(),maxHeight.value.toInt())
            Surface(Modifier.size(plan.width.dp,plan.height.dp),shape=menuShape,color=deskPanel,tonalElevation=0.dp) {
                Column(Modifier.fillMaxSize()) {
                    Row(Modifier.fillMaxWidth().padding(horizontal=16.dp,vertical=10.dp),
                        verticalAlignment=Alignment.CenterVertically) {
                        StudioGlyph(StudioIcon.Settings,deskOrange)
                        Spacer(Modifier.width(10.dp))
                        Column(Modifier.weight(1f)) {
                            Text("设置",fontSize=20.sp,fontWeight=FontWeight.SemiBold)
                            Text("更改即时应用",fontSize=11.sp,color=muted)
                        }
                        DeskButton("完成",showLabel=true,active=true,click=onDismiss)
                    }
                    HorizontalDivider(color=rule)
                    if(plan.side)Row(Modifier.weight(1f).fillMaxWidth()) {
                        Column(Modifier.width(plan.navWidth.dp).fillMaxHeight().background(deskDark)
                            .verticalScroll(rememberScrollState()).padding(6.dp),verticalArrangement=Arrangement.spacedBy(3.dp)) {
                            SettingsPage.entries.forEachIndexed{idx,item->SettingsNavItem(item,current==idx,true){choose(idx)}}
                        }
                        VerticalDivider(color=rule)
                        Box(Modifier.weight(1f).fillMaxHeight(),contentAlignment=Alignment.TopCenter){
                            Box(Modifier.widthIn(max=SettingsReadingPlan.contentWidth(plan.width-plan.navWidth).dp).fillMaxWidth().fillMaxHeight()){key(current){content()}}
                        }
                    } else {
                        Row(Modifier.fillMaxWidth().background(deskDark).horizontalScroll(rememberScrollState())
                            .padding(horizontal=6.dp,vertical=3.dp),horizontalArrangement=Arrangement.spacedBy(3.dp)) {
                            SettingsPage.entries.forEachIndexed{idx,item->SettingsNavItem(item,current==idx,false){choose(idx)}}
                        }
                        HorizontalDivider(color=rule)
                        Box(Modifier.weight(1f).fillMaxWidth(),contentAlignment=Alignment.TopCenter){
                            Box(Modifier.widthIn(max=SettingsReadingPlan.contentWidth(plan.width).dp).fillMaxWidth().fillMaxHeight()){key(current){content()}}
                        }
                    }

                }
            }
        }
    }
}

@Composable
internal fun SettingSwitch(title:String,checked:Boolean,enabled:Boolean=true,change:(Boolean)->Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min=52.dp).clip(controlShape)
        .toggleable(checked,enabled=enabled,role=Role.Switch,onValueChange=change)
        .padding(start=0.dp,end=2.dp,top=4.dp,bottom=4.dp),verticalAlignment=Alignment.CenterVertically) {
        Text(title,Modifier.weight(1f),fontSize=13.sp,color=if(enabled)Color.White else muted)
        Spacer(Modifier.width(12.dp))
        Switch(checked=checked,onCheckedChange=null,enabled=enabled,
            colors=SwitchDefaults.colors(checkedThumbColor=Color(0xff202020),checkedTrackColor=deskOrange,
                uncheckedThumbColor=muted,uncheckedTrackColor=deskDark,uncheckedBorderColor=rule))
    }
}

@Composable
private fun LayoutChoiceCard(value:AdjustmentLayout,active:Boolean,modifier:Modifier,choose:()->Unit) {
    val lr=value==AdjustmentLayout.Lightroom
    Column(modifier.clip(controlShape).background(if(active)studioSelected else deskDark)
        .selectable(selected=active,onClick=choose,role=Role.RadioButton)
        .semantics{contentDescription=if(lr)"Lightroom 式" else "工坊式"}
        .padding(horizontal=12.dp,vertical=13.dp),verticalArrangement=Arrangement.spacedBy(8.dp)) {
        Text(if(lr)"Lightroom 式" else "工坊式",fontSize=13.sp,fontWeight=FontWeight.Medium,color=if(active)deskOrange else Color.White)
        Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.spacedBy(4.dp)) {
            SettingsReadingPlan.previewTools(value).forEach { spec ->
                Column(Modifier.weight(1f),horizontalAlignment=Alignment.CenterHorizontally) {
                    StudioGlyph(mobileToolIcon(spec.key),if(active)deskOrange else muted)
                    Spacer(Modifier.height(4.dp))
                    Text(spec.label,fontSize=11.sp,color=Color.White,textAlign=TextAlign.Center,maxLines=2)
                }
            }
        }
        Text(if(lr)"蒙版 · 光学 · 预设" else "LCh · 局部 · 版本",fontSize=11.sp,color=muted,lineHeight=15.sp)
    }
}

@Composable
internal fun SettingsLayoutChoices(current:AdjustmentLayout,choose:(AdjustmentLayout)->Unit) {
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        if(SettingsReadingPlan.twoStyleChoices(maxWidth.value,LocalDensity.current.fontScale))Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.spacedBy(8.dp)) {
            AdjustmentLayout.entries.forEach{value->LayoutChoiceCard(value,current==value,Modifier.weight(1f)){choose(value)}}
        } else Column(Modifier.fillMaxWidth(),verticalArrangement=Arrangement.spacedBy(8.dp)) {
            AdjustmentLayout.entries.forEach{value->LayoutChoiceCard(value,current==value,Modifier.fillMaxWidth()){choose(value)}}
        }
    }
    Text("切换工具分组与顺序，显影引擎和配方不变。",fontSize=11.sp,color=muted)
}
