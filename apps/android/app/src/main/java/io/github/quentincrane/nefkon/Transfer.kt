package io.github.quentincrane.nefkon

import android.content.ContentResolver
import android.net.Uri
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

// Full Desktop v2 TOML recipe compatible with crates/core/src/recipe.rs.
internal fun Mark.recipeText(): String = recipe.toToml(rating = stars, label = label, protected = protected)

fun bundle(
    resolver: ContentResolver,
    db: Archive,
    studio: Studio,
    temp: File,
    output: Uri,
    photos: List<Photo>,
    marks: Map<String, Mark>,
    progress: (Int) -> Unit
) {
    val paths = hashSetOf<String>()
    val entries = JSONArray()
    fun ZipOutputStream.entry(path: String, body: ByteArray) {
        require(paths.add(path.lowercase())) { "存在同名文件，请按来源分别打包" }
        putNextEntry(ZipEntry(path))
        write(body)
        closeEntry()
    }
    fun ZipOutputStream.textEntry(path: String, body: String) = entry(path, body.toByteArray(Charsets.UTF_8))

    ZipOutputStream(temp.outputStream().buffered()).use { zip ->
        photos.forEachIndexed { i, p ->
            progress(i)
            val relative = p.folder + p.name
            check(
                relative.split('/').all { part ->
                    part.isNotBlank() && part != ".." && part != "." &&
                        part.none { it < ' ' || it in "\\:*?\"<>|" }
                }
            ) { "文件名无法用于桌面系统" }
            val hash = checkNotNull(resolver.openInputStream(studio.source(p))).use { digest(it) }
            val old = db.hash(p)
            check(old.isBlank() || old == hash) { "原片已变化，未导出记录" }
            db.identify(p, hash)
            val mark = marks.getValue(p.key)
            val recipePath = p.folder + "NefKon Edits/" + p.name + ".toml"
            zip.textEntry(recipePath, mark.recipeText())

            // Export saved named versions matching desktop NefKon Versions/<photo>/<version>.toml.
            val versionNames = JSONArray()
            for (ver in db.versions(p)) {
                val verPath = p.folder + "NefKon Versions/" + p.name + "/" + ver.name + ".toml"
                zip.textEntry(verPath, ver.recipe.toToml())
                versionNames.put(verPath)
            }

            // Export saved XMP/IPTC metadata matching desktop NefKon Metadata/<photo>.xmp.
            var xmpPath: String? = null
            if (mark.hasXmp) {
                val xmpVals = db.xmp(p)
                if (xmpVals.any { it.isNotEmpty() }) {
                    val xml = Native.renderXmp(xmpVals.joinToString("\u001f").toByteArray(Charsets.UTF_8))
                    if (xml != null && xml.isNotEmpty()) {
                        val path = p.folder + "NefKon Metadata/" + p.name + ".xmp"
                        zip.entry(path, xml)
                        xmpPath = path
                    }
                }
            }

            entries.put(
                JSONObject()
                    .put("path", relative)
                    .put("bytes", p.bytes)
                    .put("sha256", hash)
                    .put("recipe", recipePath)
                    .apply {
                        if (versionNames.length() > 0) put("versions", versionNames)
                        if (xmpPath != null) put("xmp", xmpPath)
                    }
            )
        }
        zip.textEntry("manifest.json", JSONObject().put("version", 2).put("photos", entries).toString(2))
        zip.textEntry(
            "README.txt",
            "请解压至新的空目录，按 manifest.json 中的路径放入对应原片副本并核对 SHA-256。包含独立配方、具名版本与 XMP 记录，请勿覆盖已有桌面配方。"
        )
    }
    val expected = temp.inputStream().use { digest(it) }
    checkNotNull(resolver.openOutputStream(output, "wt")).use { out -> temp.inputStream().use { it.copyTo(out) } }
    check(resolver.openInputStream(output)?.use { digest(it) } == expected) { "项目包无法回读校验" }
}
