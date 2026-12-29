package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*

internal val phoneGroups=linkedMapOf(
    "光影" to listOf(0,3,4,5,14,15,18),
    "色彩" to listOf(1,2,6,17,16),
    "细节" to listOf(7,8,9,19),
    "曲线" to listOf(22,27,28,29,23),
    "LCh" to listOf(24,25,26),
    "镜头" to listOf(20,21),
    "裁切" to listOf(10,11,12,13)
)

// The panel uses the space left by a fitted landscape photo. Keep a useful
// minimum for portrait photos and short windows, and never cover the canvas.
internal fun phonePanelHeight(width:Dp,height:Dp,stripHeight:Dp,aspect:Float):Dp {
    val available=height-96.dp-48.dp-stripHeight
    val maximum=(available*.59f).coerceIn(0.dp,376.dp)
    val minimum=minOf(maximum,if(available>=410.dp) 222.dp else 166.dp)
    return (available-width/aspect.coerceIn(.6f,2.1f)).coerceIn(minimum,maximum)
}

@Composable
internal fun PhoneInspector(p:Photo,mark:Mark,image:Bitmap?,edit:Recipe,group:String,
                            pick:(String)->Unit,change:(Recipe)->Unit) {
    var info by rememberSaveable {mutableStateOf(false)}
    BoxWithConstraints(Modifier.fillMaxSize().background(deskPanel)) {
        val small=maxHeight<213.dp
        // Keep the last visible slider clear of the system bar, even on a short phone.
        val room=maxHeight-61.dp-(if(small) 0.dp else 48.dp)
        val rows=(room/52.dp).toInt().coerceAtLeast(1)
        val rowHeight=(room/rows.toFloat()).coerceIn(48.dp,68.dp)
        val names=phoneGroups.keys.toList()
        val visible=when {
            maxWidth>=367.dp -> names.size
            maxWidth>=305.dp -> 4
            else -> 3
        }
        Column {
            Row(Modifier.fillMaxWidth().padding(start=if(small) 0.dp else 10.dp,end=4.dp),
                verticalAlignment=Alignment.CenterVertically) {
                if(small) DeskMenu(group,names,names.indexOf(group)) { info=false;pick(names[it]) }
                Box(Modifier.weight(1f)) { Histogram(image,compact=true) }
                DeskMenu(looks[edit.style],looks,edit.style) { change(edit.copy(style=it)) }
                DeskButton(if(info) "返回" else "信息",icon=if(info) StudioIcon.Previous else StudioIcon.Info,active=info) {info=!info}
            }
            if(!small) Row(Modifier.fillMaxWidth().background(deskBar).horizontalScroll(rememberScrollState()),
                horizontalArrangement=Arrangement.SpaceEvenly) {
                names.take(visible).forEach { name ->
                    DeskTab(name,active=!info && group==name) { info=false;pick(name) }
                }
                if(visible<names.size) {
                    val rest=names.drop(visible)
                    DeskMenu(if(group in rest) group else "更多",rest,rest.indexOf(group)) {info=false;pick(rest[it])}
                }
            }
            HorizontalDivider(color=rule)
            key(group,info) {
                Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState())) {
                    if(info) PhotoInfo(p,mark,image)
                    else {
                        if(group=="裁切") DeskButton("顺时针旋转") {change(edit.rotate())}
                        phoneGroups.getValue(group).forEach { i ->
                            Box(Modifier.padding(start=13.dp,end=3.dp)) {
                                Parameter(i,edit.values[i],compactHeight=rowHeight) {change(edit.change(i,it))}
                            }
                        }
                    }
                }
            }
        }
    }
}

internal data class PhoneCommand(val title:String,val enabled:Boolean=true,val run:()->Unit)

@Composable
internal fun PhoneHeader(p:Photo?,index:Int,count:Int,selected:Int,wide:Boolean,
    dirty:Boolean,canSave:Boolean,save:()->Unit,open:()->Unit,export:()->Unit,
    menu:List<PhoneCommand>,modes:@Composable ()->Unit) {
    var expanded by remember {mutableStateOf(false)}
    Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().background(deskDark),verticalAlignment=Alignment.CenterVertically) {
            Row(Modifier.weight(1f).heightIn(min=48.dp).clickable(onClickLabel="更多操作"){expanded=true}
                .padding(start=10.dp),verticalAlignment=Alignment.CenterVertically) {
                Image(painterResource(R.drawable.nefkon_mark),null,Modifier.size(24.dp))
                Spacer(Modifier.width(8.dp))
                Column {
                    Text(p?.name ?: "NefKon",fontSize=if(p==null) 18.sp else 14.sp,
                        fontWeight=FontWeight.Medium,lineHeight=19.sp,maxLines=1,overflow=TextOverflow.Ellipsis)
                    if(p!=null) Text("${index+1} / $count   ·   "+when {
                        dirty -> "未保存"
                        p.raw -> "RAW"
                        else -> "JPEG"
                    },fontSize=11.sp,lineHeight=15.sp,maxLines=1,color=if(dirty) deskOrange else muted)
                }
            }
            if(wide) modes()
            if(p==null) DeskButton("打开",icon=StudioIcon.Open,showLabel=true,click=open)
            if(dirty) DeskButton("保存",active=true,enabled=canSave,click=save)
            DeskButton(if(p==null && selected>0) "批量" else "导出",icon=StudioIcon.Export,showLabel=!wide,enabled=count>0,click=export)
            Box {
                DeskButton("更多操作",icon=StudioIcon.More) {expanded=true}
                DropdownMenu(expanded=expanded,onDismissRequest={expanded=false},shape=menuShape,containerColor=deskBar) {
                    menu.forEach { action ->
                        DropdownMenuItem(text={Text(action.title)},enabled=action.enabled,
                            onClick={expanded=false;action.run()})
                    }
                }
            }
        }
        if(!wide) Row(Modifier.fillMaxWidth().background(deskBar).horizontalScroll(rememberScrollState()),
            verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.SpaceEvenly) {modes()}
    }
}
