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
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import org.json.JSONObject
import org.json.JSONArray

/** Mount the product command bar and actual curve editor, but no library or user photos. */
internal object EditorRhythmDeviceProbe {
    private fun find(root:AccessibilityNodeInfo?,predicate:(AccessibilityNodeInfo)->Boolean):AccessibilityNodeInfo? {
        root?:return null
        if(predicate(root))return root
        for(i in 0 until root.childCount)find(root.getChild(i),predicate)?.let{return it}
        return null
    }
    fun run(inst:Instrumentation):JSONObject {
        val activity=inst.startActivitySync(Intent(inst.targetContext,MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as ComponentActivity
        val ui=inst.uiAutomation
        val width=mutableStateOf(220);val advanced=mutableStateOf(false);val search=mutableStateOf(false)
        val recipe=mutableStateOf(Recipe());var commands=0
        fun settle(){inst.waitForIdleSync();SystemClock.sleep(220)}
        fun node(label:String):AccessibilityNodeInfo? {
            val match:(AccessibilityNodeInfo)->Boolean={it.text?.toString()==label || it.contentDescription?.toString()==label}
            find(ui.rootInActiveWindow,match)?.let{return it}
            for(window in ui.windows)find(window.root,match)?.let{return it}
            return null
        }
        fun click(label:String) {
            var n:AccessibilityNodeInfo?=checkNotNull(node(label)){"Missing $label"}
            while(n!=null&&!n.isClickable)n=n.parent
            check(n?.performAction(AccessibilityNodeInfo.ACTION_CLICK)==true){"Click $label"}
            settle()
        }
        val records=JSONArray()
        try{
            inst.runOnMainSync{
                activity.setContent {
                    ProvideMotionPolicy(false){
                        MaterialTheme(colorScheme=darkColorScheme()){
                            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()),horizontalAlignment=Alignment.CenterHorizontally){
                                Column(Modifier.width(width.value.dp).widthIn(max=EditorRhythm.controlWidth)){
                                    InspectorCommandBar(advanced.value,search.value,
                                        {advanced.value=!advanced.value},{search.value=!search.value},
                                        listOf(listOf(EditorCommand("复制调整"){commands++},EditorCommand("粘贴调整",false){error("disabled")}),
                                            listOf(EditorCommand("上一张设置"){commands++})))
                                    CurveEditorPanel(recipe.value,true,{recipe.value=it})
                                }
                            }
                        }
                    }
                }
            }
            settle()
            val available=activity.resources.configuration.screenWidthDp
            for(requested in listOf(220,360,600)){
                inst.runOnMainSync{width.value=minOf(requested,available).coerceAtLeast(180)}
                settle()
                click(if(advanced.value)"全部" else "常用")
                click("搜索工具")
                check(node("复制调整")==null)
                val before=commands
                click("调整选项")
                check(node("粘贴调整")?.isEnabled==false)
                click("复制调整")
                check(commands==before+1)
                val rect=Rect();checkNotNull(node("曲线图 RGB")).getBoundsInScreen(rect)
                check(rect.width()>0 && kotlin.math.abs(rect.width()-rect.height())<=1)
                check(node("轻 S")==null)
                click("曲线预设");click("轻 S")
                check(recipe.value.freeCurves[0].active)
                click("曲线预设")
                click("重设当前曲线");check(!recipe.value.freeCurves[0].active)
                records.put(JSONObject().put("requestedWidthDp",requested).put("actualWidthDp",width.value).put("curvePx",rect.width()))
            }
            return JSONObject().put("commands",commands).put("bounds",records).put("presets",true)
        }finally{inst.runOnMainSync{activity.finish()}}
    }
}
