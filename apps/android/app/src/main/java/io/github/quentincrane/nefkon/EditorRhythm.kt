package io.github.quentincrane.nefkon

import androidx.compose.foundation.layout.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/** Calm, bounded reading column; the containing workspace retains its canvas allocation. */
internal object EditorRhythm {
    val controlWidth=440.dp
    fun inset(width:Dp):Dp = if(width<300.dp)10.dp else 14.dp
    fun curveSide(width:Dp,compact:Boolean):Dp = minOf(width.coerceAtLeast(0.dp),if(compact)176.dp else 220.dp)
}

internal data class EditorCommand(val label:String,val enabled:Boolean=true,val run:()->Unit)

/** These secondary commands remain independently actionable in a scrollable menu. */
@Composable
internal fun InspectorCommandBar(
    advanced:Boolean, searchActive:Boolean,
    toggleAdvanced:()->Unit, toggleSearch:()->Unit,
    groups:List<List<EditorCommand>>
) {
    var open by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().padding(horizontal=8.dp),verticalAlignment=Alignment.CenterVertically) {
        DeskButton(if(advanced)"全部" else "常用",Modifier.weight(1f),active=advanced,click=toggleAdvanced)
        DeskButton("搜索工具",icon=StudioIcon.Search,active=searchActive,click=toggleSearch)
        Box {
            DeskButton("调整选项",icon=StudioIcon.More,active=open){open=true}
            DropdownMenu(expanded=open,onDismissRequest={open=false},shape=menuShape,containerColor=deskBar) {
                groups.forEachIndexed { index,group ->
                    if(index>0)HorizontalDivider(color=rule)
                    group.forEach { command ->
                        DropdownMenuItem(text={Text(command.label)},enabled=command.enabled,
                            onClick={open=false;command.run()})
                    }
                }
            }
        }
    }
}
