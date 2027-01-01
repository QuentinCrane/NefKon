package io.github.quentincrane.nefkon

import android.app.Instrumentation
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Rect
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.*
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import org.json.JSONObject

/** Actual physical pointer movement on synthetic native-size bitmaps; no user photo. */
internal object DetailPanDeviceProbe {
    private fun node(root:AccessibilityNodeInfo?,label:String):AccessibilityNodeInfo? {
        root?:return null
        if(root.contentDescription?.toString()==label)return root
        for(i in 0 until root.childCount)node(root.getChild(i),label)?.let{return it}
        return null
    }
    fun run(inst:Instrumentation):JSONObject {
        val activity=inst.startActivitySync(Intent(inst.targetContext,MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as ComponentActivity
        val bitmap=Bitmap.createBitmap(1280,1280,Bitmap.Config.ARGB_8888)
        val pan=mutableStateOf(DetailPan())
        val ui=inst.uiAutomation
        fun settle(){inst.waitForIdleSync();SystemClock.sleep(120)}
        fun send(action:Int,x:Float,y:Float,down:Long){
            val event=MotionEvent.obtain(down,SystemClock.uptimeMillis(),action,x,y,0)
            event.source=InputDevice.SOURCE_TOUCHSCREEN
            try{check(ui.injectInputEvent(event,true))}finally{event.recycle()}
        }
        try {
            inst.runOnMainSync {
                activity.setContent{
                    MaterialTheme(colorScheme=darkColorScheme()){
                        BoxWithConstraints {
                            if(maxHeight<340.dp && maxWidth>=300.dp)Row{
                                DetailCropPane(bitmap,"detail-current",Modifier.size(140.dp),pan)
                                DetailCropPane(bitmap,"detail-baseline",Modifier.size(140.dp),pan)
                            } else Column{
                                DetailCropPane(bitmap,"detail-current",Modifier.size(140.dp),pan)
                                DetailCropPane(bitmap,"detail-baseline",Modifier.size(140.dp),pan)
                            }
                        }
                    }
                }
            }
            settle()
            val n=checkNotNull(node(ui.rootInActiveWindow,"detail-current"));val r=Rect();n.getBoundsInScreen(r)
            val x=r.exactCenterX();val y=r.exactCenterY()
            val dx=r.width()*.21f;val dy=r.height()*.18f
            val down=SystemClock.uptimeMillis()
            send(MotionEvent.ACTION_DOWN,x,y,down)
            for(i in 1..6){SystemClock.sleep(18);send(MotionEvent.ACTION_MOVE,x-dx*i/6,y+dy*i/6,down)}
            send(MotionEvent.ACTION_UP,x-dx,y+dy,down);settle()
            val moved=pan.value
            check(moved.x<0f && moved.y>0f){"native crop pan did not move"}
            val linked=checkNotNull(node(ui.rootInActiveWindow,"detail-baseline"))
            check(linked.performAction(AccessibilityNodeInfo.ACTION_CLICK));settle()
            check(pan.value==DetailPan()){"linked semantic recenter did not reset"}
            return JSONObject().put("pan_x",moved.x.toDouble()).put("pan_y",moved.y.toDouble())
                .put("linked_reset",true).put("native_canvas",true)
        }finally{inst.runOnMainSync{activity.finish()}}
    }
}
