package io.github.quentincrane.nefkon

import android.graphics.Bitmap
import java.security.MessageDigest

enum class DevelopMode(val wire:Int,val title:String) {
    Independent(0,"独立显影"), CameraMatched(1,"机内基准");
    companion object { fun fromWire(wire:Int?)=entries.firstOrNull { it.wire==wire } ?: Independent }
}
enum class DevelopStatus(val wire:Int,val title:String) {
    Independent(0,"独立显影"), Matched(1,"机内基准 · 独立估算"), Unavailable(2,"机内估算不可用 · 独立");
    companion object { fun fromWire(wire:Int)=entries.firstOrNull { it.wire==wire } ?: Independent }
}
data class DevelopedFrame(val bitmap:Bitmap,val status:DevelopStatus,val sourceHash:String)
internal fun sourceDigest(hash:String):ByteArray {
    require(hash.length==64)
    return ByteArray(32) { hash.substring(it*2,it*2+2).toInt(16).toByte() }
}
/** Exact legacy lowercase SHA-256 encoding without a Formatter for each byte. */
internal fun proofRecipeDigest(recipe: Recipe): String {
    val bytes = MessageDigest.getInstance("SHA-256").digest(recipe.toToml().toByteArray(Charsets.UTF_8))
    val digits = "0123456789abcdef"
    return String(CharArray(bytes.size * 2) { i ->
        val byte = bytes[i / 2].toInt() and 0xff
        digits[if (i % 2 == 0) byte ushr 4 else byte and 0x0f]
    })
}
internal fun proofKeyFromDigest(photoKey: String, recipeDigest: String, mode: DevelopMode, generation: Long, sourceHash: String = "") =
    "proof:$generation:${mode.wire}:$photoKey:$sourceHash:$recipeDigest"
internal fun proofKey(photoKey:String,recipe:Recipe,mode:DevelopMode,generation:Long,sourceHash:String=""):String =
    proofKeyFromDigest(photoKey, proofRecipeDigest(recipe), mode, generation, sourceHash)

internal fun Recipe.desktopRenderNotice():String? {
    val native=nativeWb>0||nativeKelvin>0||nativePicture>0||nativeAdl>0||nativeProcess>0||
        listOf(nativeTint,nativePcContrast,nativePcSaturation,nativePcBrightness,nativePcHue,nativePcSharpness,nativePcClarity,nativePcMidSharp).any {it!=null}||
        nativeFlexTone!=null||nativeFlexMixer!=null||nativeFlexGrading!=null||nativeFlexShared!=null||nativeNr>0||nativeDehaze!=null||nativePortrait!=null||nativeGrain!=null
    val retainedOnly=nativeFlexMixer!=null||nativeFlexGrading!=null||nativeFlexShared!=null||nativePortrait!=null||nativeGrain!=null
    return listOfNotNull(if(native) "桌面原厂参数已保留 · 本机独立近似" else null,
        if(retainedOnly) "混色/分级等仅保留" else null,
        if(aiDenoise>0) "桌面AI未在本机执行" else null).takeIf{it.isNotEmpty()}?.joinToString("；")
}
