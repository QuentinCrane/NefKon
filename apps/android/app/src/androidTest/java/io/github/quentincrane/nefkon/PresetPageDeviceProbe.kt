package io.github.quentincrane.nefkon

import android.app.Instrumentation
import android.content.Intent
import android.os.SystemClock
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.mutableStateOf
import org.json.JSONObject
import java.util.concurrent.atomic.AtomicInteger

internal object PresetPageDeviceProbe {
    private fun find(root:AccessibilityNodeInfo?,label:String):AccessibilityNodeInfo? {
        root?:return null
        if(root.contentDescription?.toString()==label||root.text?.toString()==label)return root
        for(i in 0 until root.childCount)find(root.getChild(i),label)?.let{return it}
        return null
    }
    fun run(inst:Instrumentation):JSONObject {
        val activity=inst.startActivitySync(Intent(inst.targetContext,MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as ComponentActivity
        val prefer=mutableStateOf(true);val ui=inst.uiAutomation
        val presets=AtomicInteger();val versions=AtomicInteger()
        fun settle(){inst.waitForIdleSync();SystemClock.sleep(180)}
        fun click(label:String){
            var node=find(ui.rootInActiveWindow,label)
            while(node!=null&&!node.isClickable)node=node.parent
            check(node?.performAction(AccessibilityNodeInfo.ACTION_CLICK)==true)
            settle()
        }
        try{
            inst.runOnMainSync{activity.setContent{
                ProvideMotionPolicy(false){MaterialTheme(colorScheme=darkColorScheme()){
                    Column{
                        LooksTabs(prefer.value,presetsContent={
                            DisposableEffect(Unit){presets.incrementAndGet();onDispose{presets.decrementAndGet()}}
                            Text("preset-content")
                        },versionsContent={
                            DisposableEffect(Unit){versions.incrementAndGet();onDispose{versions.decrementAndGet()}}
                            Text("version-content")
                        })
                    }
                }}
            }}
            settle()
            check(presets.get()==1&&versions.get()==0)
            click("版本");check(presets.get()==0&&versions.get()==1)
            click("预设");check(presets.get()==1&&versions.get()==0)
            inst.runOnMainSync{prefer.value=false};settle()
            check(presets.get()==0&&versions.get()==1)
            return JSONObject().put("lightroom_default_presets",true).put("workshop_default_versions",true).put("one_active_content",true)
        }finally{inst.runOnMainSync{activity.finish()}}
    }
}
