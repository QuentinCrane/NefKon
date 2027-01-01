package io.github.quentincrane.nefkon

import android.content.Context
import android.content.ContextWrapper
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.LifecycleOwner

/** Dialogs can expose a theme wrapper rather than the Activity itself. */
internal fun Context.visualLifecycleOwner():LifecycleOwner? {
    var current=this
    repeat(16){
        if(current is LifecycleOwner)return current as LifecycleOwner
        val base=(current as? ContextWrapper)?.baseContext ?: return null
        if(base===current)return null
        current=base
    }
    return null
}

/** Release optional visual state even if a stopped Activity no longer
 * produces composition frames. Published shared bitmaps are not recycled
 * here: their renderer/cache owns them until the last consumer retires. */
@Composable
internal fun OnVisualStop(clear:()->Unit){
    val context=LocalContext.current
    val owner=remember(context){context.visualLifecycleOwner()}
    val latest by rememberUpdatedState(clear)
    DisposableEffect(owner){
        val observer=LifecycleEventObserver{_,event->if(event==Lifecycle.Event.ON_STOP)latest()}
        owner?.lifecycle?.addObserver(observer)
        onDispose{owner?.lifecycle?.removeObserver(observer)}
    }
}
