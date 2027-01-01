package io.github.quentincrane.nefkon

import android.app.Instrumentation
import android.content.Intent
import android.os.SystemClock
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.*
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import org.json.JSONObject

/** Actual chooser shell accessibility probe with an isolated synthetic list, no model inference or user files. */
internal object SmartMaskPickerDeviceProbe {
    private fun find(root:AccessibilityNodeInfo?,match:(AccessibilityNodeInfo)->Boolean):AccessibilityNodeInfo? {
        root?:return null
        if(match(root))return root
        for(i in 0 until root.childCount)find(root.getChild(i),match)?.let{return it}
        return null
    }
    fun run(inst:Instrumentation):JSONObject {
        val activity=inst.startActivitySync(Intent(inst.targetContext,MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as ComponentActivity
        val selected=mutableIntStateOf(0);val applied=mutableStateOf(false);val open=mutableStateOf(true)
        val ui=inst.uiAutomation
        fun settle(){inst.waitForIdleSync();SystemClock.sleep(220)}
        fun node(text:String)=find(ui.rootInActiveWindow){it.text?.toString()==text || it.contentDescription?.toString()==text}
        fun click(label:String,scroll:Boolean=false){
            repeat(35){
                var n=node(label)
                while(n!=null && !n.isClickable)n=n.parent
                if(n?.performAction(AccessibilityNodeInfo.ACTION_CLICK)==true){settle();return}
                check(scroll){"Missing $label"}
                val list=find(ui.rootInActiveWindow){it.isScrollable}
                check(list?.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)==true){"Cannot reach $label"}
                settle()
            }
            error("Cannot reach $label")
        }
        try{
            inst.runOnMainSync {
                activity.setContent{
                    ProvideMotionPolicy(false){
                        MaterialTheme(colorScheme=darkColorScheme()){
                            if(open.value)SmartMaskPickerScaffold(true,false,true,{open.value=false},{open.value=false},{applied.value=true;open.value=false},
                                preview={Text("预览 ${selected.intValue}")}){
                                items(30){index->
                                    Row(Modifier.fillMaxWidth().heightIn(min=48.dp)){
                                        DeskButton("结果 $index",click={selected.intValue=index})
                                    }
                                }
                            }
                        }
                    }
                }
            }
            settle()
            click("结果 20",true)
            check(selected.intValue==20)
            val stickyVisible=node("预览 20")?.isVisibleToUser==true
            val cfg=activity.resources.configuration
            if(cfg.screenHeightDp>=360 || (cfg.screenWidthDp>=560 && cfg.screenHeightDp>=260))check(stickyVisible)
            click("添加蒙版");check(applied.value && !open.value)
            return JSONObject().put("selected",selected.intValue).put("previewVisibleWithoutScrollBack",stickyVisible)
                .put("fixedApply",true)
        }finally{inst.runOnMainSync{activity.finish()}}
    }
}
