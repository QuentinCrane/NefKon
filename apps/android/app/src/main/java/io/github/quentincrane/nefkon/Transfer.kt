package io.github.quentincrane.nefkon

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.InputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipInputStream
import java.util.zip.ZipOutputStream

// Full Desktop v2 TOML recipe compatible with crates/core/src/recipe.rs.
internal fun Mark.recipeText(): String = recipe.toToml(rating = stars, label = label, protected = protected)

data class BundleImportReport(
    val imported: Int = 0,
    val versionsImported: Int = 0,
    val xmpImported: Int = 0,
    val skippedConflict: Int = 0,
    val skippedHashMismatch: Int = 0,
    val missingPhoto: Int = 0,
    val invalidEntries: Int = 0
) {
    fun summary(): String = buildList {
        add("已导入 $imported 份配方")
        if (versionsImported > 0) add("$versionsImported 个版本")
        if (xmpImported > 0) add("$xmpImported 份 XMP")
        if (skippedConflict > 0) add("冲突跳过 $skippedConflict")
        if (skippedHashMismatch > 0) add("原片校验不符 $skippedHashMismatch")
        if (missingPhoto > 0) add("当前目录未找到 $missingPhoto")
        if (invalidEntries > 0) add("无效条目 $invalidEntries")
    }.joinToString(" · ")
}

/** Pure parsed entry from a NefKon v2 handoff bundle manifest + zip contents. */
internal data class ParsedBundlePhoto(
    val path: String,
    val sha256: String,
    val favorite: Boolean?,
    val recipeBytes: ByteArray?,
    val versions: List<Pair<String, ByteArray>>,
    val xmpBytes: ByteArray?,
    val maskAssets:Map<String,ByteArray> = emptyMap()
)

internal fun parseBundleZip(input: InputStream, maxEntries: Int = 4096): List<ParsedBundlePhoto> {
    val files = HashMap<String, ByteArray>()
    var packageBytes=0L
    ZipInputStream(input.buffered()).use { zip ->
        var count = 0
        while (true) {
            val entry = zip.nextEntry ?: break
            count++
            if (count > maxEntries) error("配方包条目过多")
            val name = entry.name.replace('\\', '/').trimStart('/')
            if (!entry.isDirectory && name.split('/').none { it == ".." || it.isBlank() }) {
                val out = ByteArrayOutputStream()
                val buf = ByteArray(8192)
                var total = 0
                val limit = if (name == "manifest.json") 8 * 1024 * 1024 else if(name.endsWith(".nkmask")) MaskEnvelope.MAX_BYTES else 4 * 1024 * 1024
                while (true) {
                    val n = zip.read(buf)
                    if (n < 0) break
                    total += n
                    packageBytes+=n
                    require(packageBytes<=128L*1024*1024) { "Bundle exceeds memory budget" }
                    if (total > limit) error("配方包单文件超过上限：$name")
                    out.write(buf, 0, n)
                }
                check(files.put(name,out.toByteArray())==null) { "Duplicate bundle entry" }
            }
            zip.closeEntry()
        }
    }
    val manifestRaw = files["manifest.json"]?.toString(Charsets.UTF_8) ?: error("配方包缺少 manifest.json")
    val manifest = JSONObject(manifestRaw)
    val version = manifest.optInt("version", 0)
    check(version == 2) { "不支持的配方包版本：$version" }
    val arr = manifest.optJSONArray("photos") ?: return emptyList()
    return buildList {
        for (i in 0 until arr.length()) {
            val obj = arr.optJSONObject(i) ?: continue
            val relPath = obj.optString("path", "").replace('\\', '/').trimStart('/')
            val sha = obj.optString("sha256", "").lowercase()
            val fav = if (obj.has("favorite") && !obj.isNull("favorite")) obj.optBoolean("favorite") else null
            val recipePath = obj.optString("recipe", "")
            val recipeBytes = files[recipePath]
            val versions = mutableListOf<Pair<String, ByteArray>>()
            val verArr = obj.optJSONArray("versions")
            if (verArr != null) {
                for (vi in 0 until verArr.length()) {
                    val vp = verArr.optString(vi, "")
                    val vb = files[vp] ?: continue
                    val vName = vp.substringAfterLast('/').removeSuffix(".toml")
                    if (vName.isNotBlank()) versions += vName to vb
                }
            }
            val xmpPath = obj.optString("xmp", "")
            val xmpBytes = if (xmpPath.isNotEmpty()) files[xmpPath] else null
            val leaf=relPath.substringAfterLast('/')
            val parent=relPath.substringBeforeLast('/',"").let { if(it.isEmpty()) "" else "$it/" }
            val prefix=parent+"NefKon Masks/"+leaf+"/"
            val assets=files.filterKeys { it.startsWith(prefix) && it.removePrefix(prefix).matches(Regex("[0-9a-f]{64}\\.nkmask")) }
                .mapKeys { it.key.removePrefix(prefix).removeSuffix(".nkmask") }
            add(ParsedBundlePhoto(relPath, sha, fav, recipeBytes, versions, xmpBytes,assets))
        }
    }
}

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
            val versions=db.versions(p)
            val ids=(mark.recipe.maskStack.rasterIds+versions.flatMap { it.recipe.maskStack.rasterIds }).distinct()
            val maskPaths=JSONArray()
            for(id in ids){
                val path=p.folder+"NefKon Masks/"+p.name+"/"+id+".nkmask"
                zip.entry(path,db.maskBytes(hash,id))
                maskPaths.put(path)
            }
            zip.textEntry(recipePath, mark.recipeText())

            // Export saved named versions matching desktop NefKon Versions/<photo>/<version>.toml.
            val versionNames = JSONArray()
            for (ver in versions) {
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
                    .put("rating", mark.stars)
                    .put("label", mark.label)
                    .put("protected", mark.protected)
                    .put("favorite", mark.favorite)
                    .apply {
                        if (versionNames.length() > 0) put("versions", versionNames)
                        if(maskPaths.length()>0) put("masks",maskPaths)
                        if (xmpPath != null) put("xmp", xmpPath)
                    }
            )
        }
        zip.textEntry("manifest.json", JSONObject().put("version", 2).put("photos", entries).toString(2))
        zip.textEntry(
            "README.txt",
            "请解压至新的空目录，按 manifest.json 中的路径放入对应原片副本并核对 SHA-256。包含独立配方、具名版本、收藏状态与 XMP 记录，请勿覆盖已有桌面配方。"
        )
    }
    val expected = temp.inputStream().use { digest(it) }
    checkNotNull(resolver.openOutputStream(output, "wt")).use { out -> temp.inputStream().use { it.copyTo(out) } }
    check(resolver.openInputStream(output)?.use { digest(it) } == expected) { "项目包无法回读校验" }
}

/**
 * Bidirectional handoff: import a NefKon v2 handoff bundle ZIP into the currently
 * open Android library. Matches photos strictly by relative path + SHA-256 digest
 * and protects locally edited photos unless `overwriteLocal` is explicitly requested.
 */
fun importBundle(
    resolver: ContentResolver,
    db: Archive,
    studio: Studio,
    bundleUri: Uri,
    photos: List<Photo>,
    overwriteLocal: Boolean = false,
    progress: (Int, Int) -> Unit
): BundleImportReport {
    val entries = checkNotNull(resolver.openInputStream(bundleUri)).use { parseBundleZip(it) }
    val byPath = photos.associateBy { (it.folder + it.name).lowercase() }
    val byName = photos.groupBy { it.name.lowercase() }
    var imported = 0
    var versionsImported = 0
    var xmpImported = 0
    var skippedConflict = 0
    var skippedHashMismatch = 0
    var missingPhoto = 0
    var invalidEntries = 0

    entries.forEachIndexed { idx, entry ->
        progress(idx, entries.size)
        val candidate = byPath[entry.path.lowercase()]
            ?: byName[entry.path.substringAfterLast('/').lowercase()]?.singleOrNull()
        if (candidate == null) {
            missingPhoto++
            return@forEachIndexed
        }
        // Verify photo SHA-256 when manifest supplies one, preventing cross-card misapplication.
        if (entry.sha256.matches(Regex("[0-9a-f]{64}"))) {
            var knownHash = db.hash(candidate)
            if (knownHash.isBlank() || entry.maskAssets.isNotEmpty()) {
                knownHash = runCatching {
                    checkNotNull(resolver.openInputStream(studio.source(candidate))).use { digest(it) }
                }.getOrDefault("")
                val old=db.hash(candidate)
                if(old.isNotBlank() && old!=knownHash) {
                    skippedHashMismatch++
                    return@forEachIndexed
                }
                if (knownHash.length == 64) db.identify(candidate, knownHash)
            }
            if (knownHash.lowercase() != entry.sha256) {
                skippedHashMismatch++
                return@forEachIndexed
            }
        }
        val recipeBytes = entry.recipeBytes
        if (recipeBytes == null) {
            invalidEntries++
            return@forEachIndexed
        }
        val doc = DesktopRecipeImport.parse(recipeBytes.inputStream(), Native::normalizeRecipe)
        if (doc == null) {
            invalidEntries++
            return@forEachIndexed
        }
        val parsedVersions=entry.versions.mapNotNull { (name,bytes)->
            DesktopRecipeImport.parse(bytes.inputStream(),Native::normalizeRecipe)?.let { name to it.recipe }
        }
        val ids=(doc.recipe.maskStack.rasterIds+parsedVersions.flatMap{it.second.maskStack.rasterIds}).distinct()
        if(ids.isNotEmpty()) {
            val installed=runCatching {
                require(entry.sha256.matches(Regex("[0-9a-f]{64}")) && db.hash(candidate)==entry.sha256)
                var total=0L
                for(id in ids) {
                    val bytes=entry.maskAssets[id] ?: error("Missing AI mask asset")
                    total+=bytes.size
                    require(total<=64L*1024*1024)
                    db.installMaskAsset(candidate,entry.sha256,id,bytes)
                }
            }.isSuccess
            if(!installed){invalidEntries++;return@forEachIndexed}
        }
        if (!overwriteLocal && db.isLocallyChanged(candidate)) {
            skippedConflict++
        } else if (db.importDesktopRecipeIfUnchanged(candidate, doc, entry.favorite, overwriteLocal)) {
            imported++
        } else {
            skippedConflict++
        }
        for ((verName, vRecipe) in parsedVersions) {
            db.importDesktopVersionIfMissing(candidate, verName, vRecipe)
            versionsImported++
        }
        entry.xmpBytes?.let { rawXmp ->
            val fields = studio.parseXmpXml(rawXmp)
            if (fields != null) {
                db.importDesktopXmpIfEmpty(candidate, fields, overwriteLocal)
                xmpImported++
            }
        }
    }
    return BundleImportReport(
        imported = imported,
        versionsImported = versionsImported,
        xmpImported = xmpImported,
        skippedConflict = skippedConflict,
        skippedHashMismatch = skippedHashMismatch,
        missingPhoto = missingPhoto,
        invalidEntries = invalidEntries
    )
}

/**
 * Direct folder sidecar export: writes standard `NefKon Edits/`, `NefKon Versions/`,
 * `NefKon Metadata/` and `manifest.json` into a user-selected writable SAF directory
 * without touching original NEF/RAW files or clobbering existing recipes.
 */
fun exportSidecarFolder(
    resolver: ContentResolver,
    db: Archive,
    studio: Studio,
    treeUri: Uri,
    photos: List<Photo>,
    marks: Map<String, Mark>,
    progress: (Int) -> Unit
): Int {
    val rootId = DocumentsContract.getTreeDocumentId(treeUri)
    val dirCache = HashMap<String, String>()
    dirCache[""] = rootId

    fun findOrCreateDir(parentId: String, name: String): String {
        val cacheKey = "$parentId/$name"
        dirCache[cacheKey]?.let { return it }
        val children = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentId)
        resolver.query(children, arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE), null, null, null)?.use { c ->
            while (c.moveToNext()) {
                if (c.getString(2) == Document.MIME_TYPE_DIR && c.getString(1).equals(name, ignoreCase = true)) {
                    val found = c.getString(0)
                    dirCache[cacheKey] = found
                    return found
                }
            }
        }
        val parentUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, parentId)
        val created = checkNotNull(DocumentsContract.createDocument(resolver, parentUri, Document.MIME_TYPE_DIR, name)) {
            "无法创建目录 $name"
        }
        val createdId = DocumentsContract.getDocumentId(created)
        dirCache[cacheKey] = createdId
        return createdId
    }

    fun ensureSubpath(relativeDir: String): String {
        var cur = rootId
        for (part in relativeDir.split('/').filter { it.isNotBlank() && it != "." && it != ".." }) {
            cur = findOrCreateDir(cur, part)
        }
        return cur
    }

    fun writeDocument(dirId: String, mime: String, fileName: String, body: ByteArray) {
        val parentUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, dirId)
        val docUri = checkNotNull(DocumentsContract.createDocument(resolver, parentUri, mime, fileName)) {
            "无法写入 $fileName"
        }
        checkNotNull(resolver.openOutputStream(docUri, "wt")).use { it.write(body) }
    }

    fun writeMaskDocument(dirId:String,name:String,body:ByteArray){
        val children=DocumentsContract.buildChildDocumentsUriUsingTree(treeUri,dirId)
        resolver.query(children,arrayOf(Document.COLUMN_DOCUMENT_ID,Document.COLUMN_DISPLAY_NAME),null,null,null)?.use{c->
            while(c.moveToNext()){
                if(c.getString(1).equals(name,ignoreCase=true)){
                    val uri=DocumentsContract.buildDocumentUriUsingTree(treeUri,c.getString(0))
                    require(checkNotNull(resolver.openInputStream(uri)).use(MaskEnvelope::read).contentEquals(body)) { "Existing mask asset differs" }
                    return
                }
            }
        }
        val parent=DocumentsContract.buildDocumentUriUsingTree(treeUri,dirId)
        val uri=checkNotNull(DocumentsContract.createDocument(resolver,parent,"application/octet-stream",name))
        val actual=resolver.query(uri,arrayOf(Document.COLUMN_DISPLAY_NAME),null,null,null)?.use { if(it.moveToFirst()) it.getString(0) else null }
        require(actual==name) { "Mask export filename changed" }
        checkNotNull(resolver.openOutputStream(uri,"wt")).use { it.write(body) }
        require(checkNotNull(resolver.openInputStream(uri)).use(MaskEnvelope::read).contentEquals(body))
    }
    val manifestEntries = JSONArray()
    photos.forEachIndexed { idx, p ->
        progress(idx)
        val mark = marks.getValue(p.key)
        val hash = checkNotNull(resolver.openInputStream(studio.source(p))).use { digest(it) }
        val previous=db.hash(p)
        check(previous.isBlank() || previous==hash) { "Original changed" }
        db.identify(p, hash)
        val versions=db.versions(p)
        val maskPaths=JSONArray()
        for(id in (mark.recipe.maskStack.rasterIds+versions.flatMap{it.recipe.maskStack.rasterIds}).distinct()){
            val folder=p.folder+"NefKon Masks/"+p.name
            writeMaskDocument(ensureSubpath(folder),id+".nkmask",db.maskBytes(hash,id))
            maskPaths.put(folder+"/"+id+".nkmask")
        }

        val editsDir = ensureSubpath(p.folder + "NefKon Edits")
        writeDocument(editsDir, "application/toml", "${p.name}.toml", mark.recipeText().toByteArray(Charsets.UTF_8))

        val verNames = JSONArray()
        if (versions.isNotEmpty()) {
            val verDir = ensureSubpath(p.folder + "NefKon Versions/" + p.name)
            for (v in versions) {
                writeDocument(verDir, "application/toml", "${v.name}.toml", v.recipe.toToml().toByteArray(Charsets.UTF_8))
                verNames.put(p.folder + "NefKon Versions/" + p.name + "/" + v.name + ".toml")
            }
        }
        var xmpPath: String? = null
        if (mark.hasXmp) {
            val xmpVals = db.xmp(p)
            if (xmpVals.any { it.isNotEmpty() }) {
                val xml = Native.renderXmp(xmpVals.joinToString("\u001f").toByteArray(Charsets.UTF_8))
                if (xml != null && xml.isNotEmpty()) {
                    val xmpDir = ensureSubpath(p.folder + "NefKon Metadata")
                    writeDocument(xmpDir, "application/rdf+xml", "${p.name}.xmp", xml)
                    xmpPath = p.folder + "NefKon Metadata/" + p.name + ".xmp"
                }
            }
        }
        manifestEntries.put(
            JSONObject()
                .put("path", p.folder + p.name)
                .put("bytes", p.bytes)
                .put("sha256", hash)
                .put("recipe", p.folder + "NefKon Edits/" + p.name + ".toml")
                .put("favorite", mark.favorite)
                .apply {
                    if (verNames.length() > 0) put("versions", verNames)
                    if(maskPaths.length()>0) put("masks",maskPaths)
                    if (xmpPath != null) put("xmp", xmpPath)
                }
        )
    }
    writeDocument(
        rootId,
        "application/json",
        "manifest.json",
        JSONObject().put("version", 2).put("photos", manifestEntries).toString(2).toByteArray(Charsets.UTF_8)
    )
    return photos.size
}
