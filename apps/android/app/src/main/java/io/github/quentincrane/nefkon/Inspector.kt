package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.ui.draw.clip
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import kotlinx.coroutines.*
import kotlin.math.roundToInt
import kotlin.math.sqrt

internal val deskBar = Color(0xff25272a)
internal val deskPanel = Color(0xff202225)
internal val deskDark = Color(0xff181a1c)
internal val deskOrange = Color(0xffff8b3c)
internal val rule = Color(0xff383a3d)

internal val studioFill = Color(0xff34373b)
internal val studioLine = Color(0xff3e4145)
internal val studioSelected = Color(0xff4c3325)
internal val controlShape = RoundedCornerShape(7.dp)
internal val frameShape = RoundedCornerShape(9.dp)
internal val menuShape = RoundedCornerShape(10.dp)

internal enum class Control { Action, Tab, Menu, Field }

// Match studio.rs flat_controls. Only the inset face changes on press, so the
// visible icon and the 48 dp touch target can be sized independently.
@Composable
internal fun DeskButton(
    title: String, modifier: Modifier = Modifier, active: Boolean = false, enabled: Boolean = true,
    kind: Control = Control.Action, icon: StudioIcon? = null, showLabel: Boolean = icon == null,
    click: () -> Unit
) {
    val input = remember { MutableInteractionSource() }
    val pressed by input.collectIsPressedAsState()
    val tab = kind == Control.Tab
    val field = kind == Control.Field
    val panel = icon == StudioIcon.LeftPanel || icon == StudioIcon.RightPanel
    val foreground = when {
        !enabled -> Color(0xff747679)
        pressed -> Color.White
        panel -> if (active) Color(0xffe0e0e0) else Color.Gray
        active -> deskOrange
        tab -> muted
        else -> Color(0xffdadada)
    }
    val fill = when {
        pressed -> Color(0xff434343)
        field -> studioFill
        else -> Color.Transparent
    }
    Box(
        modifier.sizeIn(minWidth = 48.dp, minHeight = 48.dp)
            .semantics {
                if (tab || panel || active) selected = active
                if (!showLabel) contentDescription = title
            }
            .clickable(enabled = enabled, role = if (tab) Role.Tab else Role.Button,
                interactionSource = input, indication = null, onClick = click),
        contentAlignment = Alignment.Center
    ) {
        val face = if (field) Modifier.fillMaxWidth().border(1.dp, studioLine, controlShape)
            else Modifier.widthIn(min = 34.dp)
        Row(face.heightIn(min = 32.dp).background(fill, controlShape)
            .padding(horizontal = if (field) 10.dp else 6.dp, vertical = 3.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.Center) {
            if (icon != null) {
                StudioGlyph(icon, foreground)
                if (showLabel) Spacer(Modifier.width(5.dp))
            }
            if (showLabel) Text(title, if (field) Modifier.weight(1f) else Modifier,
                color = foreground, fontSize = 13.sp, lineHeight = 18.sp,
                maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (kind == Control.Menu || field) {
                Spacer(Modifier.width(7.dp))
                Canvas(Modifier.size(9.dp, 6.dp)) {
                    drawPath(Path().apply {
                        moveTo(0f, 0f)
                        lineTo(size.width, 0f)
                        lineTo(size.width / 2, size.height)
                        close()
                    }, foreground)
                }
            }
        }
        if (tab && active) Spacer(Modifier.align(Alignment.BottomCenter).width(32.dp).height(2.dp)
            .background(deskOrange, CircleShape))
    }
}

@Composable
internal fun DeskTab(title:String,modifier:Modifier=Modifier,active:Boolean=false,enabled:Boolean=true,
                     click:()->Unit) = DeskButton(title,modifier,active,enabled,Control.Tab,click=click)

@Composable
internal fun DeskMenu(title:String,names:List<String>,current:Int,field:Boolean=false,choose:(Int)->Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        DeskButton(title,active=open,kind=if(field) Control.Field else Control.Menu) {open=true}
        DropdownMenu(expanded=open,onDismissRequest={open=false},shape=menuShape,containerColor=deskBar) {
            names.forEachIndexed { i,name ->
                DropdownMenuItem(modifier=Modifier.padding(horizontal=5.dp).clip(controlShape)
                    .background(if(current==i) studioSelected else Color.Transparent),
                    text={Text(name,color=if(current==i) deskOrange else Color.White)},
                    onClick={open=false;choose(i)})
            }
        }
    }
}

// Sample the same preview the user is viewing. No extra file read or full RAW decode.
private fun distribution(image:Bitmap):Array<FloatArray> {
    val channels=Array(3) { FloatArray(128) }
    val row=IntArray(image.width)
    val step=(maxOf(image.width,image.height)/320).coerceAtLeast(1)
    for(y in 0 until image.height step step) {
        image.getPixels(row,0,image.width,0,y,image.width,1)
        for(x in row.indices step step) {
            val pixel=row[x]
            channels[0][(pixel ushr 17) and 127]++
            channels[1][(pixel ushr 9) and 127]++
            channels[2][(pixel ushr 1) and 127]++
        }
    }
    val peak=channels.maxOf { it.max() }.coerceAtLeast(1f)
    channels.forEach { values -> for(i in values.indices) values[i]=sqrt(values[i]/peak) }
    return channels
}

@Composable
internal fun Histogram(image:Bitmap?,compact:Boolean=false) {
    var bins by remember { mutableStateOf<Array<FloatArray>?>(null) }
    var channel by rememberSaveable { mutableIntStateOf(0) }
    val names=listOf("RGB","红色","绿色","蓝色")
    LaunchedEffect(image) {
        bins=image?.let { withContext(Dispatchers.Default) { distribution(it) } }
    }
    if(!compact) Row(Modifier.fillMaxWidth().padding(start=12.dp),verticalAlignment=Alignment.CenterVertically) {
        Text("直方图",Modifier.weight(1f),fontSize=14.sp)
        DeskMenu(names[channel],names,channel) {channel=it}
    }
    val chart = if(compact) Modifier.height(60.dp).padding(vertical=4.dp)
        .clip(frameShape).clickable(onClickLabel="切换通道") {channel=(channel+1)%names.size}
    else Modifier.height(104.dp).padding(start=9.dp,end=9.dp,bottom=10.dp)
    Canvas(chart.fillMaxWidth().clip(frameShape).background(Color(0xff101010))
        .padding(6.dp)
        .semantics {contentDescription="预览直方图 ${names[channel]}"}) {
        repeat(3) { i ->
            val x=size.width*(i+1)/4
            drawLine(rule,Offset(x,0f),Offset(x,size.height))
        }
        val inks=listOf(Color(0xffff8585),Color(0xff9be49a),Color(0xff9dbbff))
        bins?.forEachIndexed { n,values ->
            if(channel!=0 && channel!=n+1) return@forEachIndexed
            val path=Path()
            values.forEachIndexed { i,v ->
                val x=i*size.width/values.lastIndex
                val y=(1f-v)*size.height
                if(i==0) path.moveTo(x,y) else path.lineTo(x,y)
            }
            drawPath(path,inks[n],style=Stroke(1.dp.toPx()))
            path.lineTo(size.width,size.height)
            path.lineTo(0f,size.height)
            path.close()
            drawPath(path,inks[n].copy(alpha=.21f))
        }
    }
}

private val groups = linkedMapOf(
    "曝光补偿" to listOf(0),
    "白平衡" to listOf(1,2),
    "亮度与色彩" to listOf(3,4,14,15,5,6,16,17,18),
    "色调曲线" to listOf(22,27,28,29,23),
    "LCh 调整" to listOf(24,25,26),
    "细节与降噪" to listOf(7,8,9,19),
    "镜头校正" to listOf(20,21),
    "裁切" to listOf(10,11,12,13)
)

@Composable
internal fun Parameter(i:Int,value:Int,compactHeight:Dp?=null,update:(Int)->Unit) {
    val range=toolRange(i)
    val text=when {
        i!=0 -> "$value%"
        compactHeight!=null -> "%.2f EV".format(value/100f)
        else -> "%.2f".format(value/100f)
    }
    val number:@Composable ()->Unit = {
        Box(Modifier.width(70.dp).heightIn(min=24.dp).background(deskDark,controlShape)
            .padding(horizontal=3.dp,vertical=2.dp),contentAlignment=Alignment.Center) {
            Text(text,fontSize=12.sp,lineHeight=16.sp,maxLines=1,color=Color(0xffdadada),
                fontFamily=androidx.compose.ui.text.font.FontFamily.Monospace)
        }
    }
    fun step(n:Int) = update((value+n).coerceIn(range.start.toInt(),range.endInclusive.toInt()))
    if(compactHeight!=null) {
        Row(Modifier.fillMaxWidth().heightIn(min=compactHeight),verticalAlignment=Alignment.CenterVertically) {
            Column(Modifier.width(76.dp).heightIn(min=48.dp).clip(controlShape).clickable(onClickLabel="归零") {update(0)},
                verticalArrangement=Arrangement.Center) {
                Text(tools[i],Modifier.padding(start=3.dp,bottom=2.dp),fontSize=13.sp,lineHeight=18.sp,
                    maxLines=1,overflow=TextOverflow.Ellipsis)
                number()
            }
            DeskButton("减小${tools[i]}",icon=StudioIcon.Minus) {step(-1)}
            Box(Modifier.weight(1f)) { AdjustmentSlider(i,value,range,update) }
            DeskButton("增大${tools[i]}",icon=StudioIcon.Plus) {step(1)}
        }
        return
    }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val showReset = maxWidth >= 288.dp
        Row(Modifier.fillMaxWidth(),verticalAlignment=Alignment.CenterVertically) {
            Text(if(i==0) "EV" else tools[i],Modifier.weight(1f),maxLines=1,fontSize=13.sp,
                overflow=TextOverflow.Ellipsis,color=if(value==0) muted else Color.White)
            DeskButton("减小${tools[i]}",icon=StudioIcon.Minus) {step(-1)}
            Box(Modifier.width(70.dp).height(48.dp).clip(controlShape).clickable(onClickLabel="归零") {update(0)},
                contentAlignment=Alignment.Center) {
                number()
            }
            DeskButton("增大${tools[i]}",icon=StudioIcon.Plus) {step(1)}
            if(showReset) DeskButton("复位${tools[i]}",icon=StudioIcon.Reset,enabled=value!=0) {update(0)}
        }
    }
    AdjustmentSlider(i,value,range,update)
}

@Composable
private fun AdjustmentSlider(i:Int,value:Int,range:ClosedFloatingPointRange<Float>,update:(Int)->Unit) {
    val span=range.endInclusive-range.start
    val state=remember(i) { SliderState() }
    state.value=(value-range.start)/span
    val input=remember {MutableInteractionSource()}
    val dragged by input.collectIsDraggedAsState()
    Slider(state=state,interactionSource=input,onValueChange={update((range.start+span*it).roundToInt())},onValueChangeFinished={},
        modifier=Modifier.fillMaxWidth().semantics {contentDescription=tools[i]},
        thumb={
            Box(Modifier.size(18.dp).border(1.dp,if(dragged) deskOrange else Color.Transparent,CircleShape),
                contentAlignment=Alignment.Center) {
                Box(Modifier.size(if(dragged) 12.dp else 10.dp).background(if(value==0) Color(0xffdadada) else deskOrange,CircleShape))
            }
        },
        track={
            Canvas(Modifier.fillMaxWidth().height(18.dp)) {
                val y=size.height/2
                val zero=-range.start/(range.endInclusive-range.start)
                fun line(start:Float,end:Float,color:Color) =
                    drawLine(color,Offset(size.width*start,y),Offset(size.width*end,y),3.dp.toPx(),cap=StrokeCap.Round)
                line(0f,1f,Color(0xff4a4a4a))
                val x=zero*size.width
                drawLine(Color(0xff848484),Offset(x,y-5.dp.toPx()),Offset(x,y+5.dp.toPx()),1.dp.toPx())
                if(value!=0) line(zero,(value-range.start)/span,deskOrange)
            }
        })
}

@Composable
internal fun Inspector(p:Photo?,mark:Mark,image:Bitmap?,edit:Recipe,editing:Boolean,
                       openPhoto:()->Unit,change:(Recipe)->Unit,clipboard:Recipe?,copy:()->Unit,
                       horizontal:Boolean) {
    var info by rememberSaveable(editing) { mutableStateOf(!editing) }
    val header:@Composable ()->Unit = {
        Histogram(image)
        HorizontalDivider(color=rule)
        Row(Modifier.fillMaxWidth()) {
            DeskTab("调整",Modifier.weight(1f),!info,p!=null) { if(editing) info=false else openPhoto() }
            DeskTab("信息",Modifier.weight(1f),info) {info=true}
        }
        HorizontalDivider(color=rule)
    }
    val controls:@Composable ()->Unit = {
        if(p==null) {
            Text("尚未选择照片",Modifier.padding(14.dp),fontSize=13.sp,color=muted)
        } else if(info) {
            PhotoInfo(p,mark,image)
        } else {
            Row(Modifier.fillMaxWidth(),horizontalArrangement=Arrangement.SpaceEvenly) {
                DeskButton("旋转",icon=StudioIcon.Rotate) {change(edit.rotate())}
                DeskButton("重置全部参数",icon=StudioIcon.Reset) {change(Recipe())}
                DeskButton("复制",icon=StudioIcon.Copy,click=copy)
                DeskButton("粘贴",icon=StudioIcon.Paste,enabled=clipboard!=null) {clipboard?.let(change)}
            }
            HorizontalDivider(color=rule)
            Column(Modifier.fillMaxWidth().padding(horizontal=12.dp,vertical=6.dp)) {
                Text("照片风格",fontSize=14.sp)
                DeskMenu(looks[edit.style],looks,edit.style,field=true) {change(edit.copy(style=it))}
            }
            groups.forEach { (name,indices) ->
                var expanded by rememberSaveable {mutableStateOf(name=="曝光补偿")}
                HorizontalDivider(color=rule)
                Row(Modifier.fillMaxWidth().heightIn(min=48.dp).clickable {expanded=!expanded}
                    .padding(horizontal=12.dp),verticalAlignment=Alignment.CenterVertically) {
                    Text(if(expanded) "▾   " else "▸   ",color=muted)
                    Text(name,Modifier.weight(1f),fontSize=14.sp)
                    if(indices.any {edit.values[it]!=0}) Text("●",color=deskOrange,fontSize=11.sp)
                }
                if(expanded) Column(Modifier.padding(horizontal=12.dp)) {
                    indices.forEach { i -> Parameter(i,edit.values[i]) {change(edit.change(i,it))} }
                }
            }
        }
    }
    if(horizontal) Row(Modifier.fillMaxSize().background(deskPanel)) {
        Column(Modifier.fillMaxWidth(.36f).verticalScroll(rememberScrollState())) {header()}
        VerticalDivider(color=rule)
        Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) {controls()}
    } else BoxWithConstraints(Modifier.fillMaxSize().background(deskPanel)) {
        if(maxHeight>=440.dp) Column {
            header()
            Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) { controls() }
        } else Column(Modifier.verticalScroll(rememberScrollState())) {
            header()
            controls()
        }
    }
}

@Composable
internal fun PhotoInfo(p:Photo,mark:Mark,image:Bitmap?) {
    Column(Modifier.padding(14.dp),verticalArrangement=Arrangement.spacedBy(12.dp)) {
        Text(p.name,fontSize=15.sp)
        val fields=listOf("文件夹" to p.folder.ifEmpty {"当前目录"},
            "格式" to p.name.substringAfterLast('.').uppercase(),
            "文件大小" to "%.2f MB".format(p.bytes/1048576f),
            "预览尺寸" to (image?.let {"${it.width} × ${it.height}"} ?: "—"),
            "评级" to if(mark.stars<0) "淘汰" else "${mark.stars} 星",
            "色标" to if(mark.label==0) "无" else mark.label.toString(),
            "来源" to if(mark.offline) "离线原片" else "授权目录",
            "调整" to if(mark.edited) "已保存" else "未调整")
        fields.forEach { (label,value) ->
            Row {
                Text(label,Modifier.width(76.dp),color=muted,fontSize=13.sp)
                Text(value,fontSize=13.sp)
            }
        }
    }
}
