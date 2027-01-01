package io.github.quentincrane.nefkon

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import kotlinx.coroutines.launch
import kotlinx.coroutines.CancellationException

/**
 * Batch Export & Offline Copy Queue Manager (Phase 3 Task 9).
 * Supports inspecting 100+ queued/failed tasks, retrying failed items,
 * removing individual entries, pausing/resuming, and clearing the queue safely.
 */
@Composable
internal fun QueueDialog(
    lib: Library,
    onDismiss: () -> Unit
) {
    val progress by lib.progress.collectAsState()
    val continueOnError by lib.continueBatchOnError.collectAsState()
    val scope = rememberCoroutineScope()
    var tasks by remember { mutableStateOf<List<Work>>(emptyList()) }

    LaunchedEffect(progress.pending, progress.busy, progress.text) {
        tasks = lib.loadQueueSnapshot()
    }

    val failedCount = remember(tasks) { tasks.count { it.error.isNotEmpty() || it.xmpSnapshotError!=null } }

    AlertDialog(
        shape = menuShape,
        onDismissRequest = onDismiss,
        title = { Text("任务队列 · ${tasks.size} 项") },
        text = {
            Column(Modifier.fillMaxWidth().heightIn(max = 440.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (progress.text.isNotEmpty()) {
                    Row(
                        Modifier.fillMaxWidth().clip(controlShape).background(deskDark).padding(8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        if (progress.busy) {
                            CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                            Spacer(Modifier.width(8.dp))
                        }
                        Text(progress.text, Modifier.weight(1f), fontSize = 12.sp, color = Color.White)
                    }
                }
                CheckRow("单张失败时继续处理其余任务", continueOnError) {
                    lib.setContinueBatchOnError(it)
                }
                Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    if (progress.busy) {
                        DeskButton("暂停队列", active = true) { lib.pause() }
                    } else if (tasks.isNotEmpty()) {
                        DeskButton(if (failedCount > 0) "继续 / 重试失败" else "继续处理", active = true) {
                            lib.enqueue()
                        }
                    }
                    if (!progress.busy && tasks.isNotEmpty()) {
                        DeskButton("清空队列") {
                            scope.launch {
                                lib.clearQueue()
                                tasks = emptyList()
                            }
                        }
                    }
                }
                HorizontalDivider(color = rule)
                if (tasks.isEmpty()) {
                    Text("当前没有排队或失败的导出任务。", fontSize = 12.sp, color = muted)
                } else {
                    Column(Modifier.weight(1f, fill = false).verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        tasks.take(120).forEachIndexed { idx, task ->
                            val taskError=task.error.ifBlank{task.xmpSnapshotError.orEmpty()}
                            val kindLabel = when {
                                task.kind == "copy" -> "离线原片"
                                task.kind.startsWith("folder:") -> "导出目录 · ${task.options.outputColorSpace.shortTitle}"
                                else -> "导出相册 · ${task.options.outputColorSpace.shortTitle}"
                            }
                            Row(
                                Modifier.fillMaxWidth().clip(controlShape)
                                    .background(if (taskError.isNotEmpty()) Color(0xff3a2220) else deskDark)
                                    .padding(horizontal = 8.dp, vertical = 6.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Column(Modifier.weight(1f)) {
                                    Text("${idx + 1}. ${task.photo.name}", fontSize = 12.sp, color = Color.White, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    Text(kindLabel, fontSize = 11.sp, color = muted, maxLines = 1)
                                    if (taskError.isNotEmpty()) {
                                        Text("失败：$taskError", fontSize = 11.sp, color = deskOrange, maxLines = 2)
                                    }
                                }
                                if (!progress.busy) {
                                    DeskButton("移除") {
                                        scope.launch {
                                            lib.removeQueuedTask(task.id)
                                            tasks = lib.loadQueueSnapshot()
                                        }
                                    }
                                }
                            }
                        }
                        if (tasks.size > 120) {
                            Text("其余 ${tasks.size - 120} 项排队中…", fontSize = 11.sp, color = muted)
                        }
                    }
                }
            }
        },
        confirmButton = { TextButton(onDismiss) { Text("关闭") } }
    )
}

/**
 * Presets Manager Panel & Dialog: Built-in scene starters + user custom presets
 * with selective module recording and one-tap single or batch apply.
 */
/** The inactive library is not composed/loaded: mobile style controls
 * which page opens first, while both share the same saved recipes. */
@Composable
internal fun LooksAndVersionsPanel(p:Photo,lib:Library,edit:Recipe,preferPresets:Boolean,
    change:(Recipe)->Unit,onBatchApplyPreset:((AdjustmentPreset)->Unit)?,onCompareRecipe:((Recipe)->Unit)?) {
    LooksTabs(preferPresets,
        presetsContent={PresetsPanel(p,lib,edit,change,onBatchApplyPreset,onCompareRecipe)},
        versionsContent={VersionsPanel(p,lib,edit,change,onCompareRecipe)})
}

@Composable
internal fun LooksTabs(preferPresets:Boolean,presetsContent:@Composable ()->Unit,versionsContent:@Composable ()->Unit) {
    var presets by rememberSaveable(preferPresets){mutableStateOf(preferPresets)}
    Row(Modifier.fillMaxWidth()){
        DeskTab("预设",Modifier.weight(1f),presets){presets=true}
        DeskTab("版本",Modifier.weight(1f),!presets){presets=false}
    }
    if(presets)presetsContent() else versionsContent()
}

@Composable
internal fun PresetsPanel(
    p: Photo,lib: Library,edit: Recipe,change: (Recipe) -> Unit,
    onBatchApplyPreset: ((AdjustmentPreset) -> Unit)? = null,
    onCompareRecipe:((Recipe)->Unit)?=null
) {
    val scope=rememberCoroutineScope()
    var customPresets by remember {mutableStateOf<List<AdjustmentPreset>>(emptyList())}
    var newName by remember(p.key){mutableStateOf("")}
    var newCategory by remember(p.key){mutableStateOf("自定义")}
    var fields by remember(p.key){mutableStateOf(PasteFields.tone())}
    var showCreate by remember(p.key){mutableStateOf(false)}
    var status by remember(p.key){mutableStateOf("")}
    var pendingReplace by remember(p.key){mutableStateOf<PresetSaveIntent?>(null)}
    var pendingDelete by remember{mutableStateOf<AdjustmentPreset?>(null)}
    var writing by remember{mutableStateOf(false)}
    var query by rememberSaveable{mutableStateOf("")}
    var origin by rememberSaveable{mutableStateOf(PresetOrigin.All.name)}
    val selectedOrigin=PresetOrigin.valueOf(origin)
    var category by rememberSaveable{mutableStateOf("")}
    var visibleLimit by rememberSaveable(query,origin,category){mutableIntStateOf(PresetCatalogPolicy.PAGE_SIZE)}
    var lastApplied by remember(p.key){mutableStateOf<Pair<AdjustmentPreset,Recipe>?>(null)}
    val all=remember(customPresets){BuiltinPresets.all+customPresets}
    val categories=remember(all,selectedOrigin){PresetCatalogPolicy.categories(all,selectedOrigin)}
    val activeCategory=category.takeIf{it in categories}.orEmpty()
    val visible=remember(all,selectedOrigin,activeCategory,query){PresetCatalogPolicy.matching(all,selectedOrigin,activeCategory,query)}

    LaunchedEffect(Unit){customPresets=lib.loadPresets()}

    fun save(request:PresetSaveIntent,replace:Boolean) {
        if(writing)return
        writing=true
        scope.launch {
            try {
                val res=lib.savePreset(request.name,request.category,request.recipe,request.fields,replace,request.sourceRaw)
                customPresets=lib.loadPresets()
                if(res.isSuccess){
                    newName="";showCreate=false;query="";origin=PresetOrigin.Custom.name;category=""
                    status=if(replace)"已替换「${request.name}」" else "已保存「${request.name}」"
                }else status=res.exceptionOrNull()?.message?:"保存失败"
            }finally{writing=false}
        }
    }

    Column(Modifier.fillMaxWidth().padding(vertical=4.dp),verticalArrangement=Arrangement.spacedBy(6.dp)) {
        Row(Modifier.fillMaxWidth(),verticalAlignment=Alignment.CenterVertically){
            Text("预设",Modifier.weight(1f),fontSize=14.sp,color=Color.White)
            DeskButton(if(showCreate)"收起新建" else "存为预设",active=showCreate,enabled=!writing,icon=StudioIcon.Plus,showLabel=true){showCreate=!showCreate}
        }
        NefKonDisclosure(visible=showCreate){
            Column(Modifier.fillMaxWidth().clip(controlShape).background(deskDark).padding(8.dp),
                verticalArrangement=Arrangement.spacedBy(4.dp)){
                OutlinedTextField(newName,{newName=it},Modifier.fillMaxWidth(),shape=controlShape,singleLine=true,label={Text("预设名称")})
                OutlinedTextField(newCategory,{newCategory=it},Modifier.fillMaxWidth(),shape=controlShape,singleLine=true,label={Text("分类")})
                Text("保存模块",fontSize=12.sp,color=muted)
                Row(Modifier.horizontalScroll(rememberScrollState())){
                    DeskButton("调色",active=fields==PasteFields.tone()){fields=PasteFields.tone()}
                    DeskButton("全部",active=fields==PasteFields.all()){fields=PasteFields.all()}
                }
                CheckRow("曝光",fields.exposure){fields=fields.copy(exposure=it)}
                CheckRow("白平衡",fields.whiteBalance){fields=fields.copy(whiteBalance=it)}
                CheckRow("曲线与色阶",fields.curves){fields=fields.copy(curves=it)}
                CheckRow("色彩与肤色",fields.color){fields=fields.copy(color=it)}
                CheckRow("风格、黑白、明暗与降噪",fields.style){fields=fields.copy(style=it)}
                CheckRow("几何与裁剪",fields.geometry){fields=fields.copy(geometry=it)}
                CheckRow("局部编辑",fields.local){fields=fields.copy(local=it)}
                DeskButton("保存预设",active=newName.isNotBlank()&&fields.any(),enabled=!writing&&newName.isNotBlank()&&fields.any()){
                    val request=PresetSaveIntent(newName.trim(),newCategory.trim().ifEmpty{"自定义"},edit,fields,p.raw)
                    if(PresetCatalogPolicy.duplicateName(customPresets,request.name))pendingReplace=request
                    else save(request,false)
                }
            }
        }
        if(status.isNotBlank())Text(status,fontSize=11.sp,color=deskOrange)
        OutlinedTextField(query,{query=it},Modifier.fillMaxWidth(),shape=controlShape,singleLine=true,
            leadingIcon={StudioGlyph(StudioIcon.Search,muted)},label={Text("搜索预设")})
        Row(Modifier.fillMaxWidth()){
            PresetOrigin.entries.forEach{item->DeskTab(item.title,Modifier.weight(1f),selectedOrigin==item){origin=item.name;category=""}}
        }
        if(categories.isNotEmpty()){
            val labels=listOf("全部分类")+categories
            DeskMenu(activeCategory.ifBlank{"全部分类"},labels,(categories.indexOf(activeCategory)+1).coerceAtLeast(0),field=true){i->
                category=if(i==0)"" else categories[i-1]
            }
        }
        Text("${visible.size} 项",fontSize=11.sp,color=muted)
        visible.take(visibleLimit).forEach{preset->
            key(preset.builtin,preset.name){
                PresetRow(preset,selected=lastApplied?.first==preset && lastApplied?.second==edit,
                    onApply={
                        val next=preset.applyTo(edit,p.raw)
                        change(next);lastApplied=preset to next;status="已套用「${preset.name}」"
                    },
                    onPreview=onCompareRecipe?.let{cb->{cb(preset.applyTo(edit,p.raw));status="对照「${preset.name}」"}},
                    onBatch=onBatchApplyPreset?.let{cb->{cb(preset)}},
                    onDelete=if(!preset.builtin){{pendingDelete=preset}}else null)
            }
        }
        if(visible.isEmpty())Text("没有匹配预设",fontSize=12.sp,color=muted)
        if(visible.size>visibleLimit)DeskButton("显示更多 (${visible.size-visibleLimit})",Modifier.fillMaxWidth()){visibleLimit+=PresetCatalogPolicy.PAGE_SIZE}
    }
    pendingReplace?.let{request->
        AlertDialog(onDismissRequest={pendingReplace=null},shape=menuShape,title={Text("替换同名预设？")},
            text={Text("「${request.name}」已存在。")},confirmButton={TextButton(onClick={pendingReplace=null;save(request,true)}){Text("替换")}},
            dismissButton={TextButton(onClick={pendingReplace=null}){Text("取消")}})
    }
    pendingDelete?.let{preset->
        AlertDialog(onDismissRequest={pendingDelete=null},shape=menuShape,title={Text("删除预设？")},text={Text(preset.name)},
            confirmButton={TextButton(onClick={
                pendingDelete=null
                scope.launch{
                    try{lib.deletePreset(preset.name);customPresets=lib.loadPresets();status="已删除「${preset.name}」"}
                    catch(e:CancellationException){throw e}
                    catch(_:Exception){status="删除失败"}
                }
            }){Text("删除")}},dismissButton={TextButton(onClick={pendingDelete=null}){Text("取消")}})
    }
}

@Composable
private fun PresetRow(preset:AdjustmentPreset,selected:Boolean,onApply:()->Unit,
    onPreview:(()->Unit)?,onBatch:(()->Unit)?,onDelete:(()->Unit)?) {
    val icon=when(preset.category){
        "人像"->StudioIcon.Portrait;"夜景"->StudioIcon.Light;"风光"->StudioIcon.Optics
        "胶片"->StudioIcon.Film;"单色"->StudioIcon.Monochrome;else->StudioIcon.Presets
    }
    Column(Modifier.fillMaxWidth().clip(controlShape).background(if(selected)studioSelected else deskDark).padding(8.dp),
        verticalArrangement=Arrangement.spacedBy(4.dp)){
        Row(Modifier.fillMaxWidth(),verticalAlignment=Alignment.CenterVertically){
            StudioGlyph(icon,deskOrange);Spacer(Modifier.width(8.dp))
            Column(Modifier.weight(1f)){
                Text(preset.name,fontSize=13.sp,color=Color.White,maxLines=2,overflow=TextOverflow.Ellipsis)
                Text(preset.category,fontSize=11.sp,color=muted,maxLines=1,overflow=TextOverflow.Ellipsis)
            }
            DeskButton(if(selected)"已套用" else "套用",active=selected,click=onApply)
        }
        if(onPreview!=null||onBatch!=null||onDelete!=null)Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())){
            onPreview?.let{DeskButton("对照",click=it)}
            onBatch?.let{DeskButton("批量",click=it)}
            onDelete?.let{DeskButton("删除",click=it)}
        }
    }
}
