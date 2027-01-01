package io.github.quentincrane.nefkon

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties

/** Pure window-size policy. Compact short windows have separate image/control
 * tabs rather than requiring a scroll gesture on a painting surface. */
internal data class ManualMaskViewport(val width:Int,val height:Int,val side:Boolean,val sticky:Boolean,val previewHeight:Int,val controlWidth:Int) {
    companion object {
        fun plan(w:Int,h:Int):ManualMaskViewport {
            val width=w.coerceIn(0,780);val height=h.coerceIn(0,670)
            return ManualMaskViewport(width,height,width>=520 && height>=220,height>=335,
                (height*.44f).toInt().coerceIn(122,300),(width*.45f).toInt().coerceIn(232,330))
        }
    }
}

/** Full-size preview remains outside the control scroller on ordinary portrait
 * and landscape/tablet windows. Extremely short windows provide separate image and control tabs. */
@Composable
internal fun ManualMaskEditorLayout(title:String,preview:(@Composable ()->Unit)?,canApply:Boolean,
    onApply:()->Unit,onDismiss:()->Unit,icon:StudioIcon=StudioIcon.Mask,largePreview:Boolean=false,controls:@Composable ()->Unit) {
    Dialog(onDismissRequest=onDismiss,properties=DialogProperties(usePlatformDefaultWidth=false)) {
        BoxWithConstraints(Modifier.fillMaxSize().padding(8.dp),contentAlignment=Alignment.Center) {
            val plan=ManualMaskViewport.plan(maxWidth.value.toInt(),maxHeight.value.toInt())
            val scroll=rememberScrollState()
            var showImage by remember{mutableStateOf(true)}
            Surface(Modifier.size(plan.width.dp,plan.height.dp),shape=menuShape,color=deskPanel,tonalElevation=0.dp) {
                Column(Modifier.fillMaxSize()) {
                    Row(Modifier.fillMaxWidth().heightIn(min=48.dp).padding(horizontal=12.dp),verticalAlignment=Alignment.CenterVertically){
                        StudioGlyph(icon,deskOrange);Spacer(Modifier.width(8.dp));Text(title,fontSize=18.sp)
                    }
                    HorizontalDivider(color=rule)
                    if(plan.side && preview!=null){
                        Row(Modifier.weight(1f).fillMaxWidth()){
                            Box(Modifier.weight(1f).fillMaxHeight().background(deskDark).padding(8.dp),contentAlignment=Alignment.Center){preview()}
                            VerticalDivider(color=rule)
                            Column(Modifier.width(plan.controlWidth.dp).fillMaxHeight().verticalScroll(scroll).padding(10.dp),verticalArrangement=Arrangement.spacedBy(8.dp)){controls()}
                        }
                    }else if(!plan.sticky && preview!=null){
                        Row(Modifier.fillMaxWidth().padding(horizontal=6.dp),horizontalArrangement=Arrangement.spacedBy(6.dp)){
                            DeskTab("画面",active=showImage){showImage=true}
                            DeskTab("参数",active=!showImage){showImage=false}
                        }
                        if(showImage)Box(Modifier.weight(1f).fillMaxWidth().background(deskDark).padding(4.dp),contentAlignment=Alignment.Center){preview()}
                        else Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(scroll).padding(10.dp),verticalArrangement=Arrangement.spacedBy(8.dp)){controls()}
                    }else{
                        Column(Modifier.weight(1f).fillMaxWidth()){
                            if(preview!=null){
                                Box(Modifier.fillMaxWidth().height((if(largePreview)(plan.height*.58f).toInt().coerceIn(122,420) else plan.previewHeight).dp).background(deskDark).padding(6.dp),contentAlignment=Alignment.Center){preview()}
                                HorizontalDivider(color=rule)
                            }
                            Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(scroll).padding(10.dp),verticalArrangement=Arrangement.spacedBy(8.dp)){controls()}
                        }
                    }
                    HorizontalDivider(color=rule)
                    Row(Modifier.fillMaxWidth().heightIn(min=48.dp).padding(horizontal=8.dp),horizontalArrangement=Arrangement.End,verticalAlignment=Alignment.CenterVertically){
                        TextButton(onClick=onDismiss){Text("取消")}
                        TextButton(onClick=onApply,enabled=canApply){Text("应用")}
                    }
                }
            }
        }
    }
}
