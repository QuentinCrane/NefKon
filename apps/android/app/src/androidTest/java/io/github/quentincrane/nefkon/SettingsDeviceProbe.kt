package io.github.quentincrane.nefkon

import android.app.Instrumentation
import android.content.Intent
import android.graphics.Bitmap
import android.os.SystemClock
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import org.json.JSONObject
import java.io.File

/** Real dialog/nav/switch accessibility probe without writing user preferences. */
internal object SettingsDeviceProbe {
    private fun find(root:AccessibilityNodeInfo?,match:(AccessibilityNodeInfo)->Boolean):AccessibilityNodeInfo? {
        root?:return null
        if(match(root))return root
        for(i in 0 until root.childCount)find(root.getChild(i),match)?.let{return it}
        return null
    }
    fun run(inst:Instrumentation):JSONObject {
        val activity=inst.startActivitySync(Intent(inst.targetContext,MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as ComponentActivity
        val page=mutableStateOf(0);val open=mutableStateOf(true);val setting=mutableStateOf(false)
        val ui=inst.uiAutomation
        fun settle(){inst.waitForIdleSync();SystemClock.sleep(200)}
        fun click(text:String,scroll:Boolean=false) {
            repeat(12) {
                val root=ui.rootInActiveWindow
                val node=find(root){it.contentDescription?.toString()==text || it.text?.toString()==text}
                if(node!=null){
                    var hit:AccessibilityNodeInfo?=node
                    while(hit!=null && !hit.isClickable)hit=hit.parent
                    if(hit?.performAction(AccessibilityNodeInfo.ACTION_CLICK)==true){settle();return}
                }
                check(scroll){"No clickable option $text"}
                val list=find(root){it.isScrollable}
                check(list?.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)==true){"Couldn't reach $text"}
                settle()
            }
            error("Option not reached: $text")
        }
        try {
            inst.runOnMainSync{
                activity.setContent {
                    ProvideMotionPolicy(false){
                        MaterialTheme(colorScheme=darkColorScheme()){
                            if(open.value)SettingsScaffold(page.value,{page.value=it},{open.value=false}){
                                Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(12.dp)){
                                    Text(SettingsPage.entries[page.value].title)
                                    SettingSwitch("测试开关",setting.value){setting.value=it}
                                    repeat(12){Text("项目 $it",Modifier.heightIn(min=48.dp))}
                                }
                            }
                        }
                    }
                }
            }
            settle()
            click("测试开关");check(setting.value)
            click(SettingsPage.Models.title,scroll=true);check(page.value==SettingsPage.Models.ordinal)
            val shot=checkNotNull(ui.takeScreenshot());val dir=File(inst.targetContext.cacheDir,"settings-probe").apply{mkdirs()}
            val path=File(dir,"settings-models.png")
            try{path.outputStream().use{check(shot.compress(Bitmap.CompressFormat.PNG,100,it))}}finally{shot.recycle()}
            click("完成");check(!open.value)
            return JSONObject().put("switch",true).put("navigation",true).put("close",true).put("screenshot",path.absolutePath)
        }finally{inst.runOnMainSync{activity.finish()}}
    }
}
