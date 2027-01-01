package io.github.quentincrane.nefkon

internal data class ExportIccRequest(val uri:String,val attempt:Int)
internal data class ExportIccResult(val request:ExportIccRequest,val validation:IccValidation) {
    fun matches(current:ExportIccRequest)=request==current
    fun ready(current:ExportIccRequest)=matches(current) && validation.ok &&
        validation.sha256.length==64 && validation.sha256.all{it in '0'..'9'||it in 'a'..'f'||it in 'A'..'F'} &&
        current.uri.isNotBlank()
}

/** All pages edit the same form. Snapshot only on a validated explicit export. */
internal data class ExportForm(
    val format:Int=0,val quality:Int=95,val sizeChoice:Int=0,val colorSpaceWire:Int=0,
    val embedIcc:Boolean=true,val custom:ExportIccRequest=ExportIccRequest("",0),
    val keepExif:Boolean=true,val embedXmp:Boolean=true,val naming:Int=0,val prefix:String="",val suffix:String=""
) {
    val space get()=OutputColorSpace.fromWire(colorSpaceWire)
    fun ready(v:ExportIccResult?)=space!=OutputColorSpace.CustomIcc || v?.ready(custom)==true
    fun options(v:ExportIccResult?):ExportOptions? {
        if(!ready(v))return null
        val (edge,short)=when(sizeChoice){
            1->2048 to false;2->2000 to false;3->2000 to true;4->4096 to false;else->0 to false
        }
        return ExportOptions(format=format.coerceIn(0,4),quality=quality.coerceIn(60,100),limitEdge=edge,shortEdge=short,
            keepExif=keepExif,embedXmp=embedXmp,naming=naming.coerceIn(0,2),prefix=prefix,suffix=suffix,
            colorSpace=space.wire,embedIcc=space!=OutputColorSpace.Srgb || embedIcc,
            iccUri=if(space==OutputColorSpace.CustomIcc)custom.uri else "",
            iccSha256=if(space==OutputColorSpace.CustomIcc)v?.validation?.sha256.orEmpty() else "")
    }
}

internal data class ExportViewport(val width:Int,val height:Int,val split:Boolean,val narrow:Boolean) {
    companion object {
        fun plan(w:Int,h:Int):ExportViewport {
            val width=w.coerceIn(0,840);val height=h.coerceIn(0,720)
            return ExportViewport(width,height,width>=560 && height>=225,width<350)
        }
    }
}
