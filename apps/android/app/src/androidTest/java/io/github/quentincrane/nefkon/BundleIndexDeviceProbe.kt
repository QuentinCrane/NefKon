package io.github.quentincrane.nefkon

import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/** Actual Android JSONObject bundle parser over an isolated in-memory ZIP. */
internal object BundleIndexDeviceProbe {
    private fun zip(entries:Map<String,ByteArray>):ByteArray=ByteArrayOutputStream().use{out->
        ZipOutputStream(out).use{zip->for((name,bytes)in entries){zip.putNextEntry(ZipEntry(name));zip.write(bytes);zip.closeEntry()}}
        out.toByteArray()
    }
    fun run():JSONObject{
        val id="a".repeat(64);val other="b".repeat(64);val recipe="d/NefKon Edits/DSC.NEF.toml";val prefix="d/NefKon Masks/DSC.NEF/"
        val manifest=JSONObject().put("version",2).put("photos",JSONArray().put(JSONObject().put("path","d/DSC.NEF").put("sha256","c".repeat(64)).put("favorite",true).put("recipe",recipe).put("versions",JSONArray().put("d/NefKon Versions/DSC.NEF/test.toml")).put("xmp","d/NefKon Metadata/DSC.NEF.xmp")))
        val assets=byteArrayOf(1,2,3)
        val files=linkedMapOf("manifest.json" to manifest.toString().toByteArray(),recipe to byteArrayOf(4),prefix+id+".nkmask" to assets,prefix+"nested/"+other+".nkmask" to byteArrayOf(7),"../ignored" to byteArrayOf(8),"d/NefKon Versions/DSC.NEF/test.toml" to byteArrayOf(9),"d/NefKon Metadata/DSC.NEF.xmp" to byteArrayOf(10))
        val parsed=parseBundleZip(zip(files).inputStream()).single()
        check(parsed.favorite==true&&parsed.path=="d/DSC.NEF"&&parsed.recipeBytes!!.contentEquals(byteArrayOf(4)))
        check(parsed.maskAssets.keys==setOf(id)&&parsed.maskAssets[id]!!.contentEquals(assets))
        check(parsed.versions.single().first=="test"&&parsed.versions.single().second.contentEquals(byteArrayOf(9))&&parsed.xmpBytes!!.contentEquals(byteArrayOf(10)))
        val bad=JSONObject().put("version",2).put("photos",JSONArray().put(JSONObject()).put(JSONObject()).put(JSONObject()))
        check(runCatching{parseBundleZip(zip(mapOf("manifest.json" to bad.toString().toByteArray())).inputStream(),maxEntries=2)}.isFailure)
        return JSONObject().put("recipe_version_xmp_exact",true).put("direct_child_asset_exact",true).put("manifest_count_bounded",true)
    }
}