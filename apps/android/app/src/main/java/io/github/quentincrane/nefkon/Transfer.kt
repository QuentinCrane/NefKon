package io.github.quentincrane.nefkon

import android.content.ContentResolver
import android.net.Uri
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

// Desktop recipe v2 uses fractional values. A bundle contains no original images.
internal fun Mark.recipeText(): String = buildString {
    appendLine("version = 2")
    appendLine("[edits]")
    appendLine("rating = $stars")
    appendLine("label = $label")
    val fields=listOf("ev","warmth","tint","shadows","highlights","contrast","saturation","clarity","sharpness","denoise")
    fields.forEachIndexed { i,key -> appendLine("$key = ${recipe.values[i]/100f}") }
    listOf("mid","brightness","dehaze","color_boost","dynamic_tone","grain","distortion","vignette")
        .forEachIndexed { i,key -> appendLine("$key = ${recipe.values[14+i]/100f}") }
    fun vector(from:Int,to:Int) = recipe.values.subList(from,to).joinToString(", ") { (it/100f).toString() }
    appendLine("tone_ends = [${vector(22,24)}]")
    appendLine("lch = [${vector(24,27)}]")
    val zero = "[0.0, 0.0, 0.0]"
    appendLine("curves = [[${vector(27,30)}], $zero, $zero, $zero]")
    appendLine("turns = ${recipe.turns}")
    appendLine("style = ${recipe.style}")
    appendLine("crop = [${recipe.values.subList(10,14).joinToString(", ") { (it/100f).toString() }}]")
}

fun bundle(resolver:ContentResolver,db:Archive,studio:Studio,temp:File,output:Uri,
           photos:List<Photo>,marks:Map<String,Mark>,progress:(Int)->Unit) {
    val paths=hashSetOf<String>()
    val entries=JSONArray()
    fun ZipOutputStream.entry(path:String,body:String) {
        require(paths.add(path.lowercase())) { "存在同名文件，请按来源分别打包" }
        putNextEntry(ZipEntry(path))
        write(body.toByteArray())
        closeEntry()
    }
    ZipOutputStream(temp.outputStream().buffered()).use { zip ->
        photos.forEachIndexed { i,p ->
            progress(i)
            val relative=p.folder+p.name
            check(relative.split('/').all { part -> part.isNotBlank() && part!=".." && part!="." &&
                part.none { it<' ' || it in "\\:*?\"<>|" } }) { "文件名无法用于桌面系统" }
            val hash=checkNotNull(resolver.openInputStream(studio.source(p))).use {digest(it)}
            val old=db.hash(p)
            check(old.isBlank() || old==hash) { "原片已变化，未导出记录" }
            db.identify(p,hash)
            val recipe=p.folder+"NefKon Edits/"+p.name+".toml"
            zip.entry(recipe,marks.getValue(p.key).recipeText())
            entries.put(JSONObject().put("path",relative).put("bytes",p.bytes).put("sha256",hash).put("recipe",recipe))
        }
        zip.entry("manifest.json",JSONObject().put("version",1).put("photos",entries).toString(2))
        zip.entry("README.txt","请解压至新的空目录，按 manifest.json 中的路径放入对应原片副本并核对 SHA-256。请勿覆盖已有桌面配方。")
    }
    val expected=temp.inputStream().use {digest(it)}
    checkNotNull(resolver.openOutputStream(output,"wt")).use { out -> temp.inputStream().use { it.copyTo(out) } }
    check(resolver.openInputStream(output)?.use {digest(it)}==expected) { "项目包无法回读校验" }
}
