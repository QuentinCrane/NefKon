package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.foundation.lazy.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import kotlinx.coroutines.*

internal val filters=listOf("全部","入选","四星以上","淘汰","已调","RAW","JPEG","未评")
internal val sortNames=listOf("目录顺序","文件名升序","文件名降序","最近修改","最早修改","文件由大到小",
    "文件由小到大","星级优先","色标顺序","格式顺序","已调整优先")

internal fun List<Photo>.orderedBy(order:Int,a:Album):List<Photo> = when(order) {
    1 -> sortedBy {it.name.lowercase()}
    2 -> sortedByDescending {it.name.lowercase()}
    3 -> sortedByDescending {it.revision.substringAfter('|').toLongOrNull()}
    4 -> sortedBy {it.revision.substringAfter('|').toLongOrNull()}
    5 -> sortedByDescending {it.bytes}
    6 -> sortedBy {it.bytes}
    7 -> sortedByDescending {a.mark(it).stars}
    8 -> sortedBy {a.mark(it).label}
    9 -> sortedBy {it.extension}
    10 -> sortedByDescending {a.mark(it).edited}
    else -> this
}

@Composable
private fun Navigator(a:Album,image:Bitmap?,folder:String,select:(String)->Unit,
                      open:()->Unit,recent:(()->Unit)?,offline:()->Unit,refresh:()->Unit,help:()->Unit) {
    val folders=remember(a.photos) {
        a.photos.map {it.folder}.distinct().flatMap { path ->
            path.indices.filter {path[it]=='/'}.map {path.take(it+1)}
        }.distinct().sorted()
    }
    val counts=remember(a.marks) { a.marks.values.count {it.stars>0} to a.marks.values.count {it.edited} }
    LazyColumn(Modifier.fillMaxSize().background(deskPanel)) {
        item {
            Text("导航",Modifier.padding(12.dp),fontSize=14.sp)
            Box(Modifier.fillMaxWidth().padding(horizontal=9.dp).aspectRatio(1.5f)
                .clip(frameShape).background(Color(0xff101010)).padding(6.dp),contentAlignment=Alignment.Center) {
                if(image!=null) Image(image.asImageBitmap(),"导航预览",Modifier.fillMaxSize())
                else Image(painterResource(R.drawable.nefkon),null,Modifier.size(48.dp))
            }
            Spacer(Modifier.height(10.dp))
            HorizontalDivider(color=rule)
            Row(Modifier.fillMaxWidth(),verticalAlignment=Alignment.CenterVertically) {
                Text("文件夹",Modifier.weight(1f).padding(start=12.dp),fontSize=14.sp)
                DeskButton("浏览…",click=open)
            }
        }
        items(listOf("")+folders,key={it}) { path ->
            val active=folder==path
            val title=if(path.isEmpty()) a.message else path.dropLast(1).substringAfterLast('/')
            Row(Modifier.fillMaxWidth().padding(horizontal=8.dp).clip(controlShape).background(if(active) studioSelected else deskDark)
                .clickable {select(path)}.heightIn(min=48.dp),verticalAlignment=Alignment.CenterVertically) {
                Spacer(Modifier.width(3.dp).height(26.dp).background(if(active) deskOrange else Color.Transparent))
                Text(if(path.isEmpty()) "▾" else "▹",Modifier.padding(start=(8+path.count{it=='/'}.coerceAtMost(4)*8).dp,end=6.dp),
                    color=if(active) deskOrange else muted)
                StudioGlyph(StudioIcon.Folder,if(active) deskOrange else muted)
                Text(title,Modifier.padding(start=7.dp,end=4.dp),fontSize=13.sp,maxLines=2,overflow=TextOverflow.Ellipsis)
            }
        }
        item {
            Spacer(Modifier.height(12.dp))
            HorizontalDivider(color=rule)
            DeskButton("离线原片",icon=StudioIcon.Offline,showLabel=true,active=a.tree==null && a.photos.isNotEmpty(),click=offline)
            if(recent!=null) DeskButton("最近目录",icon=StudioIcon.Recent,showLabel=true,click=recent)
            if(a.tree!=null) DeskButton("重新扫描",icon=StudioIcon.Refresh,showLabel=true,click=refresh)
            HorizontalDivider(color=rule)
            Text("入选   ${counts.first}     已调   ${counts.second}",Modifier.padding(12.dp),color=muted,fontSize=13.sp)
            DeskButton("使用说明",icon=StudioIcon.Info,showLabel=true,click=help)
        }
    }
}

@Composable
private fun Filmstrip(lib:Library,sequence:List<Photo>,p:Photo,base:Photo?,height:Dp,select:(Photo)->Unit) {
    val list=rememberLazyListState()
    val index=sequence.indexOf(p)
    LaunchedEffect(index,sequence.size) {
        if(index>=0) list.scrollToItem(maxOf(0,index-1))
    }
    LazyRow(Modifier.fillMaxWidth().height(height).background(deskDark).padding(vertical=5.dp),
        state=list,horizontalArrangement=Arrangement.spacedBy(6.dp,Alignment.CenterHorizontally)) {
        items(sequence,key={it.key}) { item ->
            Column(Modifier.width(height*1.28f).fillMaxHeight()
                .clip(frameShape).background(if(item==p) rule else deskDark)
                .border(2.dp,when(item){p -> deskOrange; base -> muted; else -> Color.Transparent},frameShape)
                .clickable(enabled=item!=base) {select(item)}.padding(5.dp),
                horizontalAlignment=Alignment.CenterHorizontally) {
                Box(Modifier.weight(1f).fillMaxWidth().clip(controlShape),contentAlignment=Alignment.Center) { Picture(lib,item,0) }
                if(height>=82.dp) Text(item.name,fontSize=11.sp,lineHeight=15.sp,maxLines=1,overflow=TextOverflow.Ellipsis)
            }
        }
    }
}

@Composable
private fun RatingBar(p:Photo,mark:Mark,lib:Library,index:Int,total:Int,move:(Int)->Unit,compact:Boolean) {
    var labels by remember {mutableStateOf(false)}
    val bar=Modifier.fillMaxWidth().background(deskBar)
    Row(if(compact) bar else bar.horizontalScroll(rememberScrollState()),
        verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.SpaceBetween) {
        Row {
            DeskButton("淘汰",active=mark.stars<0) {lib.change(p) {it.copy(stars=if(it.stars<0) 0 else -1)}}
            Box {
                DeskButton(if(mark.label==0) "色标" else "● ${mark.label}",active=mark.label>0) {labels=true}
                DropdownMenu(expanded=labels,onDismissRequest={labels=false},shape=menuShape,containerColor=deskBar) {
                    colors.forEachIndexed { i,c ->
                        DropdownMenuItem(text={Text(if(i==0) "清除" else "●  $i",color=c)},onClick={
                            labels=false; lib.change(p){it.copy(label=i)}
                        })
                    }
                }
            }
        }
        Row(if(compact) Modifier.weight(1f) else Modifier) {
            val star=if(compact) Modifier.weight(1f).height(48.dp) else Modifier.size(48.dp)
            for(n in 1..5) Box(star.semantics {contentDescription="评为 $n 星"; selected=mark.stars==n}
                .clickable {lib.change(p) {it.copy(stars=if(it.stars==n) 0 else n)}},contentAlignment=Alignment.Center) {
                Text("★",color=if(mark.stars>=n) deskOrange else Color(0xff747679),fontSize=17.sp)
            }
        }
        if(!compact) Row(verticalAlignment=Alignment.CenterVertically) {
            DeskButton("上一张",icon=StudioIcon.Previous,enabled=index>0) {move(-1)}
            Text("${index+1} / $total",fontSize=12.sp,color=muted)
            DeskButton("下一张",icon=StudioIcon.Next,enabled=index+1<total) {move(1)}
        }
    }
}

@Composable
private fun CompareCanvas(a:Album,lib:Library,sequence:List<Photo>,p:Photo,base:Photo,quad:Boolean,
    linked:Boolean,view:Viewport,update:(Viewport)->Unit,move:(Int)->Unit,hide:()->Unit,select:(Photo)->Unit,
    original:Boolean,portrait:Boolean,phone:Boolean) {
    var peek by remember(base) {mutableStateOf(false)}
    val tiles=remember(sequence,p,base,quad) {
        val candidates=sequence.filter {it!=base}
        val active=candidates.indexOf(p).coerceAtLeast(0)
        val start=(active/3*3).coerceAtMost(candidates.size-3)
        if(quad) listOf(base)+candidates.subList(start,start+3) else listOf(base,p)
    }
    Column(Modifier.fillMaxSize().background(Color(0xff111111))) {
        tiles.chunked(if(portrait && !quad) 1 else 2).forEach { row ->
            Row(Modifier.weight(1f).fillMaxWidth()) {
                row.forEach { item ->
                    val active=item==p
                    var independent by remember(item,linked) {mutableStateOf(view)}
                    Column(Modifier.weight(1f).fillMaxHeight().padding(1.dp)
                        .clip(frameShape).border(2.dp,if(active) deskOrange else rule,frameShape).padding(2.dp).clip(controlShape)) {
                        val hold=phone && item==base
                        val header=Modifier.fillMaxWidth().background(deskBar)
                        val action=if(hold) header.pointerInput(base) {
                            detectTapGestures(onPress={
                                peek=true
                                try {tryAwaitRelease()} finally {peek=false}
                            })
                        } else header.clickable(enabled=item!=base) {select(item)}
                        val prefix=when {
                            hold -> "按住看 A   "
                            item==base -> "A · 固定   "
                            else -> ""
                        }
                        Text(prefix+item.name,action.heightIn(min=if(phone) 40.dp else 28.dp)
                            .padding(horizontal=6.dp,vertical=if(phone) 12.dp else 6.dp),
                            fontSize=12.sp,lineHeight=16.sp,maxLines=1,overflow=TextOverflow.Ellipsis)
                        CanvasPhoto(Modifier.weight(1f).fillMaxWidth(),lib,item,if(linked || active) view else independent,
                            {if(linked || active) update(it) else independent=it},
                            {if(item!=base) move(it)},{if(active || item==base) hide() else select(item)},"",
                            a.mark(item).takeIf {it.edited && !original}?.recipe)
                    }
                }
            }
        }
    }
    if(peek && phone) {
        // Keep the pressed header composed until the pointer is released.
        CanvasPhoto(Modifier.fillMaxSize(),lib,base,view,{},{},{},"A  ·  ${base.name}",
            a.mark(base).takeIf {it.edited && !original}?.recipe)
    }
}

@Composable
internal fun StudioWorkspace(tablet:Boolean,a:Album,lib:Library,sequence:List<Photo>,draft:MutableState<String?>,
    open:()->Unit,help:()->Unit,recent:(()->Unit)?,folder:String,filterFolder:(String)->Unit,
    selected:Set<String>,clear:()->Unit,export:(List<Photo>)->Unit,gallery:@Composable (Photo?)->Unit) {
    var phoneTools by rememberSaveable {mutableStateOf(true)}
    var phoneGroup by rememberSaveable {mutableStateOf(phoneGroups.keys.first())}
    var sources by remember {mutableStateOf(false)}
    val p=a.selected
    val base=a.base
    var last by rememberSaveable {mutableStateOf("")}
    LaunchedEffect(p) {if(p!=null) last=p.key}
    val focus=p ?: remember(sequence,selected,last) {
        sequence.firstOrNull {it.key in selected} ?: sequence.firstOrNull {it.key==last} ?: sequence.firstOrNull()
    }
    val index=sequence.indexOf(focus)
    val mark=focus?.let {a.mark(it)} ?: Mark()
    val edit=remember(draft.value,mark.recipe) {draft.value?.let(Recipe::parse) ?: mark.recipe}
    val dirty=edit!=mark.recipe
    var original by remember(p) {mutableStateOf(false)}
    var view by remember(base) {mutableStateOf(Viewport())}
    var strip by rememberSaveable {mutableStateOf(true)}
    var hidden by rememberSaveable {mutableStateOf(false)}
    var linked by rememberSaveable {mutableStateOf(true)}
    var quad by rememberSaveable {mutableStateOf(false)}
    var beforeAfter by remember(p,base) {mutableStateOf(false)}
    var detail by remember(p) {mutableStateOf(false)}
    var clipboard by remember {mutableStateOf<Recipe?>(null)}
    var pending by remember {mutableStateOf<(() -> Unit)?>(null)}
    var saving by remember {mutableStateOf(false)}
    val scope=rememberCoroutineScope()
    val undo by lib.history.collectAsState()
    val redo by lib.redoCount.collectAsState()
    var image by remember(focus) {mutableStateOf<Bitmap?>(null)}
    var ready by remember(focus) {mutableStateOf(false)}
    var failure by remember(focus) {mutableStateOf("")}
    var retry by remember {mutableIntStateOf(0)}
    val proof=when {
        p==null || original -> null
        dirty || mark.edited || detail -> edit
        else -> null
    }
    var rendered by remember(focus) {mutableStateOf<Recipe?>(null)}
    LaunchedEffect(focus,proof,p==null,retry) {
        ready=false
        failure=""
        if(focus==null) return@LaunchedEffect
        try {
            val result=when {
                p==null -> lib.load(focus,0)
                proof==null -> lib.load(focus,1)
                dirty -> {
                    delay(65)
                    lib.studio.preview(focus,proof)
                }
                else -> lib.proof(focus,proof)
            }
            ensureActive()
            image=checkNotNull(result) {"暂无预览，请检查原片"}
            rendered=proof
            ready=true
        } catch(e:CancellationException) {throw e}
        catch(e:Exception) {failure=e.message ?: "读取失败"}
    }
    fun navigate(action:()->Unit) {
        if(saving) return
        if(dirty) {
            original=false
            pending=action
        } else action()
    }
    fun save(after:(()->Unit)?=null) {
        if(p==null || !ready || rendered!=edit || original || saving) return
        saving=true
        scope.launch {
            try {
                if(lib.commit(p,edit,image)) {
                    draft.value=null
                    pending=null
                    after?.invoke()
                }
            } finally { saving=false }
        }
    }
    val canSave=ready && rendered==edit && !original && !saving
    pending?.let { action ->
        AlertDialog(shape=menuShape,onDismissRequest={pending=null},title={Text("保存当前调整？")},
            text={Text("${p?.name} 有未保存的修改。")},
            confirmButton={TextButton({save(action)},enabled=canSave) {Text("保存并继续")}},
            dismissButton={
                TextButton({pending=null},enabled=!saving) {Text("继续调整")}
                TextButton({pending=null;draft.value=null;action()},enabled=!saving) {Text("放弃修改")}
            })
    }
    // Gesture handlers and lazy items must observe the latest selection and draft.
    val select:(Photo)->Unit = { item ->
        if(item!=p && item!=base) navigate {
            if(base==null) view=Viewport()
            lib.select(item)
        }
    }
    val move:(Int)->Unit = { step ->
        var pos=index+step
        if(sequence.getOrNull(pos)==base) pos+=step
        sequence.getOrNull(pos)?.let(select)
    }
    fun back() {
        when {
            detail -> detail=false
            hidden -> hidden=false
            beforeAfter -> beforeAfter=false
            base!=null -> lib.compare(null,p!!)
            p!=null -> navigate {view=Viewport();lib.select(null)}
            else -> clear()
        }
    }
    BackHandler(p!=null || selected.isNotEmpty()) {back()}
    BoxWithConstraints(Modifier.fillMaxSize().background(Color(0xff111111))) {
        val phone=!tablet
        val landscapePhone=phone && maxWidth>=540.dp && maxWidth>maxHeight
        val portrait=if(phone) !landscapePhone else maxHeight>maxWidth*1.13f
        val spacious=tablet && maxWidth>=980.dp && !portrait
        val tiny=maxWidth<760.dp
        var left by key(tablet,spacious,p==null) { rememberSaveable {mutableStateOf(spacious || p==null)} }
        var right by key(tablet,spacious,p==null) { rememberSaveable {mutableStateOf(spacious || p!=null)} }
        val showLeft=tablet && left && !hidden && !detail
        val showRight=!hidden && !detail && if(phone)
            p!=null && base==null && phoneTools && !beforeAfter && (landscapePhone || maxHeight>=330.dp)
        else right && (!showLeft || spacious)
        val leftWidth=(maxWidth*.176f).coerceIn(164.dp,260.dp)
        val rightWidth=if(phone) (maxWidth*.39f).coerceIn(244.dp,352.dp) else (maxWidth*.25f).coerceIn(248.dp,360.dp)
        val showStrip=strip && (tablet || maxHeight>=if(landscapePhone) 310.dp else 480.dp)
        val filmHeight=when {
            landscapePhone -> 58.dp
            phone -> if(maxHeight>=730.dp) 74.dp else 60.dp
            maxHeight<540.dp -> 62.dp
            maxHeight<690.dp -> 84.dp
            else -> 100.dp
        }
        val change:(Recipe)->Unit = { recipe ->
            if(!saving) {
                original=false
                draft.value=if(recipe==mark.recipe) null else recipe.encode()
            }
        }
        val inspector:@Composable (Boolean)->Unit = { horizontal ->
            if(phone && p!=null) PhoneInspector(p,mark,image,edit,phoneGroup,{phoneGroup=it},change)
            else Inspector(focus,mark,image,edit,p!=null && base==null,
                {focus?.let {lib.compare(null,it)}},change,clipboard,{clipboard=edit},horizontal)
        }
        val navigation:@Composable ()->Unit = {
            Navigator(a,image,folder,{sources=false;navigate {filterFolder(it)}},
                {sources=false;navigate(open)},recent?.let {{sources=false;navigate(it)}},
                {sources=false;navigate {lib.open(null)}},
                {sources=false;navigate {a.tree?.let {lib.open(Uri.parse(it))}}},{sources=false;help()})
        }
        if(sources) AlertDialog(shape=menuShape,onDismissRequest={sources=false},text={ navigation() },
            confirmButton={TextButton({sources=false}) {Text("关闭")}})
        val toGallery:()->Unit = {navigate {view=Viewport();lib.select(null)}}
        val toSingle:()->Unit = {focus?.let {lib.compare(null,it)}}
        val compare:()->Unit = {
            if(focus!=null && base==null && sequence.size>1) navigate {
                quad=false
                lib.compare(focus,sequence.getOrNull(index+1) ?: sequence.first())
            }
        }
        val deliver:()->Unit = {
            navigate {export(if(p!=null) listOf(p) else if(selected.isEmpty()) sequence else sequence.filter {it.key in selected})}
        }
        val bottom=showRight && portrait && p!=null
        // Keep the controls still while the user drags a crop slider.
        val aspect=remember(p,image!=null) { image?.let {it.width.toFloat()/it.height} ?: 1.5f }
        val bottomHeight=if(phone) phonePanelHeight(maxWidth,maxHeight,if(showStrip) filmHeight else 0.dp,
            aspect) else (maxHeight*.30f).coerceIn(208.dp,370.dp)
        if(detail && p!=null) {
            Column {
                Row(Modifier.fillMaxWidth().background(deskBar),verticalAlignment=Alignment.CenterVertically) {
                    DeskButton("‹ 返回") {detail=false}
                    Text(p.name,Modifier.weight(1f),fontSize=13.sp,maxLines=1,overflow=TextOverflow.Ellipsis)
                    DeskButton("1:1",active=true) {detail=false}
                }
                Box(Modifier.fillMaxSize(),contentAlignment=Alignment.Center) {
                    val current=image
                    if(failure.isNotEmpty()) DeskButton("读取失败 · 重试") {retry++}
                    else if(ready && rendered==edit && current!=null) DetailCanvas(p,lib,edit,current)
                    else CircularProgressIndicator()
                }
            }
            return@BoxWithConstraints
        }
        Column(Modifier.fillMaxSize()) {
            if(phone && !hidden) {
                val menu=buildList {
                    if(p!=null && base==null) {
                        if(dirty) add(PhoneCommand("取消调整") {navigate {original=false}})
                        if(dirty || mark.edited) add(PhoneCommand(if(beforeAfter) "关闭前后对照" else "调整前后对照") {
                            original=false;beforeAfter=!beforeAfter
                        })
                        add(PhoneCommand("旋转") {change(edit.rotate())})
                        add(PhoneCommand("复制调整") {clipboard=edit})
                        add(PhoneCommand("粘贴调整",clipboard!=null) {clipboard?.let(change)})
                        add(PhoneCommand("重置全部参数") {change(Recipe())})
                    }
                    if(base!=null) add(PhoneCommand(if(original) "看调整" else "看原图") {original=!original})
                    add(PhoneCommand("撤销",undo>0 && !dirty && !saving) {lib.undo()})
                    add(PhoneCommand("重做",redo>0 && !dirty && !saving) {lib.redo()})
                    if(p!=null) {
                        add(PhoneCommand(if(strip) "隐藏胶片条" else "显示胶片条") {strip=!strip})
                        add(PhoneCommand("适窗") {view=Viewport()})
                        add(PhoneCommand("上一张") {move(-1)})
                        add(PhoneCommand("下一张") {move(1)})
                    }
                    add(PhoneCommand("目录与离线原片") {sources=true})
                    add(PhoneCommand("使用说明") {help()})
                }
                PhoneHeader(p,index,sequence.size,selected.size,landscapePhone && this@BoxWithConstraints.maxWidth>=706.dp,
                    dirty,canSave,{save()},open,deliver,menu) {
                    DeskTab("图库",active=p==null,click=toGallery)
                    DeskTab("单图",active=p!=null && base==null,enabled=focus!=null,click=toSingle)
                    DeskTab("对比",active=base!=null,enabled=sequence.size>=2,click=compare)
                    Spacer(Modifier.padding(horizontal=3.dp).width(1.dp).height(20.dp).background(rule))
                    if(p==null) {
                        DeskButton("目录") {sources=true}
                        if(recent!=null) DeskButton("最近",click=recent)
                        DeskButton("离线") {lib.open(null)}
                    } else if(base!=null) {
                        DeskButton(if(quad) "双图" else "四图",enabled=sequence.size>=4) {quad=!quad}
                        DeskButton("联动",active=linked) {linked=!linked}
                        DeskButton("替换") {lib.compare(p,base)}
                    } else {
                        DeskButton("1:1") {original=false;detail=true}
                        DeskButton("原图",active=original) {beforeAfter=false;original=!original}
                        DeskButton(if(beforeAfter) "前后" else "调整",active=beforeAfter || showRight) {
                            if(beforeAfter) beforeAfter=false else phoneTools=!phoneTools
                        }
                    }
                }
                HorizontalDivider(color=rule)
            } else if(!hidden) {
                if(!tiny || portrait) Row(Modifier.fillMaxWidth().heightIn(min=32.dp).background(deskDark)
                    .padding(horizontal=10.dp),verticalAlignment=Alignment.CenterVertically) {
                    Image(painterResource(R.drawable.nefkon_mark),null,Modifier.size(22.dp))
                    Text("  NefKon",Modifier.weight(1f),fontSize=16.sp,fontWeight=FontWeight.Medium)
                    Text(focus?.name ?: "图库",fontSize=13.sp,maxLines=1,color=muted,
                        modifier=Modifier.widthIn(max=this@BoxWithConstraints.maxWidth*.45f),overflow=TextOverflow.Ellipsis)
                    Box(Modifier.weight(1f),contentAlignment=Alignment.CenterEnd) {
                        Text(if(dirty) "未保存" else if(p==null) "${sequence.size} 张" else if(mark.edited) "已调整" else if(p.raw) "内嵌预览" else "JPEG",
                            color=if(dirty) deskOrange else muted,fontSize=12.sp)
                    }
                }
                Row(Modifier.fillMaxWidth().background(deskBar),verticalAlignment=Alignment.CenterVertically) {
                    Row(Modifier.weight(1f).horizontalScroll(rememberScrollState())) {
                        DeskButton("导航",icon=StudioIcon.LeftPanel,active=showLeft) {left=!showLeft;if(left && !spacious) right=false}
                        DeskButton("打开",icon=StudioIcon.Open,showLabel=!tiny) {navigate(open)}
                        DeskButton("撤销",icon=StudioIcon.Undo,enabled=undo>0 && !dirty && !saving) {
                            lib.undo()
                        }
                        if(redo>0) DeskButton("重做",icon=StudioIcon.Redo,enabled=!dirty && !saving) {lib.redo()}
                    }
                    val tab=Modifier.width(if(tiny) 60.dp else 78.dp)
                    DeskTab("图库",tab,active=p==null,click=toGallery)
                    DeskTab("单图",tab,active=p!=null && base==null,enabled=focus!=null,click=toSingle)
                    DeskTab("对比",tab,active=base!=null,enabled=sequence.size>=2,click=compare)
                    Row(Modifier.weight(1f),horizontalArrangement=Arrangement.End) {
                        if(dirty) DeskButton("保存",icon=StudioIcon.Save,showLabel=!tiny,active=true,enabled=canSave) {save()}
                        DeskButton(if(p==null && selected.isNotEmpty()) "批量" else "导出",icon=StudioIcon.Export,
                            showLabel=!tiny || selected.isNotEmpty(),enabled=focus!=null,click=deliver)
                        DeskButton("面板",icon=StudioIcon.RightPanel,active=showRight) {right=!showRight;if(right && !spacious) left=false}
                    }
                }
                HorizontalDivider(color=rule)
            }
            Row(Modifier.fillMaxWidth().weight(1f)) {
                if(showLeft) {
                    Box(Modifier.width(leftWidth)) {navigation()}
                    VerticalDivider(color=rule)
                }
                Column(Modifier.weight(1f).fillMaxHeight()) {
                    if(p==null) gallery(focus)
                    else {
                        if(tablet && !hidden) Row(Modifier.fillMaxWidth().background(deskBar)
                            .horizontalScroll(rememberScrollState()),verticalAlignment=Alignment.CenterVertically,
                            horizontalArrangement=Arrangement.SpaceBetween) {
                            Row(verticalAlignment=Alignment.CenterVertically) {
                                DeskButton("胶片",icon=StudioIcon.Film,active=strip) {strip=!strip}
                                DeskButton("全屏",icon=StudioIcon.Fullscreen) {hidden=true}
                                if(base!=null) {
                                    DeskButton(if(quad) "双图" else "四图",enabled=sequence.size>=4) {quad=!quad}
                                    DeskButton("替换基准") {lib.compare(p,base)}
                                    DeskButton("联动",active=linked) {linked=!linked}
                                    DeskButton(if(original) "看调整" else "看原图",active=original) {original=!original}
                                } else {
                                    DeskButton(if(original) "看调整" else "看原图",active=original) {original=!original}
                                    if(dirty || mark.edited) DeskButton("前后",active=beforeAfter) {
                                        original=false
                                        beforeAfter=!beforeAfter
                                    }
                                    if(dirty) DeskButton("取消") {navigate {original=false}}
                                }
                            }
                            Row(verticalAlignment=Alignment.CenterVertically) {
                                DeskButton("适窗") {view=Viewport()}
                                if(base==null) DeskButton("1:1") {original=false;detail=true}
                                Text("%.0f%%".format(view.zoom*100),fontSize=12.sp,color=muted)
                                DeskButton("缩小",icon=StudioIcon.Minus,enabled=view.zoom>1f) {
                                    view=Viewport((view.zoom/1.25f).coerceAtLeast(1f))
                                }
                                DeskButton("放大",icon=StudioIcon.Plus,enabled=view.zoom<8f) {
                                    view=Viewport((view.zoom*1.25f).coerceAtMost(8f))
                                }
                            }
                        }
                        Box(Modifier.weight(1f).fillMaxWidth(),contentAlignment=Alignment.Center) {
                            if(base!=null) CompareCanvas(a,lib,sequence,p,base,quad && sequence.size>=4,
                                linked,view,{view=it},move,{hidden=!hidden},select,original,portrait,phone)
                            else {
                                val current=image
                                if(current!=null && beforeAfter && !original && (dirty || mark.edited)) {
                                    val pair:@Composable (Modifier)->Unit = { mod ->
                                        CanvasPhoto(mod,lib,p,view,{view=it},{},{hidden=!hidden},"调整前",Recipe())
                                        CanvasPhoto(mod,lib,p,view,{view=it},move,{hidden=!hidden},"调整后",null,current)
                                    }
                                    if(portrait) Column {pair(Modifier.weight(1f).fillMaxWidth())}
                                    else Row {pair(Modifier.weight(1f))}
                                } else if(current!=null) CanvasPhoto(Modifier.fillMaxSize().padding(if(hidden) 0.dp else 6.dp),
                                    lib,p,view,{view=it},move,{hidden=!hidden},"",null,
                                    if(view.zoom>1.2f && proof==null && ready) null else current)
                                if(failure.isNotEmpty()) Column(Modifier.background(deskPanel).padding(12.dp)) {
                                    Text(failure,fontSize=14.sp)
                                    DeskButton("重试") {retry++}
                                } else if(!ready) {
                                    if(image==null) CircularProgressIndicator()
                                    else LinearProgressIndicator(Modifier.fillMaxWidth().align(Alignment.BottomCenter))
                                }
                            }
                        }
                        if(!hidden) {
                            if(showStrip) Filmstrip(lib,sequence,p,base,filmHeight,select)
                            RatingBar(p,mark,lib,index,sequence.size,move,phone)
                        }
                    }
                }
                if(showRight && !bottom) {
                    VerticalDivider(color=rule)
                    Box(Modifier.width(rightWidth)) {inspector(false)}
                }
            }
            if(bottom) {
                HorizontalDivider(color=rule)
                Box(Modifier.height(bottomHeight)) {inspector(true)}
            }
        }
    }
}
