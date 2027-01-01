package io.github.quentincrane.nefkon

import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.net.toUri
import kotlinx.coroutines.ensureActive

private val exportFormats=listOf("JPEG","TIFF 16 位 (LZW)","TIFF 8 位 (LZW)","TIFF 16 位 (无压缩)","TIFF 8 位 (无压缩)")
private val exportSizes=listOf("原尺寸","长边 2048 px","长边 2000 px","短边 2000 px","长边 4096 px")
private val exportNaming=listOf("原名 + _export","原名 + _NK_任务号","原名")

@Composable
internal fun AdvancedExportDialog(
    lib:Library,list:List<Photo>,busy:Progress,onExportGallery:(ExportOptions)->Unit,onExportFolder:(ExportOptions)->Unit,
    onCopyOffline:()->Unit,onExportBundle:()->Unit,onExportSidecars:()->Unit,onImportBundle:()->Unit,onDismiss:()->Unit
) {
    val defaultSpace by lib.defaultExportColorSpace.collectAsState()
    ExportDialogContent(defaultSpace,list,busy,{uri->lib.studio.validateIcc(OutputColorSpace.CustomIcc,uri)},
        onExportGallery,onExportFolder,onCopyOffline,onExportBundle,onExportSidecars,onImportBundle,onDismiss)
}

@Composable
internal fun ExportDialogContent(
    defaultSpace:OutputColorSpace,list:List<Photo>,busy:Progress,validateIcc:suspend (Uri)->IccValidation,
    onExportGallery:(ExportOptions)->Unit,onExportFolder:(ExportOptions)->Unit,onCopyOffline:()->Unit,onExportBundle:()->Unit,
    onExportSidecars:()->Unit,onImportBundle:()->Unit,onDismiss:()->Unit
) {
    var format by rememberSaveable{mutableIntStateOf(0)}
    var quality by rememberSaveable{mutableIntStateOf(95)}
    var sizeChoice by rememberSaveable{mutableIntStateOf(0)}
    var colorSpaceWire by rememberSaveable{mutableIntStateOf(defaultSpace.wire)}
    var embedIcc by rememberSaveable{mutableStateOf(true)}
    var customIccUri by rememberSaveable{mutableStateOf("")}
    var attempt by rememberSaveable{mutableIntStateOf(0)}
    var validation by remember{mutableStateOf<ExportIccResult?>(null)}
    var keepExif by rememberSaveable{mutableStateOf(true)}
    var embedXmp by rememberSaveable{mutableStateOf(true)}
    var naming by rememberSaveable{mutableIntStateOf(0)}
    var prefix by rememberSaveable{mutableStateOf("")}
    var suffix by rememberSaveable{mutableStateOf("")}
    var transfer by rememberSaveable{mutableStateOf(false)}
    var advanced by rememberSaveable{mutableStateOf(false)}
    val form=ExportForm(format,quality,sizeChoice,colorSpaceWire,embedIcc,
        ExportIccRequest(customIccUri,attempt),keepExif,embedXmp,naming,prefix,suffix)
    val request=form.custom
    val latestRequest by rememberUpdatedState(request)
    val context=LocalContext.current
    val iccPicker=rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()){uri:Uri?->
        if(uri!=null){
            // The existing queue revalidates this bound URI and digest on use.
            // Preserve only the user-selected read grant when the provider supports it.
            runCatching{context.contentResolver.takePersistableUriPermission(uri,Intent.FLAG_GRANT_READ_URI_PERMISSION)}
            customIccUri=uri.toString();attempt++;validation=null
            colorSpaceWire=OutputColorSpace.CustomIcc.wire;embedIcc=true
        }
    }
    LaunchedEffect(request,form.space){
        if(form.space==OutputColorSpace.CustomIcc && request.uri.isNotBlank() && validation?.matches(request)!=true) {
            val result=validateIcc(request.uri.toUri())
            kotlin.coroutines.coroutineContext.ensureActive()
            if(latestRequest==request)validation=ExportIccResult(request,result)
        }
    }
    val matched=validation?.takeIf{it.matches(request)}?.validation
    val ready=form.ready(validation) && !busy.busy && list.isNotEmpty()
    val basic:@Composable ()->Unit={
        ExportGroup("成片",StudioIcon.Export) {
            Text("文件格式",fontSize=12.sp,color=muted)
            DeskMenu(exportFormats[format],exportFormats,format,field=true){format=it}
            if(format==0)FloatParam("JPEG 质量",quality.toFloat(),60f..100f,1f,0,"",resetValue=95f){quality=it.toInt().coerceIn(60,100)}
            Text("输出尺寸",fontSize=12.sp,color=muted)
            DeskMenu(exportSizes[sizeChoice],exportSizes,sizeChoice,field=true){sizeChoice=it}
        }
        ExportGroup("颜色",StudioIcon.Color) {
            DeskMenu(form.space.shortTitle,OutputColorSpace.entries.map{it.shortTitle},form.space.ordinal,field=true){i->
                val space=OutputColorSpace.entries[i];colorSpaceWire=space.wire
                if(space!=OutputColorSpace.Srgb)embedIcc=true
                if(space==OutputColorSpace.CustomIcc && customIccUri.isBlank())iccPicker.launch(arrayOf("*/*"))
            }
            Text(form.space.summary,fontSize=11.sp,color=muted)
            if(form.space==OutputColorSpace.CustomIcc) {
                DeskButton("选择 ICC/ICM 文件…",Modifier.fillMaxWidth(),active=!form.ready(validation)){iccPicker.launch(arrayOf("*/*"))}
                when {
                    request.uri.isBlank()->Text("尚未选择文件",fontSize=12.sp,color=muted)
                    matched==null->{LinearProgressIndicator(Modifier.fillMaxWidth());Text("正在校验 ICC",fontSize=12.sp,color=muted)}
                    form.ready(validation)->Text("ICC 已校验 · ${matched.sha256.take(10)}",fontSize=12.sp,color=deskOrange)
                    else->Column{
                        Text(matched.error.ifBlank{"ICC 校验未通过"},fontSize=12.sp,color=MaterialTheme.colorScheme.error)
                        DeskButton("重新校验"){attempt++;validation=null}
                    }
                }
            }
        }
    }
    val more:@Composable ()->Unit={
        ExportGroup("文件名",StudioIcon.Settings) {
            DeskMenu(exportNaming[naming],exportNaming,naming,field=true){naming=it}
            OutlinedTextField(prefix,{prefix=it},Modifier.fillMaxWidth(),shape=controlShape,singleLine=true,label={Text("前缀")})
            OutlinedTextField(suffix,{suffix=it},Modifier.fillMaxWidth(),shape=controlShape,singleLine=true,label={Text("后缀")})
        }
        ExportGroup("元数据",StudioIcon.Info) {
            if(form.space==OutputColorSpace.Srgb)CheckRow("嵌入 sRGB ICC",embedIcc){embedIcc=it}
            else Text("导出时嵌入对应 ICC 配置",fontSize=12.sp,color=muted)
            CheckRow("保留拍摄 EXIF",keepExif){keepExif=it}
            if(keepExif)Text("不含定位和机身序列号",fontSize=11.sp,color=muted)
            CheckRow("嵌入已保存的 XMP / IPTC",embedXmp){embedXmp=it}
        }
    }
    val handoff:@Composable ()->Unit={
        ExportGroup("离线与跨端",StudioIcon.Export) {
            OutlinedButton(onClick=onCopyOffline,modifier=Modifier.fillMaxWidth(),shape=controlShape,enabled=!busy.busy && list.isNotEmpty()){
                Text("带走离线原片 · ${list.sumOf{it.bytes}/1048576} MB")
            }
            OutlinedButton(onClick=onExportBundle,modifier=Modifier.fillMaxWidth(),shape=controlShape,enabled=!busy.busy && busy.pending==0 && list.isNotEmpty()){Text("导出配方包 ZIP")}
            Text("包含版本、收藏和 XMP",fontSize=11.sp,color=muted)
            OutlinedButton(onClick=onExportSidecars,modifier=Modifier.fillMaxWidth(),shape=controlShape,enabled=!busy.busy && list.isNotEmpty()){Text("写入桌面侧车目录…")}
            Text("NefKon Edits / Versions / Metadata",fontSize=11.sp,color=muted)
            OutlinedButton(onClick=onImportBundle,modifier=Modifier.fillMaxWidth(),shape=controlShape,enabled=!busy.busy){Text("导入配方包 ZIP…")}
        }
    }
    Dialog(onDismissRequest=onDismiss,properties=DialogProperties(usePlatformDefaultWidth=false)) {
        BoxWithConstraints(Modifier.fillMaxSize().padding(8.dp),contentAlignment=Alignment.Center) {
            val plan=ExportViewport.plan(maxWidth.value.toInt(),maxHeight.value.toInt())
            Surface(Modifier.size(plan.width.dp,plan.height.dp),shape=menuShape,color=deskPanel,tonalElevation=0.dp){
                Column(Modifier.fillMaxSize()){
                    Row(Modifier.fillMaxWidth().heightIn(min=48.dp).padding(horizontal=12.dp),verticalAlignment=Alignment.CenterVertically){
                        StudioGlyph(StudioIcon.Export,deskOrange);Spacer(Modifier.width(8.dp))
                        Column(Modifier.weight(1f)){
                            Text("导出",fontSize=18.sp,fontWeight=FontWeight.Medium)
                            Text("${list.size} 张照片",fontSize=11.sp,color=muted)
                        }
                        TextButton(onClick=onDismiss){Text("关闭")}
                    }
                    HorizontalDivider(color=rule)
                    Row(Modifier.fillMaxWidth().padding(horizontal=8.dp)){
                        DeskTab("导出成片",Modifier.weight(1f),!transfer){transfer=false}
                        DeskTab("跨端交接",Modifier.weight(1f),transfer){transfer=true}
                    }
                    if(transfer) {
                        Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(12.dp),verticalArrangement=Arrangement.spacedBy(8.dp)){handoff()}
                    } else if(plan.split) {
                        Row(Modifier.weight(1f).fillMaxWidth().padding(horizontal=8.dp)){
                            Column(Modifier.weight(1f).fillMaxHeight().verticalScroll(rememberScrollState()).padding(5.dp),verticalArrangement=Arrangement.spacedBy(8.dp)){basic()}
                            Column(Modifier.weight(1f).fillMaxHeight().verticalScroll(rememberScrollState()).padding(5.dp),verticalArrangement=Arrangement.spacedBy(8.dp)){more()}
                        }
                    } else {
                        Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(12.dp),verticalArrangement=Arrangement.spacedBy(8.dp)){
                            basic()
                            DeskButton(if(advanced)"收起高级选项" else "高级选项",Modifier.fillMaxWidth(),active=advanced,icon=StudioIcon.Settings,showLabel=true){advanced=!advanced}
                            NefKonDisclosure(visible=advanced){Column(verticalArrangement=Arrangement.spacedBy(8.dp)){more()}}
                        }
                    }
                    HorizontalDivider(color=rule)
                    if(busy.busy) {
                        Text(busy.text.ifBlank{"正在处理…"},Modifier.padding(horizontal=12.dp,vertical=4.dp),fontSize=11.sp,color=muted,maxLines=1,overflow=TextOverflow.Ellipsis)
                    }
                    if(!transfer) {
                        Text("${exportFormats[format]} · ${exportSizes[sizeChoice]} · ${form.space.shortTitle}",
                            Modifier.padding(horizontal=12.dp,vertical=4.dp),fontSize=11.sp,color=muted,maxLines=1,overflow=TextOverflow.Ellipsis)
                        Row(Modifier.fillMaxWidth().padding(horizontal=10.dp,vertical=4.dp),horizontalArrangement=Arrangement.spacedBy(8.dp)){
                            OutlinedButton(onClick={form.options(validation)?.let(onExportFolder)},modifier=Modifier.weight(1f),shape=controlShape,enabled=ready){
                                Text(if(plan.narrow)"目录…" else "自选目录…",maxLines=1)
                            }
                            Button(onClick={form.options(validation)?.let(onExportGallery)},modifier=Modifier.weight(1f),shape=controlShape,enabled=ready){
                                Text("导出到相册",maxLines=1)
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ExportGroup(title:String,icon:StudioIcon,body:@Composable ()->Unit) {
    Surface(Modifier.fillMaxWidth(),shape=controlShape,color=deskDark){
        Column(Modifier.padding(10.dp),verticalArrangement=Arrangement.spacedBy(6.dp)){
            Row(verticalAlignment=Alignment.CenterVertically){StudioGlyph(icon,deskOrange);Spacer(Modifier.width(6.dp));Text(title,fontSize=14.sp,fontWeight=FontWeight.Medium)}
            body()
        }
    }
}
