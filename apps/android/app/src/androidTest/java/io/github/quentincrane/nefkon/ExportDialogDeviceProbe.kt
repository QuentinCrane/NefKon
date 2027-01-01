package io.github.quentincrane.nefkon

import android.app.Instrumentation
import android.content.Intent
import android.net.Uri
import android.os.SystemClock
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.mutableStateOf
import org.json.JSONObject
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference

/** Real Compose sheet interaction without exporting files or accessing library state. */
internal object ExportDialogDeviceProbe {
    private fun find(root:AccessibilityNodeInfo?,label:String):AccessibilityNodeInfo? {
        root?:return null
        if(root.contentDescription?.toString()==label || root.text?.toString()==label)return root
        for(i in 0 until root.childCount)find(root.getChild(i),label)?.let{return it}
        return null
    }
    fun run(inst:Instrumentation):JSONObject {
        val activity=inst.startActivitySync(Intent(inst.targetContext,MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as ComponentActivity
        val open=mutableStateOf(true);val ui=inst.uiAutomation
        val gallery=AtomicReference<ExportOptions?>(null);val folder=AtomicReference<ExportOptions?>(null)
        val transfer=AtomicInteger()
        fun settle(){inst.waitForIdleSync();SystemClock.sleep(180)}
        fun click(label:String,scroll:Boolean=false){
            repeat(10){
                val root=ui.rootInActiveWindow
                var node=find(root,label)
                while(node!=null && !node.isClickable)node=node.parent
                if(node?.performAction(AccessibilityNodeInfo.ACTION_CLICK)==true){settle();return}
                check(scroll){"missing action $label"}
                fun scroller(n:AccessibilityNodeInfo?):AccessibilityNodeInfo? {
                    n?:return null
                    if(n.isScrollable)return n
                    for(i in 0 until n.childCount)scroller(n.getChild(i))?.let{return it}
                    return null
                }
                check(scroller(root)?.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)==true)
                settle()
            }
            error("action not reached $label")
        }
        try {
            inst.runOnMainSync{activity.setContent{
                ProvideMotionPolicy(false){
                    MaterialTheme(colorScheme=darkColorScheme()){
                        if(open.value)ExportDialogContent(OutputColorSpace.DisplayP3,
                            listOf(Photo(Uri.parse("content://synthetic/photo"),"fixture.NEF","1024|0","")),Progress(),
                            {IccValidation(false,error="synthetic")},{gallery.set(it)},{folder.set(it)},{},{transfer.incrementAndGet()},{},{},{open.value=false})
                    }
                }
            }}
            settle()
            // Sticky primary action is visible before any scrolling.
            click("导出到相册")
            val first=checkNotNull(gallery.get())
            check(first.colorSpace==OutputColorSpace.DisplayP3.wire && first.embedIcc && first.quality==95)
            click("跨端交接");click("导出配方包 ZIP",scroll=true);check(transfer.get()==1)
            click("导出成片")
            val label=if(find(ui.rootInActiveWindow,"自选目录…")!=null)"自选目录…" else "目录…"
            click(label);check(folder.get()==first)
            click("关闭");check(!open.value)
            return JSONObject().put("sticky_export",true).put("cross_device_tab",true).put("options_preserved",true).put("closed",true)
        }finally{inst.runOnMainSync{activity.finish()}}
    }
}
