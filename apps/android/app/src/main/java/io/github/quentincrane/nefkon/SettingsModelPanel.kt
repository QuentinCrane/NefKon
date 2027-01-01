package io.github.quentincrane.nefkon

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.*

/** Uses the exact same atomic importer and model loader as the Masking tool.
 * No second model directory, background download, or implicit model replacement. */
@Composable
internal fun SettingsModelPanel() {
    val context=LocalContext.current
    val scope=rememberCoroutineScope()
    var available by remember{mutableStateOf(SmartMaskModels.available(context))}
    var action by remember{mutableStateOf<Job?>(null)}
    var busy by remember{mutableStateOf(false)}
    var status by remember{mutableStateOf("")}
    fun launch(message:String,operation:suspend ()->Unit) {
        if(busy)return
        status=message;busy=true
        action=scope.launch {
            try{operation()}
            catch(e:CancellationException){status="已取消";throw e}
            catch(e:Exception){status=e.message ?: "操作未完成"}
            finally{available=SmartMaskModels.available(context);busy=false;action=null}
        }
    }
    val choose=rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()){uri->
        if(uri!=null)launch("校验并导入模型…"){
            SmartMaskModels.install(context,uri)
            status="模型已导入"
        }
    }
    Column(Modifier.fillMaxWidth(),verticalArrangement=Arrangement.spacedBy(10.dp)){
        Text("智能蒙版",fontSize=15.sp,color=deskOrange)
        Row(Modifier.fillMaxWidth().clip(controlShape).background(deskDark).padding(12.dp),
            verticalAlignment=Alignment.CenterVertically){
            StudioGlyph(StudioIcon.Mask,deskOrange);Spacer(Modifier.width(10.dp))
            Column(Modifier.weight(1f)){
                Text("DETR Panoptic",fontSize=14.sp,color=Color.White)
                Text("人物、天空、风景及对象识别",fontSize=12.sp,color=muted)
                Text(if(available)"已导入 · 约 172 MB" else "未导入 · 约 172 MB",fontSize=12.sp,
                    color=if(available)deskOrange else muted)
            }
        }
        Text("本地 ONNX 推理，照片不需要上传。",fontSize=12.sp,color=muted)
        if(busy)Row(Modifier.fillMaxWidth(),verticalAlignment=Alignment.CenterVertically){
            CircularProgressIndicator(Modifier.size(20.dp),strokeWidth=2.dp)
            Text(status,Modifier.weight(1f).padding(horizontal=8.dp),fontSize=12.sp,color=muted)
            DeskButton("取消"){action?.cancel()}
        } else {
            DeskButton(if(available)"更换模型" else "选择 ONNX 模型",icon=StudioIcon.Open,showLabel=true){
                choose.launch(arrayOf("application/octet-stream","*/*"))
            }
            DeskButton("释放模型内存",icon=StudioIcon.Reset,showLabel=true,enabled=available){
                launch("释放中…"){SmartMaskInference.release();status="已释放模型内存，文件保留"}
            }
            if(status.isNotBlank())Text(status,fontSize=12.sp,color=deskOrange)
        }
    }
}
