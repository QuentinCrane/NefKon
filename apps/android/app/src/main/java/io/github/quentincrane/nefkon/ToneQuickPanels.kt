package io.github.quentincrane.nefkon

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

private val bwChannels=listOf("红","橙","黄","绿","青","蓝","紫","洋红")
private val bwSwatches=listOf(0xffe35a57,0xffe99550,0xffe9ca62,0xff7aad71,0xff50b8c0,0xff658ae1,0xff9b75d4,0xffcb6ba5).map{Color(it)}

@Composable
internal fun MonochromeMixPanel(edit:Recipe,enabled:Boolean,compactHeight:Dp?=null,
    change:(Recipe,String?)->Unit) {
    if(!edit.monochrome) {
        if(edit.style in listOf(3,9,10) || (edit.style==0 && edit.nativePicture in listOf(4,10,11)))
            Text("当前照片风格本身为黑白",fontSize=11.sp,color=muted)
        return
    }
    var channel by rememberSaveable{mutableIntStateOf(0)}
    Row(Modifier.fillMaxWidth(),verticalAlignment=Alignment.CenterVertically) {
        Text("黑白混色",Modifier.weight(1f),fontSize=13.sp,color=Color.White)
        DeskButton("复位",icon=StudioIcon.Reset,enabled=enabled && edit.bwMix.any{it!=0f}){
            change(edit.copy(bwMix=List(8){0f}),null)
        }
    }
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),horizontalArrangement=Arrangement.spacedBy(4.dp)) {
        bwChannels.forEachIndexed { i,label ->
            Column(Modifier.widthIn(min=48.dp).heightIn(min=48.dp).clip(controlShape)
                .background(if(i==channel)studioSelected else Color.Transparent)
                .selectable(selected=i==channel,onClick={channel=i},role=Role.Tab)
                .padding(5.dp),horizontalAlignment=Alignment.CenterHorizontally,verticalArrangement=Arrangement.Center){
                Spacer(Modifier.size(17.dp).background(bwSwatches[i],CircleShape))
                Text(label,fontSize=11.sp,color=if(i==channel)deskOrange else muted)
            }
        }
    }
    FloatParam(bwChannels[channel],edit.bwMix.getOrElse(channel){0f}*100f,-100f..100f,1f,0,"%",compactHeight,enabled=enabled){
        change(edit.setBwMix(channel,it/100f),"bw_mix_$channel")
    }
}

@Composable
internal fun DynamicTonePanel(edit:Recipe,raw:Boolean,enabled:Boolean,compactHeight:Dp?=null,
    change:(Recipe,String?)->Unit) {
    val available=enabled && edit.isGroupEnabled(GROUP_STYLE)
    if(enabled && !edit.isGroupEnabled(GROUP_STYLE))DeskButton("启用亮暗平衡"){
        change(edit.setGroupEnabled(GROUP_STYLE,true),null)
    }
    Text("提亮暗部，压低亮部 · 无需 HDR",color=muted,fontSize=11.sp)
    if(raw && edit.nativeAdl in 2..6) {
        val pct=listOf(0,0,25,50,75,100,100)[edit.nativeAdl]
        val summary=when{
            edit.dynamicToneExplicit && pct==100 -> "原厂 D-Lighting 已达上限"
            edit.dynamicToneExplicit -> "原厂 D-Lighting 近似 $pct% + 独立调整"
            edit.dynamicTone!=0f -> "旧配方：独立值优先；重新调整后叠加原厂近似"
            else -> "原厂 D-Lighting 近似 $pct%"
        }
        Text(summary,
            color=muted,fontSize=11.sp)
    }
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())) {
        BuiltinPresets.dynamicLevels.forEach{(name,value)->
            DeskButton(name,active=kotlin.math.abs(edit.dynamicTone-value)<.01f,enabled=available){
                change(edit.setDynamicTone(value),null)
            }
        }
    }
    FloatParam("亮暗平衡",edit.dynamicTone*100f,0f..100f,1f,0,"%",compactHeight,enabled=available){
        change(edit.setDynamicTone(it/100f),"dynamic_tone")
    }
}
