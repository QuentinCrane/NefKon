package io.github.quentincrane.nefkon

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.InputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

// Full Desktop v2 TOML recipe compatible with crates/core/src/recipe.rs.
internal fun Mark.recipeText(): String = recipe.toToml(rating = stars, label = label, protected = protected)

data class BundleImportReport(
    val imported:Int=0,val versionsImported:Int=0,val xmpImported:Int=0,
    val skippedConflict:Int=0,val skippedHashMismatch:Int=0,val missingPhoto:Int=0,val invalidEntries:Int=0,
    val unchanged:Int=0,val ambiguousPhoto:Int=0,val invalidSidecars:Int=0,val failedWrites:Int=0
) {
    fun summary():String=buildList {
        add("已导入 $imported 张配方")
        if(unchanged>0)add("已一致 $unchanged")
        if(versionsImported>0)add("$versionsImported 个新版本")
        if(xmpImported>0)add("$xmpImported 份 XMP")
        if(skippedConflict>0)add("冲突保留 $skippedConflict")
        if(skippedHashMismatch>0)add("原片校验不符 $skippedHashMismatch")
        if(missingPhoto>0)add("当前目录未找到 $missingPhoto")
        if(ambiguousPhoto>0)add("重名或重复目标 $ambiguousPhoto")
        if(invalidEntries>0)add("无效条目 $invalidEntries")
        if(invalidSidecars>0)add("未导入附属项 $invalidSidecars")
        if(failedWrites>0)add("读取或写入失败 $failedWrites")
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

internal fun parseBundleZip(input: InputStream, maxEntries: Int = MAX_BUNDLE_ENTRIES,checkActive:()->Unit={}): List<ParsedBundlePhoto> {
    val files=readBundleZipEntries(input,maxEntries,checkActive=checkActive)
    val manifestRaw = files["manifest.json"]?.toString(Charsets.UTF_8) ?: error("配方包缺少 manifest.json")
    val manifest = JSONObject(manifestRaw)
    val version = manifest.optInt("version", 0)
    check(version == 2) { "不支持的配方包版本：$version" }
    val arr = manifest.optJSONArray("photos") ?: return emptyList()
    require(arr.length()<=maxEntries){"配方包照片条目过多"}
    val maskIndex=BundleMaskIndex(files)
    return buildList {
        for (i in 0 until arr.length()) {
            checkActive()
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
            val assets=maskIndex.assets(prefix)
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
    checkActive:()->Unit={},
    publishing:()->Unit={},
    progress: (Int) -> Unit
) {
    require(photos.size<=MAX_BUNDLE_ENTRIES-2){"配方包照片过多，请分批导出"}
    val paths = hashSetOf<String>()
    val entries = JSONArray()
    val budget=BundleWriteBudget()
    fun ZipOutputStream.entry(path: String, body: ByteArray) {
        checkActive()
        budget.add(path,body.size)
        require(paths.add(path.lowercase())) { "存在同名文件，请按来源分别打包" }
        putNextEntry(ZipEntry(path))
        write(body)
        closeEntry()
        checkActive()
    }
    fun ZipOutputStream.textEntry(path: String, body: String) = entry(path, body.toByteArray(Charsets.UTF_8))

    ZipOutputStream(temp.outputStream().buffered()).use { zip ->
        photos.forEachIndexed { i, p ->
            checkActive();progress(i)
            val relative = p.folder + p.name
            check(
                relative.split('/').all { part ->
                    part.isNotBlank() && part != ".." && part != "." &&
                        part.none { it < ' ' || it in "\\:*?\"<>|" }
                }
            ) { "文件名无法用于桌面系统" }
            val hash = checkNotNull(resolver.openInputStream(studio.source(p))).use { digest(it,checkActive=checkActive) }
            val old = db.hash(p)
            check(old.isBlank() || old.equals(hash,ignoreCase=true)) { "原片已变化，未导出记录" }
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
    checkActive()
    publishing()
    publishVerifiedBundle(temp,{resolver.openOutputStream(output,"wt")},{resolver.openInputStream(output)},checkActive)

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
    checkActive:()->Unit={},
    progress: (Int, Int) -> Unit
): BundleImportReport {
    val entries=checkNotNull(resolver.openInputStream(bundleUri)).use{parseBundleZip(it,checkActive=checkActive)}
    val destination=HandoffDestinationIndex(photos.map{HandoffCandidate(it.key,it.folder+it.name,it.name,it)})
    val matches=destination.matchAll(entries.map{it.path})
    var imported=0;var unchanged=0;var versionsImported=0;var xmpImported=0
    var skippedConflict=0;var skippedHashMismatch=0;var missingPhoto=0;var ambiguousPhoto=0
    var invalidEntries=0;var invalidSidecars=0;var failedWrites=0

    entries.forEachIndexed{idx,entry->
        checkActive();progress(idx,entries.size)
        val candidate=when(val match=matches[idx]){
            HandoffMatch.InvalidPath->{invalidEntries++;return@forEachIndexed}
            HandoffMatch.Missing->{missingPhoto++;return@forEachIndexed}
            HandoffMatch.Ambiguous->{ambiguousPhoto++;return@forEachIndexed}
            is HandoffMatch.Found->match.candidate.value
        }
        // v2 always authors an actual source SHA. Invalid/missing SHA must not enable a path-only write.
        if(!validHandoffSha(entry.sha256)){invalidEntries++;return@forEachIndexed}
        val recipeBytes=entry.recipeBytes
        if(recipeBytes==null){invalidEntries++;return@forEachIndexed}
        val doc=try{DesktopRecipeImport.parse(recipeBytes.inputStream(),Native::normalizeRecipe,checkActive)}
            catch(e:kotlinx.coroutines.CancellationException){throw e}catch(_:Exception){null}
        if(doc==null){invalidEntries++;return@forEachIndexed}
        val proof=try{
            verifyHandoffSource(entry.sha256,db.hash(candidate)){
                try{checkNotNull(resolver.openInputStream(studio.source(candidate))).use{digest(it,checkActive=checkActive)}}
                catch(e:kotlinx.coroutines.CancellationException){throw e}catch(_:Exception){""}
            }
        }catch(e:kotlinx.coroutines.CancellationException){throw e}catch(_:Exception){failedWrites++;return@forEachIndexed}
        checkActive()
        if(proof!=HandoffProof.Verified){skippedHashMismatch++;return@forEachIndexed}
        // The DB may have been changed while its actual source was read; accept only the same identity.
        val accepted=try{db.acceptVerifiedHandoffHash(candidate,entry.sha256)}catch(e:kotlinx.coroutines.CancellationException){throw e}catch(_:Exception){failedWrites++;return@forEachIndexed}
        if(!accepted){skippedHashMismatch++;return@forEachIndexed}

        val parsedVersions=entry.versions.mapNotNull{(name,bytes)->
            checkActive()
            val clean=cleanDesktopVersionName(name)
            val version=if(clean==null)null else try{DesktopRecipeImport.parse(bytes.inputStream(),Native::normalizeRecipe,checkActive)}
                catch(e:kotlinx.coroutines.CancellationException){throw e}catch(_:Exception){null}
            if(clean==null||version==null){invalidSidecars++;null}else clean to version.recipe
        }
        val ids=(doc.recipe.maskStack.rasterIds+parsedVersions.flatMap{it.second.maskStack.rasterIds}).distinct()
        if(ids.isNotEmpty()){
            val installed=try{
                check(db.hash(candidate)==entry.sha256)
                var total=0L
                for(id in ids){
                    checkActive()
                    val bytes=entry.maskAssets[id]?:error("Missing AI mask asset")
                    total+=bytes.size;require(total<=64L*1024*1024)
                    db.installMaskAsset(candidate,entry.sha256,id,bytes)
                }
                true
            }catch(e:kotlinx.coroutines.CancellationException){throw e}catch(_:Exception){false}
            if(!installed){invalidEntries++;return@forEachIndexed}
        }
        checkActive()
        val disposition=try{db.importDesktopRecipeIfUnchanged(candidate,doc,entry.favorite,overwriteLocal,expectedHash=entry.sha256)}
            catch(e:kotlinx.coroutines.CancellationException){throw e}catch(_:HandoffIdentityChanged){skippedHashMismatch++;return@forEachIndexed}catch(_:Exception){failedWrites++;return@forEachIndexed}
        when(disposition){
            DesktopImportDisposition.Applied->imported++
            DesktopImportDisposition.Unchanged->unchanged++
            DesktopImportDisposition.Conflict->skippedConflict++
        }
        for((name,version) in parsedVersions){
            checkActive()
            try{if(db.importDesktopVersionIfMissing(candidate,name,version,expectedHash=entry.sha256))versionsImported++}
            catch(e:kotlinx.coroutines.CancellationException){throw e}catch(_:HandoffIdentityChanged){skippedHashMismatch++;return@forEachIndexed}catch(_:Exception){failedWrites++}
        }
        entry.xmpBytes?.let{raw->
            checkActive()
            val fields=try{studio.parseXmpXml(raw)}catch(e:kotlinx.coroutines.CancellationException){throw e}catch(_:Exception){null}
            if(fields==null)invalidSidecars++ else try{
                if(db.importDesktopXmpIfEmpty(candidate,fields,overwriteLocal,expectedHash=entry.sha256))xmpImported++
            }catch(e:kotlinx.coroutines.CancellationException){throw e}catch(_:LocalXmpStorage.Invalid){invalidSidecars++}catch(_:HandoffIdentityChanged){skippedHashMismatch++}catch(_:Exception){failedWrites++}
        }
    }
    return BundleImportReport(imported=imported,versionsImported=versionsImported,xmpImported=xmpImported,
        skippedConflict=skippedConflict,skippedHashMismatch=skippedHashMismatch,missingPhoto=missingPhoto,invalidEntries=invalidEntries,
        unchanged=unchanged,ambiguousPhoto=ambiguousPhoto,invalidSidecars=invalidSidecars,failedWrites=failedWrites)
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
