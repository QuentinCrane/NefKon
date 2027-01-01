package io.github.quentincrane.nefkon

import android.app.Instrumentation
import android.content.Intent
import android.graphics.Bitmap
import android.os.SystemClock
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.*
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/** Opt-in test APK entry: actual Compose UI selection and bounds in an isolated
 * debug process. The app's real dock component is mounted with synthetic state
 * and never opens or changes photos/recipes. Run on a test device, not a live edit. */
internal object MobileDockDeviceProbe {
    private fun find(root:AccessibilityNodeInfo?,predicate:(AccessibilityNodeInfo)->Boolean):AccessibilityNodeInfo? {
        root ?: return null
        if(predicate(root))return root
        for(i in 0 until root.childCount)find(root.getChild(i),predicate)?.let{return it}
        return null
    }
    fun run(inst:Instrumentation):JSONObject {
        val activity=inst.startActivitySync(Intent(inst.targetContext,MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as ComponentActivity
        val selection=mutableStateOf("光影")
        val layout=mutableStateOf(AdjustmentLayout.Lightroom)
        val width=mutableStateOf(220)
        fun waitForUi(){inst.waitForIdleSync();SystemClock.sleep(220)}
        val ui=inst.uiAutomation
        fun select(label:String,expected:String) {
            repeat(12) {
                val root=ui.rootInActiveWindow
                val n=find(root){it.contentDescription?.toString()?.contains(label)==true && it.isClickable}
                    ?:find(root){it.text?.toString()==label}
                if(n!=null) {
                    var click:AccessibilityNodeInfo?=n
                    while(click!=null && !click.isClickable)click=click.parent
                    if(click!=null && click.performAction(AccessibilityNodeInfo.ACTION_CLICK)) {
                        waitForUi()
                        check(selection.value==expected){"selected=${selection.value} expected=$expected"}
                        return
                    }
                }
                val rail=find(root){it.isScrollable}
                check(rail?.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)==true){"Tool not found: $label"}
                waitForUi()
            }
            error("Tool not reachable: $label")
        }
        val records=JSONArray()
        val dir=File(inst.targetContext.cacheDir,"mobile-dock-probe").apply{mkdirs()}
        try {
            inst.runOnMainSync {
                activity.setContent {
                    ProvideMotionPolicy(false) {
                        MaterialTheme(colorScheme=darkColorScheme()) {
                            Column(Modifier.fillMaxSize().padding(4.dp)){
                                Box(Modifier.width(width.value.dp)){
                                    MobileToolRail(layout.value,selection.value,true,{selection.value=it})
                                }
                            }
                        }
                    }
                }
            }
            waitForUi()
            val deviceWidth=activity.resources.configuration.screenWidthDp
            for((requested,style,label,expected) in listOf(
                Probe(220,AdjustmentLayout.Lightroom,"蒙版","局部"),
                Probe(360,AdjustmentLayout.Lightroom,"预设","版本"),
                Probe(360,AdjustmentLayout.Workshop,"裁切","裁切"))) {
                inst.runOnMainSync{width.value=minOf(requested,deviceWidth-8).coerceAtLeast(180);layout.value=style;selection.value="光影"}
                waitForUi()
                select(label,expected)
                val screenshot=checkNotNull(ui.takeScreenshot())
                val path=File(dir,"${style.name.lowercase()}-${width.value}-$expected.png")
                try{path.outputStream().use{check(screenshot.compress(Bitmap.CompressFormat.PNG,100,it))}}finally{screenshot.recycle()}
                records.put(JSONObject().put("style",style.name).put("requested_dp",requested).put("actual_width_dp",width.value)
                    .put("selected",selection.value).put("screenshot",path.absolutePath))
            }
            return JSONObject().put("deviceWidthDp",deviceWidth).put("checks",records)
        }finally{inst.runOnMainSync{activity.finish()}}
    }
    private data class Probe(val width:Int,val style:AdjustmentLayout,val label:String,val expected:String)
}
