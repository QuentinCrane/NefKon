package io.github.quentincrane.nefkon

import android.app.Instrumentation
import android.content.Intent
import android.graphics.Rect
import android.os.SystemClock
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import org.json.JSONArray
import org.json.JSONObject

/** Test actual preference selector, with in-composition large text simulation only. */
internal object SettingsRhythmDeviceProbe {
    private fun find(root:AccessibilityNodeInfo?,label:String):AccessibilityNodeInfo? {
        root?:return null
        if(root.contentDescription?.toString()==label || root.text?.toString()==label)return root
        for(i in 0 until root.childCount)find(root.getChild(i),label)?.let{return it}
        return null
    }
    fun run(inst:Instrumentation):JSONObject {
        val activity=inst.startActivitySync(Intent(inst.targetContext,MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as ComponentActivity
        val ui=inst.uiAutomation
        val width=mutableStateOf(220);val font=mutableStateOf(1f)
        val layout=mutableStateOf(AdjustmentLayout.Workshop);val page=mutableStateOf(0);val open=mutableStateOf(true)
        fun settle(){inst.waitForIdleSync();SystemClock.sleep(200)}
        fun node(label:String):AccessibilityNodeInfo {
            find(ui.rootInActiveWindow,label)?.let{return it}
            for(w in ui.windows)find(w.root,label)?.let{return it}
            error("Missing $label")
        }
        fun click(label:String){
            var n:AccessibilityNodeInfo?=node(label)
            while(n!=null&&!n.isClickable)n=n.parent
            check(n?.performAction(AccessibilityNodeInfo.ACTION_CLICK)==true)
            settle()
        }
        try{
            inst.runOnMainSync{activity.setContent{
                ProvideMotionPolicy(false){MaterialTheme(colorScheme=darkColorScheme()){
                    if(open.value)SettingsScaffold(page.value,{page.value=it},{open.value=false}){
                        val actual=LocalDensity.current
                        CompositionLocalProvider(LocalDensity provides Density(actual.density,font.value)){
                            Column(Modifier.widthIn(max=width.value.dp).fillMaxWidth().fillMaxHeight().verticalScroll(rememberScrollState())){
                                SettingsLayoutChoices(layout.value){layout.value=it}
                            }
                        }
                    }
                }}
            }}
            settle()
            val records=JSONArray()
            // Actual available widths are constrained by the real device/dialog pane.
            for((w,scale) in listOf(220 to 1f,360 to 1f,360 to 1.5f,500 to 2f)){
                inst.runOnMainSync{width.value=w;font.value=scale};settle()
                val a=Rect();val b=Rect()
                node("工坊式").getBoundsInScreen(a);node("Lightroom 式").getBoundsInScreen(b)
                check(a.width()>0 && b.width()>0)
                click("Lightroom 式");check(layout.value==AdjustmentLayout.Lightroom)
                click("工坊式");check(layout.value==AdjustmentLayout.Workshop)
                records.put(JSONObject().put("requestedWidthDp",w).put("fontScale",scale)
                    .put("stacked",b.top>=a.bottom-1).put("workshopPx",a.width()).put("lightroomPx",b.width()))
            }
            click("完成");check(!open.value)
            return JSONObject().put("choices",records).put("closed",true)
        }finally{inst.runOnMainSync{activity.finish()}}
    }
}
