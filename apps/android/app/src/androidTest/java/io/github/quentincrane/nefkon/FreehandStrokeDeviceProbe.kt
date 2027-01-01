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
import org.json.JSONObject

/** Optional real Android pointer/input probe. Uses synthetic pixels and no user data. */
internal object FreehandStrokeDeviceProbe {
    private fun find(root:AccessibilityNodeInfo?):AccessibilityNodeInfo? {
        root?:return null
        if(root.contentDescription?.toString()?.contains("自由画笔")==true)return root
        for(i in 0 until root.childCount)find(root.getChild(i))?.let{return it}
        return null
    }

    fun run(inst:Instrumentation):JSONObject {
        val activity=inst.startActivitySync(Intent(inst.targetContext,MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as ComponentActivity
        val bitmap=Bitmap.createBitmap(600,400,Bitmap.Config.ARGB_8888)
        val draft=mutableStateOf(ManualMaskGeometry(ManualMaskKind.Stroke,radiusX=.025f))
        val results=mutableListOf<List<Int>?>()
        val ui=inst.uiAutomation
        fun settle(){inst.waitForIdleSync();SystemClock.sleep(160)}
        fun send(action:Int,point:Pair<Float,Float>,down:Long){
            val event=MotionEvent.obtain(down,SystemClock.uptimeMillis(),action,point.first,point.second,0)
            event.source=InputDevice.SOURCE_TOUCHSCREEN
            try{check(ui.injectInputEvent(event,true))}finally{event.recycle()}
        }
        try{
            inst.runOnMainSync {
                activity.setContent{
                    MaterialTheme(colorScheme=darkColorScheme()){
                        Box(Modifier.fillMaxSize()){
                            FreehandMaskCanvas(bitmap,draft.value,128){ path -> results.add(path);if(path!=null)draft.value=draft.value.copy(stroke=path) }
                        }
                    }
                }
            }
            settle()
            val bounds=Rect();checkNotNull(find(ui.rootInActiveWindow)).getBoundsInScreen(bounds)
            val scale=minOf(bounds.width()/600f,bounds.height()/400f)
            val w=600*scale;val h=400*scale
            val l=bounds.exactCenterX()-w/2;val t=bounds.exactCenterY()-h/2
            fun pos(x:Float,y:Float)=l+x*w to t+y*h
            val path=listOf(pos(.2f,.2f),pos(.2f,.65f),pos(.5f,.8f),pos(.8f,.35f))
            var down=SystemClock.uptimeMillis()
            send(MotionEvent.ACTION_DOWN,path.first(),down)
            for(p in path.drop(1)){SystemClock.sleep(25);send(MotionEvent.ACTION_MOVE,p,down)}
            settle();check(results.isEmpty()){"MOVE must not publish a stroke"}
            send(MotionEvent.ACTION_UP,path.last(),down);settle()
            check(results.size==1 && checkNotNull(results[0]).size>=4)
            val points=checkNotNull(results[0])
            val center=pos(.5f,.5f)
            down=SystemClock.uptimeMillis();send(MotionEvent.ACTION_DOWN,center,down)
            send(MotionEvent.ACTION_UP,center,down);settle()
            check(results.size==2 && checkNotNull(results[1]).size==1)
            val p=BrushStrokePath.unpack(checkNotNull(results[1]).single())
            check(kotlin.math.abs(p.x-.5f)<.01f && kotlin.math.abs(p.y-.5f)<.01f)
            down=SystemClock.uptimeMillis();send(MotionEvent.ACTION_DOWN,path.first(),down)
            send(MotionEvent.ACTION_MOVE,path[1],down);send(MotionEvent.ACTION_CANCEL,path[1],down);settle()
            check(results.size==2){"Cancelled pointer must not publish"}
            return JSONObject().put("cancelPublishes",0).put("movePublishes",0).put("strokeCallbacks",results.size).put("polylinePoints",points.size).put("tapPoints",1)
        }finally{inst.runOnMainSync{activity.finish()}}
    }
}
