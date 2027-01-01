package io.github.quentincrane.nefkon

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp

/** One mapping shared by a slider, step buttons and typed numeric input. */
internal object ParameterInput {
    private val decimal=Regex("[+-]?(?:[0-9]+(?:[.,][0-9]*)?|[.,][0-9]+)")
    fun quantize(value:Float,range:ClosedFloatingPointRange<Float>,step:Float):Float {
        val snapped=roundStep(value.coerceIn(range.start,range.endInclusive),step).coerceIn(range.start,range.endInclusive)
        return if(snapped==0f)0f else snapped
    }
    fun parse(text:String,range:ClosedFloatingPointRange<Float>,step:Float):Float? {
        val normalized=text.trim().replace('−','-')
        if(normalized.length>32 || !decimal.matches(normalized))return null
        val value=normalized.replace(',','.').toFloatOrNull()?:return null
        if(!value.isFinite() || value !in range)return null
        return quantize(value,range,step)
    }
    fun toggleSign(text:String):String = when {
        text.startsWith("-") || text.startsWith("−") -> text.drop(1)
        text.startsWith("+") -> "-"+text.drop(1)
        else -> "-"+text
    }
}

/** A modal numeric edit is a draft: no recipe update until one deliberate Apply/Reset. */
@Composable
internal fun ParameterEditorDialog(
    label:String,value:Float,range:ClosedFloatingPointRange<Float>,step:Float,decimals:Int,suffix:String,
    resetValue:Float,close:()->Unit,apply:(Float)->Unit
) {
    val initial=remember { formatDecimal(value,decimals) }
    var field by remember { mutableStateOf(TextFieldValue(initial,TextRange(0,initial.length))) }
    val parsed=remember(field.text,range,step){ParameterInput.parse(field.text,range,step)}
    val focus=remember{FocusRequester()}
    val submit:()->Unit={parsed?.let{apply(it);close()}}
    AlertDialog(
        shape=menuShape,onDismissRequest=close,
        title={Text(label)},
        text={
            Column(Modifier.verticalScroll(rememberScrollState()),verticalArrangement=Arrangement.spacedBy(8.dp)){
                Row(Modifier.fillMaxWidth(),verticalAlignment=Alignment.CenterVertically){
                    OutlinedTextField(
                        value=field,onValueChange={if(it.text.length<=32)field=it},
                        modifier=Modifier.weight(1f).focusRequester(focus).semantics{contentDescription="精确数值"},
                        singleLine=true,isError=parsed==null,
                        label={Text("数值")},
                        suffix={if(suffix.isNotBlank())Text(suffix.trim())},
                        keyboardOptions=KeyboardOptions(keyboardType=KeyboardType.Decimal,imeAction=ImeAction.Done),
                        keyboardActions=KeyboardActions(onDone={submit()})
                    )
                    val keyboard=LocalSoftwareKeyboardController.current
                    LaunchedEffect(Unit){focus.requestFocus();keyboard?.show()}
                    if(range.start<0f && range.endInclusive>0f)TextButton(modifier=Modifier.semantics{contentDescription="切换正负号"},onClick={
                        val next=ParameterInput.toggleSign(field.text);field=TextFieldValue(next,TextRange(next.length))
                    }){Text("±")}
                }
                Text("${formatDecimal(range.start,decimals)} – ${formatDecimal(range.endInclusive,decimals)}",style=MaterialTheme.typography.bodySmall)
                if(parsed!=null && parsed!=field.text.replace('−','-').replace(',','.').trim().toFloatOrNull())
                    Text("应用为 ${formatDecimal(parsed,decimals)}$suffix",style=MaterialTheme.typography.bodySmall,color=deskOrange)
                TextButton(onClick={apply(resetValue);close()}){Text("恢复默认")}
            }
        },
        dismissButton={TextButton(close){Text("取消")}},
        confirmButton={TextButton(onClick=submit,enabled=parsed!=null){Text("应用")}}
    )
}
