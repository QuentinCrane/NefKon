package io.github.quentincrane.nefkon

import android.app.Instrumentation
import android.content.Intent
import android.os.Bundle
import android.os.SystemClock
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.*
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import org.json.JSONObject
import kotlin.math.abs

/** Test-only real Compose numeric control, with a synthetic parameter. */
internal object ParameterInputDeviceProbe {
    private fun find(root:AccessibilityNodeInfo?,predicate:(AccessibilityNodeInfo)->Boolean):AccessibilityNodeInfo? {
        root?:return null
        if(predicate(root))return root
        for(i in 0 until root.childCount)find(root.getChild(i),predicate)?.let{return it}
        return null
    }
    fun run(inst:Instrumentation):JSONObject {
        val activity=inst.startActivitySync(Intent(inst.targetContext,MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as ComponentActivity
        val value=mutableFloatStateOf(.2f)
        val edits=mutableIntStateOf(0)
        val width=mutableIntStateOf(220)
        val ui=inst.uiAutomation
        fun settle(){inst.waitForIdleSync();SystemClock.sleep(250)}
        fun node(predicate:(AccessibilityNodeInfo)->Boolean):AccessibilityNodeInfo {
            for(i in 0..8){
                find(ui.rootInActiveWindow,predicate)?.let{return it}
                for(window in ui.windows){find(window.root,predicate)?.let{return it}}
                settle()
            }
            error("parameter input node unavailable")
        }
        fun click(label:String){
            var n:AccessibilityNodeInfo?=node{it.text?.toString()==label || it.contentDescription?.toString()?.startsWith(label)==true}
            while(n!=null && !n.isClickable)n=n.parent
            check(n?.performAction(AccessibilityNodeInfo.ACTION_CLICK)==true){"click $label"}
            settle()
        }
        fun type(text:String){
            val edit=node{it.isEditable}
            val args=Bundle().apply{putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE,text)}
            check(edit.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT,args))
            settle()
        }
        try{
            inst.runOnMainSync {
                activity.setContent {
                    ProvideMotionPolicy(false){
                        MaterialTheme(colorScheme=darkColorScheme()){
                            Column(Modifier.fillMaxSize().padding(4.dp)){
                                Box(Modifier.width(width.intValue.dp)){
                                    FloatParam("曝光",value.floatValue,-5f..5f,.01f,2," EV") {
                                        value.floatValue=it;edits.intValue++
                                    }
                                }
                            }
                        }
                    }
                }
            }
            settle()
            click("曝光 数值");type("+1.37");click("应用")
            check(abs(value.floatValue-1.37f)<1e-6 && edits.intValue==1)
            click("曝光 数值");type("99")
            check(!node{it.text?.toString()=="应用"}.isEnabled)
            click("取消");check(abs(value.floatValue-1.37f)<1e-6 && edits.intValue==1)
            inst.runOnMainSync{width.intValue=360}
            settle()
            click("曝光 数值");click("恢复默认")
            check(value.floatValue==0f && edits.intValue==2)
            return JSONObject().put("preciseApply",true).put("outOfRangeRejected",true)
                .put("cancelPreserved",true).put("reset",true).put("commits",edits.intValue)
        }finally{inst.runOnMainSync{activity.finish()}}
    }
}
