package io.github.quentincrane.nefkon

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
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
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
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
                        Text("设置",Modifier.weight(1f),fontSize=20.sp,fontWeight=FontWeight.SemiBold)
                        DeskButton("完成",showLabel=true,active=true,click=onDismiss)
                    }
                    HorizontalDivider(color=rule)
                    if(plan.side)Row(Modifier.weight(1f).fillMaxWidth()) {
                        Column(Modifier.width(plan.navWidth.dp).fillMaxHeight().background(deskDark)
                            .verticalScroll(rememberScrollState()).padding(6.dp),verticalArrangement=Arrangement.spacedBy(3.dp)) {
                            SettingsPage.entries.forEachIndexed{idx,item->SettingsNavItem(item,current==idx,true){choose(idx)}}
                        }
                        VerticalDivider(color=rule)
                        Box(Modifier.weight(1f).fillMaxHeight()){key(current){content()}}
                    } else {
                        Row(Modifier.fillMaxWidth().background(deskDark).horizontalScroll(rememberScrollState())
                            .padding(horizontal=6.dp,vertical=3.dp),horizontalArrangement=Arrangement.spacedBy(3.dp)) {
                            SettingsPage.entries.forEachIndexed{idx,item->SettingsNavItem(item,current==idx,false){choose(idx)}}
                        }
                        HorizontalDivider(color=rule)
                        Box(Modifier.weight(1f).fillMaxWidth()){key(current){content()}}
                    }
                    HorizontalDivider(color=rule)
                    Row(Modifier.fillMaxWidth().padding(horizontal=14.dp,vertical=5.dp),verticalAlignment=Alignment.CenterVertically) {
                        Text("更改即时保存",Modifier.weight(1f),fontSize=11.sp,color=muted,maxLines=1)
                        Text(SettingsPage.entries.getOrElse(current){SettingsPage.Appearance}.title,fontSize=11.sp,color=deskOrange)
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
        .padding(horizontal=10.dp,vertical=4.dp),verticalAlignment=Alignment.CenterVertically) {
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
        .padding(10.dp),horizontalAlignment=Alignment.Start) {
        Canvas(Modifier.fillMaxWidth().height(70.dp)) {
            val pad=6.dp.toPx()
            val w=size.width-pad*2;val h=size.height-pad*2
            val r=CornerRadius(3.dp.toPx())
            drawRoundRect(Color(0xff121416),Offset(pad,pad),Size(w,h),r)
            if(lr) {
                drawRoundRect(Color(0xff39434a),Offset(pad+w*.12f,pad+h*.08f),Size(w*.76f,h*.57f),r)
                val span=w*.82f/5f
                repeat(5) { i ->
                    val x=pad+w*.09f+span*i
                    drawRoundRect(if(i==0)deskOrange else Color(0xff6b7176),Offset(x,pad+h*.77f),Size(span*.62f,h*.12f),r)
                }
            } else {
                drawRoundRect(Color(0xff39434a),Offset(pad+w*.06f,pad+h*.10f),Size(w*.54f,h*.80f),r)
                repeat(4) { i ->
                    drawRoundRect(if(i==0)deskOrange else Color(0xff74797d),Offset(pad+w*.66f,pad+h*(.16f+i*.18f)),Size(w*.26f,h*.055f),r)
                }
            }
        }
        Text(if(lr)"Lightroom 式" else "工坊式",fontSize=13.sp,fontWeight=FontWeight.Medium,color=if(active)deskOrange else Color.White)
        Text(if(lr)"光线、颜色、效果、蒙版" else "光影、色彩、曲线与传统工具",fontSize=11.sp,color=muted,lineHeight=15.sp)
    }
}

@Composable
internal fun SettingsLayoutChoices(current:AdjustmentLayout,choose:(AdjustmentLayout)->Unit) {
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        if(maxWidth>=300.dp)Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.spacedBy(8.dp)) {
            AdjustmentLayout.entries.forEach{value->LayoutChoiceCard(value,current==value,Modifier.weight(1f)){choose(value)}}
        } else Column(Modifier.fillMaxWidth(),verticalArrangement=Arrangement.spacedBy(8.dp)) {
            AdjustmentLayout.entries.forEach{value->LayoutChoiceCard(value,current==value,Modifier.fillMaxWidth()){choose(value)}}
        }
    }
    Text("只调整工具组织，显影引擎和配方不变。",fontSize=11.sp,color=muted)
}
