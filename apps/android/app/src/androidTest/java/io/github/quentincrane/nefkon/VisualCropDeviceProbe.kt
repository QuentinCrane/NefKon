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

internal object VisualCropDeviceProbe {
    private fun node(root:AccessibilityNodeInfo?):AccessibilityNodeInfo? {
        root?:return null
        if(root.contentDescription?.toString()=="裁剪画面，拖动边角和中心")return root
        for(i in 0 until root.childCount)node(root.getChild(i))?.let{return it}
        return null
    }
    fun run(inst:Instrumentation):JSONObject {
        val activity=inst.startActivitySync(Intent(inst.targetContext,MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) as ComponentActivity
        val bitmap=Bitmap.createBitmap(800,600,Bitmap.Config.ARGB_8888)
        val initial=VisualCrop(.2f,.2f,.8f,.8f)
        val state=mutableStateOf(initial)
        val ui=inst.uiAutomation
        fun settle(){inst.waitForIdleSync();SystemClock.sleep(120)}
        fun drag(x:Float,y:Float,dx:Float,dy:Float){
            val down=SystemClock.uptimeMillis()
            fun send(action:Int,px:Float,py:Float){
                val e=MotionEvent.obtain(down,SystemClock.uptimeMillis(),action,px,py,0);e.source=InputDevice.SOURCE_TOUCHSCREEN
                try{check(ui.injectInputEvent(e,true))}finally{e.recycle()}
            }
            send(MotionEvent.ACTION_DOWN,x,y)
            for(i in 1..8){SystemClock.sleep(18);send(MotionEvent.ACTION_MOVE,x+dx*i/8,y+dy*i/8)}
            send(MotionEvent.ACTION_UP,x+dx,y+dy);settle()
        }
        try {
            inst.runOnMainSync{activity.setContent{
                MaterialTheme(colorScheme=darkColorScheme()) {
                    Box(Modifier.fillMaxSize()){VisualCropCanvas(bitmap,state.value,null){state.value=it}}
                }
            }}
            settle()
            val n=checkNotNull(node(ui.rootInActiveWindow));val b=Rect();n.getBoundsInScreen(b)
            val fit=checkNotNull(MaskViewport.fit(b.width().toFloat(),b.height().toFloat(),800,600))
            val x=b.left+fit.left;val y=b.top+fit.top
            drag(x+fit.width*.5f,y+fit.height*.5f,fit.width*.12f,fit.height*.08f)
            val moved=state.value
            check(moved.left>initial.left && moved.top>initial.top)
            check(kotlin.math.abs(moved.width-initial.width)<.001f)
            drag(x+fit.width*moved.left,y+fit.height*moved.top,fit.width*.1f,fit.height*.1f)
            val resized=state.value
            check(resized.left>moved.left && resized.top>moved.top && resized.valid())
            check(resized.right==moved.right && resized.bottom==moved.bottom)
            return JSONObject().put("move",true).put("resize",true).put("source", "synthetic")
        }finally{inst.runOnMainSync{activity.finish()}}
    }
}
