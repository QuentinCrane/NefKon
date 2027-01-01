package io.github.quentincrane.nefkon

import android.app.Application
import android.content.ContentValues
import android.database.Cursor
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import android.net.Uri
import java.util.UUID

data class Photo(val uri: Uri, val name: String, val revision: String, val folder: String) {
    val key = "$uri|$revision"
    val ext = name.substringAfterLast('.', "").lowercase()
    val raw = ext == "nef" || ext == "nrw"
    val jpeg = ext == "jpg" || ext == "jpeg"
    val tiff = ext == "tif" || ext == "tiff"
    val png = ext == "png"
    val extension = if (ext.isNotEmpty()) ".$ext" else ".jpg"
    val bytes = revision.substringBefore('|').toLongOrNull() ?: 0
    val modifiedMs = SourceRevision.modified(revision)
}

data class Mark(
    val stars: Int = 0,
    val label: Int = 0,
    val protected: Boolean = false,
    val favorite: Boolean = false,
    val recipe: Recipe = Recipe(),
    val edited: Boolean = false,
    val offline: Boolean = false,
    val hasXmp: Boolean = false
)

/** A single deeply read-only default per shelf, shared only by unedited photo marks.
 * Recipe editing uses copy-on-write. Unmodifiable lists prevent accidental casts
 * from changing another photo's defaults, including the nested curve lists.
 */
internal fun shelfDefaultRecipe(): Recipe {
    fun <T> readOnly(values: List<T>): List<T> = java.util.Collections.unmodifiableList(ArrayList(values))
    val r = Recipe()
    return r.copy(
        lch = readOnly(r.lch),
        perspective = readOnly(r.perspective),
        levels = readOnly(r.levels),
        toneEnds = readOnly(r.toneEnds),
        curves = readOnly(r.curves.map { readOnly(it) }),
        freeCurves = readOnly(r.freeCurves.map { it.copy(nodes = readOnly(it.nodes)) }),
        crop = readOnly(r.crop),
        local = readOnly(r.local),
        patches = readOnly(r.patches)
    )
}

data class ExportOptions(
    val format: Int = 0,       // 0=JPEG, 1=TIFF16 LZW, 2=TIFF8 LZW, 3=TIFF16 raw, 4=TIFF8 raw
    val quality: Int = 95,     // 1..100 for JPEG
    val limitEdge: Int = 0,    // 0 = original size
    val shortEdge: Boolean = false,
    val keepExif: Boolean = true,
    val embedXmp: Boolean = true,
    val naming: Int = 0,       // 0=stem_export, 1=stem_NK_id, 2=stem
    val prefix: String = "",
    val suffix: String = "",
    val developMode: DevelopMode = DevelopMode.Independent,
    val colorSpace: Int = 0,   // 0=sRGB, 1=Display P3, 2=Adobe RGB, 3=Custom ICC
    val embedIcc: Boolean = true,
    val iccUri: String = "",
    val iccSha256: String = ""
) {
    val isTiff get() = format in 1..4
    val extension get() = if (isTiff) ".tif" else ".jpg"
    val mimeType get() = if (isTiff) "image/tiff" else "image/jpeg"
    val outputColorSpace get() = OutputColorSpace.fromWire(colorSpace)

    fun encode(forceColorFields:Boolean=false): String {
        val base = mutableListOf(
            format, quality.coerceIn(1, 100), limitEdge.coerceAtLeast(0),
            if (shortEdge) 1 else 0, if (keepExif) 1 else 0, if (embedXmp) 1 else 0,
            naming, prefix.replace("\t", ""), suffix.replace("\t", ""), developMode.wire
        )
        if (forceColorFields || colorSpace != 0 || !embedIcc || iccUri.isNotEmpty() || iccSha256.isNotEmpty()) {
            base += colorSpace.coerceIn(0, 3)
            base += if (embedIcc) 1 else 0
            base += iccUri.replace("\t", "")
            base += iccSha256.replace("\t", "")
        }
        return base.joinToString("\t")
    }

    companion object {
        fun parse(raw: String?, legacyKind: String): ExportOptions {
            if (raw.isNullOrBlank()) {
                return ExportOptions(
                    limitEdge = if (legacyKind == "share") 2048 else 0,
                    keepExif = false,
                    embedXmp = false,
                    naming = 1
                )
            }
            val p = raw.split("\t")
            return ExportOptions(
                format = p.getOrNull(0)?.toIntOrNull() ?: 0,
                quality = (p.getOrNull(1)?.toIntOrNull() ?: 95).coerceIn(1, 100),
                limitEdge = (p.getOrNull(2)?.toIntOrNull() ?: 0).coerceAtLeast(0),
                shortEdge = p.getOrNull(3) == "1",
                keepExif = p.getOrNull(4) != "0",
                embedXmp = p.getOrNull(5) != "0",
                naming = p.getOrNull(6)?.toIntOrNull() ?: 0,
                prefix = p.getOrNull(7) ?: "",
                suffix = p.getOrNull(8) ?: "",
                developMode = DevelopMode.fromWire(p.getOrNull(9)?.toIntOrNull()),
                colorSpace = (p.getOrNull(10)?.toIntOrNull() ?: 0).coerceIn(0, 3),
                embedIcc = p.getOrNull(11) != "0",
                iccUri = p.getOrNull(12) ?: "",
                iccSha256 = p.getOrNull(13) ?: ""
            )
        }
    }
}

data class Work(
    val id: String,
    val photo: Photo,
    val kind: String,
    val edit: Recipe,
    val options: ExportOptions = ExportOptions(),
    val error: String = "",
    val xmpSnapshot:String?=null,
    val xmpSnapshotError:String?=null
)

data class NamedVersion(val name: String, val recipe: Recipe, val created: Long)
data class Shelf(val photos: List<Photo>, val marks: Map<String, Mark>)

/** Read the same normalized XMP fields for editor and queued snapshot;
 * use the current transaction connection rather than a second database. */
internal fun readPhotoXmp(db:SQLiteDatabase,key:String):List<String> {
    val raw=db.rawQuery("SELECT xmp FROM photos WHERE k=?",arrayOf(key)).use{
        if(it.moveToFirst() && !it.isNull(0))it.getString(0) else null
    } ?: return List(xmpFieldLabels.size){""}
    val parts=raw.split('\u001f')
    return List(xmpFieldLabels.size){parts.getOrElse(it){""}}
}

internal fun snapshotQueuedXmp(db:SQLiteDatabase,key:String,baseOptions:String):String=
    QueuedXmpSnapshot.append(baseOptions,QueuedXmpSnapshot.capture(readPhotoXmp(db,key)))

internal sealed interface RecipeColumnWrite {
    data object Preserve:RecipeColumnWrite
    data class Replace(val encoded:String?):RecipeColumnWrite
}
/** Review updates leave the original recipe bytes absent from the SQL UPDATE. */
internal fun writeMarkColumns(db:SQLiteDatabase,key:String,mark:Mark,recipe:RecipeColumnWrite){
    check(db.update("photos",ContentValues().apply{
        put("stars",mark.stars);put("label",mark.label)
        put("protected",if(mark.protected)1 else 0)
        put("favorite",if(mark.favorite)1 else 0)
        if(recipe is RecipeColumnWrite.Replace)put("recipe",recipe.encoded)
        put("changed",1)
    },"k=?",arrayOf(key))==1)
}

/** Only automatic discovery columns may change; authored values and the original tree stay intact. */
internal fun indexPhotoRow(db: SQLiteDatabase, tree: String, p: Photo, legacyStars: Int, upsert: Boolean) {
    val values = arrayOf<Any>(p.key,p.uri.toString(),p.name,p.revision,p.folder,tree,legacyStars)
    if(upsert) db.execSQL(GalleryIndexSql.upsert,values)
    else {
        db.execSQL(GalleryIndexSql.insert,values)
        db.execSQL(GalleryIndexSql.update,arrayOf(p.name,p.folder,p.key,p.name,p.folder))
    }
}

/** Called within the archive transaction on its owning SQLite connection. The temporary key table
 * avoids a variable-count limit and updates only rows whose visibility actually changes. */
internal fun finishPhotoIndex(db: SQLiteDatabase, tree: String, seen: Sequence<String>, checkActive:()->Unit={}) {
    check(db.inTransaction())
    checkActive()
    db.execSQL(GalleryIndexSql.createSeen)
    db.execSQL(GalleryIndexSql.emptySeen)
    db.compileStatement(GalleryIndexSql.insertSeen).use { stmt ->
        for ((i,key) in seen.withIndex()) {
            if(i%128==0)checkActive()
            stmt.bindString(1,key)
            stmt.executeInsert()
        }
    }
    checkActive()
    db.execSQL(GalleryIndexSql.hideMissing,arrayOf(tree))
    checkActive()
    db.execSQL(GalleryIndexSql.reactivateSeen)
    db.execSQL(GalleryIndexSql.dropSeen)
    checkActive()
}

class Archive(app: Application) : SQLiteOpenHelper(app, "library.db", null, 3) {
    private val legacy = app.getSharedPreferences("album", 0)
    private val maskAssets = MaskAssetStore(java.io.File(app.filesDir,"mask-assets"))
    internal fun maskDirectory(sourceHash:String):java.io.File = maskAssets.directory(sourceHash)
    internal fun maskBytes(sourceHash:String,assetId:String):ByteArray = maskAssets.bytes(sourceHash,assetId)
    internal fun installMaskAsset(p:Photo,sourceSha:String,assetId:String,bytes:ByteArray){
        check(hash(p)==sourceSha) { "Mask source changed" }
        maskAssets.install(sourceSha,assetId,bytes)
    }
    private fun verifyMaskReferences(p:Photo,recipe:Recipe) {
        if(recipe.maskStack.rasterIds.isNotEmpty()) maskAssets.checkReferences(hash(p),recipe)
    }

    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL(
            """CREATE TABLE photos(k TEXT PRIMARY KEY, uri TEXT, name TEXT, revision TEXT,
            folder TEXT, tree TEXT, stars INTEGER DEFAULT 0, label INTEGER DEFAULT 0,
            protected INTEGER DEFAULT 0, favorite INTEGER DEFAULT 0, recipe TEXT, xmp TEXT,
            hash TEXT DEFAULT '', visible INTEGER DEFAULT 1, changed INTEGER DEFAULT 0)"""
        )
        db.execSQL("CREATE INDEX by_tree ON photos(tree, visible)")
        db.execSQL(
            """CREATE TABLE tasks(id TEXT PRIMARY KEY, k TEXT, kind TEXT, recipe TEXT,
            options TEXT DEFAULT '', output TEXT, error TEXT)"""
        )
        db.execSQL(
            """CREATE TABLE versions(k TEXT, name TEXT, recipe TEXT, created INTEGER,
            PRIMARY KEY(k, name))"""
        )
        db.execSQL(
            """CREATE TABLE presets(name TEXT PRIMARY KEY, category TEXT DEFAULT '自定义',
            recipe TEXT, fields_mask INTEGER DEFAULT 103, created INTEGER)"""
        )
    }

    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) {
        if (oldVersion < 2) {
            db.execSQL("ALTER TABLE photos ADD COLUMN protected INTEGER DEFAULT 0")
            db.execSQL("ALTER TABLE photos ADD COLUMN xmp TEXT")
            db.execSQL("ALTER TABLE tasks ADD COLUMN options TEXT DEFAULT ''")
            db.execSQL(
                """CREATE TABLE IF NOT EXISTS versions(k TEXT, name TEXT, recipe TEXT, created INTEGER,
                PRIMARY KEY(k, name))"""
            )
        }
        if (oldVersion < 3) {
            db.execSQL("ALTER TABLE photos ADD COLUMN favorite INTEGER DEFAULT 0")
            db.execSQL(
                """CREATE TABLE IF NOT EXISTS presets(name TEXT PRIMARY KEY, category TEXT DEFAULT '自定义',
                recipe TEXT, fields_mask INTEGER DEFAULT 103, created INTEGER)"""
            )
        }
    }

    private fun <T> transaction(block: (SQLiteDatabase) -> T): T {
        val db = writableDatabase
        db.beginTransaction()
        try {
            val result = block(db)
            db.setTransactionSuccessful()
            return result
        } finally {
            db.endTransaction()
        }
    }

    private var galleryUpsertAvailable: Boolean? = null

    fun index(tree: String, batch: List<Photo>, checkActive:()->Unit={}) = transaction { db ->
        checkActive()
        val upsert = galleryUpsertAvailable ?: db.rawQuery("SELECT sqlite_version()",null).use {
            (it.moveToFirst() && GalleryIndexSql.supportsUpsert(it.getString(0))).also { supported ->
                galleryUpsertAvailable = supported
            }
        }
        for ((i,p) in batch.withIndex()) {
            if(i%64==0)checkActive()
            indexPhotoRow(db, tree, p, legacy.getInt(p.key, 0), upsert)
        }
        checkActive()
    }

    /**
     * Import desktop `NefKon Edits` TOML sidecars read-only when the photo has not been locally
     * modified on Android (`changed = 0`). Updating on rescan allows desktop -> Android round-trips
     * to reflect subsequent desktop edits without overwriting local Android work.
     */
    fun importDesktopRecipeIfUnchanged(
        p: Photo,
        doc: ParsedRecipeDoc,
        favorite: Boolean? = null,
        overwriteLocal: Boolean = false
    ): Boolean = transaction { db ->
        verifyMaskReferences(p,doc.recipe)
        val edited = doc.recipe != Recipe()
        val guard = if (overwriteLocal) "" else "AND changed=0"
        if (favorite != null) {
            db.execSQL(
                """UPDATE photos SET stars=?, label=?, protected=?, favorite=?, recipe=?
                   WHERE k=? $guard""",
                arrayOf<Any?>(
                    doc.rating,
                    doc.label,
                    if (doc.protected) 1 else 0,
                    if (favorite) 1 else 0,
                    if (edited) doc.recipe.encode() else null,
                    p.key
                )
            )
        } else {
            db.execSQL(
                """UPDATE photos SET stars=?, label=?, protected=?, recipe=?
                   WHERE k=? $guard""",
                arrayOf<Any?>(
                    doc.rating,
                    doc.label,
                    if (doc.protected) 1 else 0,
                    if (edited) doc.recipe.encode() else null,
                    p.key
                )
            )
        }
        db.rawQuery("SELECT changes()", null).use { c -> c.moveToFirst() && c.getInt(0) > 0 }
    }

    fun isLocallyChanged(p: Photo): Boolean =
        readableDatabase.rawQuery("SELECT changed FROM photos WHERE k=?", arrayOf(p.key))
            .use { it.moveToFirst() && it.getInt(0) != 0 }

    fun importDesktopVersionIfMissing(p: Photo, name: String, recipe: Recipe) {
        verifyMaskReferences(p,recipe)
        val clean = name.trim()
        if (clean.isEmpty() || clean.length > 150 || clean.any { it in "/\\:*?\"<>|" }) return
        writableDatabase.execSQL(
            "INSERT OR IGNORE INTO versions(k, name, recipe, created) VALUES(?,?,?,?)",
            arrayOf<Any>(p.key, clean, recipe.encode(), System.currentTimeMillis())
        )
    }

    fun importDesktopXmpIfEmpty(p: Photo, values: List<String>, overwriteLocal: Boolean = false) {
        val normalized = List(xmpFieldLabels.size) { values.getOrElse(it) { "" } }
        if (normalized.none { it.isNotEmpty() }) return
        val encoded = normalized.joinToString("\u001f")
        if (overwriteLocal) {
            writableDatabase.execSQL("UPDATE photos SET xmp=? WHERE k=?", arrayOf<Any>(encoded, p.key))
        } else {
            writableDatabase.execSQL(
                "UPDATE photos SET xmp=? WHERE k=? AND (xmp IS NULL OR xmp='') AND changed=0",
                arrayOf<Any>(encoded, p.key)
            )
        }
    }

    fun finish(tree: String, photos: List<Photo>, checkActive:()->Unit={}) = transaction { db ->
        finishPhotoIndex(db, tree, photos.asSequence().map { it.key },checkActive)
    }

    private fun Cursor.photo() = Photo(Uri.parse(getString(0)), getString(1), getString(2), getString(3))

    fun shelf(tree: String?, studio: Studio, keys: Collection<String>? = null, checkActive:()->Unit={}): Shelf {
        checkActive()
        val items = mutableListOf<Photo>()
        val marks = mutableMapOf<String, Mark>()
        val defaultRecipe = shelfDefaultRecipe()
        val selection = shelfSelection(tree, keys)
        readableDatabase.rawQuery(
            """SELECT uri,name,revision,folder,stars,label,protected,favorite,recipe,hash,xmp FROM photos
               WHERE ${selection.where} ORDER BY folder,name COLLATE NOCASE""",
            selection.args.toTypedArray()
        ).use { c ->
            var scanned=0
            while (c.moveToNext()) {
                if(scanned++%128==0)checkActive()
                val p = c.photo()
                // Cached automatic directory results may predate dotfile filtering. Keep offline/explicit shelf data intact.
                if(tree!=null && !GalleryVisibility.automaticPath(p.name,p.folder))continue
                val offline = studio.offline(p, c.getString(9))
                if (tree == null && !offline) continue
                items += p
                val rawRecipe = c.getString(8)
                val parsed = rawRecipe?.let { runCatching { Recipe.parse(it) }.getOrNull() } ?: defaultRecipe
                val hasXmp = !c.isNull(10) && c.getString(10).split('\u001f').any { it.isNotEmpty() }
                marks[p.key] = Mark(
                    stars = c.getInt(4),
                    label = c.getInt(5),
                    protected = c.getInt(6) != 0,
                    favorite = c.getInt(7) != 0,
                    recipe = parsed,
                    edited = rawRecipe != null && parsed != defaultRecipe,
                    offline = offline,
                    hasXmp = hasXmp
                )
            }
        }
        checkActive()
        return Shelf(items, marks)
    }

    fun save(p:Photo,mark:Mark,encodeRecipe:(Recipe)->String={it.encode()}) {
        // All actual authored recipe changes retain source-bound validation.
        verifyMaskReferences(p,mark.recipe)
        writeMarkColumns(writableDatabase,p.key,mark,RecipeColumnWrite.Replace(
            if(mark.edited)encodeRecipe(mark.recipe) else null
        ))
    }

    internal fun saveReview(p:Photo,mark:Mark) =
        writeMarkColumns(writableDatabase,p.key,mark,RecipeColumnWrite.Preserve)

    fun xmp(p: Photo): List<String> = readPhotoXmp(readableDatabase,p.key)

    fun saveXmp(p: Photo, values: List<String>) {
        val normalized = List(xmpFieldLabels.size) { values.getOrElse(it) { "" } }
        val encoded = if (normalized.any { it.isNotEmpty() }) normalized.joinToString("\u001f") else null
        writableDatabase.update(
            "photos",
            ContentValues().apply {
                put("xmp", encoded)
                put("changed", 1)
            },
            "k=?",
            arrayOf(p.key)
        )
    }

    fun versions(p: Photo): List<NamedVersion> = buildList {
        readableDatabase.rawQuery(
            "SELECT name, recipe, created FROM versions WHERE k=? ORDER BY created DESC, name COLLATE NOCASE",
            arrayOf(p.key)
        ).use { c ->
            while (c.moveToNext()) {
                val recipe = runCatching { Recipe.parse(c.getString(1)) }.getOrNull() ?: continue
                add(NamedVersion(c.getString(0), recipe, c.getLong(2)))
            }
        }
    }

    fun saveVersion(p: Photo, name: String, recipe: Recipe) {
        verifyMaskReferences(p,recipe)
        val clean = name.trim()
        require(clean.isNotEmpty() && clean.length <= 150 && clean.none { it in "/\\:*?\"<>|" }) {
            "版本名称无效"
        }
        writableDatabase.insertOrThrow(
            "versions",
            null,
            ContentValues().apply {
                put("k", p.key)
                put("name", clean)
                put("recipe", recipe.encode())
                put("created", System.currentTimeMillis())
            }
        )
    }

    fun renameVersion(p: Photo, oldName: String, newName: String) {
        val clean = newName.trim()
        require(clean.isNotEmpty() && clean.length <= 150 && clean.none { it in "/\\:*?\"<>|" }) {
            "版本名称无效"
        }
        check(
            writableDatabase.update(
                "versions",
                ContentValues().apply { put("name", clean) },
                "k=? AND name=?",
                arrayOf(p.key, oldName)
            ) == 1
        )
    }

    fun deleteVersion(p: Photo, name: String) {
        writableDatabase.delete("versions", "k=? AND name=?", arrayOf(p.key, name))
    }

    // User adjustment presets (portable v2 TOML + PasteFields bitmask).
    fun presets(): List<AdjustmentPreset> = buildList {
        readableDatabase.rawQuery(
            "SELECT name, category, recipe, fields_mask, created FROM presets ORDER BY created DESC, name COLLATE NOCASE",
            null
        ).use { c ->
            while (c.moveToNext()) {
                val recipe = runCatching { Recipe.parse(c.getString(2)) }.getOrNull() ?: continue
                add(
                    AdjustmentPreset(
                        name = c.getString(0),
                        category = c.getString(1).ifBlank { "自定义" },
                        recipe = recipe,
                        fields = decodePasteFieldsMask(c.getInt(3)),
                        builtin = false,
                        createdMs = c.getLong(4),
                        sourceRaw = decodePresetSourceRaw(c.getInt(3))
                    )
                )
            }
        }
    }

    fun savePreset(name: String, category: String, recipe: Recipe, fields: PasteFields,replaceExisting:Boolean=false,sourceRaw:Boolean?=null) {
        require(!fields.local || recipe.maskStack.rasterIds.isEmpty()) { "AI masks belong to their original photo" }
        val clean = name.trim()
        require(clean.isNotEmpty() && clean.length <= 80 && clean.none { it in "/\\:*?\"<>|" }) {
            "预设名称无效"
        }
        require(fields.any()) { "请至少选择一个调整模块" }
        writePresetRow(writableDatabase,
            ContentValues().apply {
                put("name", clean)
                put("category", category.trim().ifEmpty { "自定义" }.take(24))
                put("recipe", recipe.copy(maskStack=if(recipe.maskStack.rasterIds.isEmpty()) recipe.maskStack else DesktopMaskStack()).encode())
                put("fields_mask", fields.encodeMask() or presetDomainBits(sourceRaw))
                put("created", System.currentTimeMillis())
            },
            replaceExisting
        )
    }

    fun deletePreset(name: String) {
        writableDatabase.delete("presets", "name=?", arrayOf(name))
    }

    fun identify(p: Photo, hash: String) {
        writableDatabase.execSQL("UPDATE photos SET hash=? WHERE k=?", arrayOf(hash, p.key))
    }

    fun hash(p: Photo) = readableDatabase.rawQuery("SELECT hash FROM photos WHERE k=?", arrayOf(p.key))
        .use { if (it.moveToFirst()) it.getString(0) else "" }

    fun enqueue(
        items: List<Photo>,
        kind: String,
        marks: Map<String, Mark>,
        options: ExportOptions = ExportOptions()
    ) = transaction { db ->
        val freezeXmp=kind!="copy" && options.embedXmp
        val baseOpts=if(kind=="copy")"" else options.encode(forceColorFields=freezeXmp)
        items.forEach { p ->
            val encodedOpts=if(freezeXmp)snapshotQueuedXmp(db,p.key,baseOpts) else baseOpts
            db.execSQL(
                "INSERT INTO tasks(id,k,kind,recipe,options,error) VALUES(?,?,?,?,?,?)",
                arrayOf(
                    UUID.randomUUID().toString(),
                    p.key,
                    kind,
                    marks.getValue(p.key).recipe.encode(),
                    encodedOpts,
                    ""
                )
            )
        }
    }

    fun queue(): List<Work> = buildList {
        readableDatabase.rawQuery(
            """SELECT p.uri,p.name,p.revision,p.folder,t.id,t.kind,t.recipe,t.options,COALESCE(t.error,'')
               FROM tasks t JOIN photos p ON p.k=t.k ORDER BY t.rowid""",
            null
        ).use {
            while (it.moveToNext()) {
                val kind = it.getString(5)
                val rawOptions=it.getString(7)
                val snapshot=QueuedXmpSnapshot.read(rawOptions)
                add(
                    Work(
                        id = it.getString(4),
                        photo = it.photo(),
                        kind = kind,
                        edit = Recipe.parse(it.getString(6)),
                        options = ExportOptions.parse(rawOptions, kind),
                        error = it.getString(8) ?: "",
                        xmpSnapshot=snapshot.value,xmpSnapshotError=snapshot.error
                    )
                )
            }
        }
    }

    fun recordTaskError(id: String, error: String) {
        writableDatabase.execSQL("UPDATE tasks SET error=? WHERE id=?", arrayOf(error.take(240), id))
    }

    fun clearTaskErrors() {
        writableDatabase.execSQL("UPDATE tasks SET error=''")
    }

    fun complete(task: Work) {
        writableDatabase.delete("tasks", "id=?", arrayOf(task.id))
    }

    fun deleteTask(id: String) {
        writableDatabase.delete("tasks", "id=?", arrayOf(id))
    }

    fun clearQueue() {
        writableDatabase.delete("tasks", null, null)
    }

    fun clearOutput(id: String) {
        writableDatabase.execSQL("UPDATE tasks SET output=NULL WHERE id=?", arrayOf(id))
    }

    fun output(id: String, uri: Uri) {
        writableDatabase.execSQL("UPDATE tasks SET output=? WHERE id=?", arrayOf(uri.toString(), id))
    }

    fun output(id: String): Uri? = readableDatabase.rawQuery("SELECT output FROM tasks WHERE id=?", arrayOf(id))
        .use { if (it.moveToFirst()) it.getString(0)?.let(Uri::parse) else null }
}
