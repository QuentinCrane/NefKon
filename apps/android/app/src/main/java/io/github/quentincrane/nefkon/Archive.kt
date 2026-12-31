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
    val modifiedMs=SourceRevision.modified(revision)
}

data class Mark(
    val stars: Int = 0,
    val label: Int = 0,
    val protected: Boolean = false,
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
    val developMode:DevelopMode=DevelopMode.Independent
) {
    val isTiff get() = format in 1..4
    val extension get() = if (isTiff) ".tif" else ".jpg"
    val mimeType get() = if (isTiff) "image/tiff" else "image/jpeg"

    fun encode(): String = listOf(
        format, quality.coerceIn(1, 100), limitEdge.coerceAtLeast(0),
        if (shortEdge) 1 else 0, if (keepExif) 1 else 0, if (embedXmp) 1 else 0,
        naming, prefix.replace("\t", ""), suffix.replace("\t", ""), developMode.wire
    ).joinToString("\t")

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
                developMode=DevelopMode.fromWire(p.getOrNull(9)?.toIntOrNull())
            )
        }
    }
}

data class Work(
    val id: String,
    val photo: Photo,
    val kind: String,
    val edit: Recipe,
    val options: ExportOptions = ExportOptions()
)

data class NamedVersion(val name: String, val recipe: Recipe, val created: Long)
data class Shelf(val photos: List<Photo>, val marks: Map<String, Mark>)

class Archive(app: Application) : SQLiteOpenHelper(app, "library.db", null, 2) {
    private val legacy = app.getSharedPreferences("album", 0)

    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL(
            """CREATE TABLE photos(k TEXT PRIMARY KEY, uri TEXT, name TEXT, revision TEXT,
            folder TEXT, tree TEXT, stars INTEGER DEFAULT 0, label INTEGER DEFAULT 0,
            protected INTEGER DEFAULT 0, recipe TEXT, xmp TEXT, hash TEXT DEFAULT '',
            visible INTEGER DEFAULT 1, changed INTEGER DEFAULT 0)"""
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

    fun index(tree: String, batch: List<Photo>) = transaction { db ->
        for (p in batch) {
            db.execSQL(
                "INSERT OR IGNORE INTO photos(k,uri,name,revision,folder,tree,stars) VALUES(?,?,?,?,?,?,?)",
                arrayOf<Any>(p.key, p.uri.toString(), p.name, p.revision, p.folder, tree, legacy.getInt(p.key, 0))
            )
            db.execSQL(
                "UPDATE photos SET visible=1,name=?,folder=? WHERE k=?",
                arrayOf(p.name, p.folder, p.key)
            )
        }
    }

    // Import desktop NefKon Edits/*.toml read-only only when the photo has not been locally edited yet.
    fun importDesktopRecipeIfUnchanged(p: Photo, doc: ParsedRecipeDoc) = transaction { db ->
        val edited = doc.recipe != Recipe()
        db.execSQL(
            """UPDATE photos SET stars=?, label=?, protected=?, recipe=?
               WHERE k=? AND changed=0 AND recipe IS NULL AND stars=0 AND label=0 AND protected=0""",
            arrayOf<Any?>(
                doc.rating,
                doc.label,
                if (doc.protected) 1 else 0,
                if (edited) doc.recipe.encode() else null,
                p.key
            )
        )
    }

    fun finish(tree: String, photos: List<Photo>) = transaction { db ->
        db.execSQL("UPDATE photos SET visible=0 WHERE tree=?", arrayOf(tree))
        for (p in photos) db.execSQL("UPDATE photos SET visible=1 WHERE k=?", arrayOf(p.key))
    }

    private fun Cursor.photo() = Photo(Uri.parse(getString(0)), getString(1), getString(2), getString(3))

    fun shelf(tree: String?, studio: Studio, keys: Collection<String>? = null): Shelf {
        val items = mutableListOf<Photo>()
        val marks = mutableMapOf<String, Mark>()
        val defaultRecipe = shelfDefaultRecipe()
        val selection = shelfSelection(tree, keys)
        readableDatabase.rawQuery(
            """SELECT uri,name,revision,folder,stars,label,protected,recipe,hash,xmp FROM photos
               WHERE ${selection.where} ORDER BY folder,name COLLATE NOCASE""",
            selection.args.toTypedArray()
        ).use { c ->
            while (c.moveToNext()) {
                val p = c.photo()
                val offline = studio.offline(p, c.getString(8))
                if (tree == null && !offline) continue
                items += p
                val rawRecipe = c.getString(7)
                val parsed = rawRecipe?.let { runCatching { Recipe.parse(it) }.getOrNull() } ?: defaultRecipe
                val hasXmp = !c.isNull(9) && c.getString(9).split('\u001f').any { it.isNotEmpty() }
                marks[p.key] = Mark(
                    stars = c.getInt(4),
                    label = c.getInt(5),
                    protected = c.getInt(6) != 0,
                    recipe = parsed,
                    edited = rawRecipe != null && parsed != defaultRecipe,
                    offline = offline,
                    hasXmp = hasXmp
                )
            }
        }
        return Shelf(items, marks)
    }

    fun save(p: Photo, mark: Mark) {
        check(
            writableDatabase.update(
                "photos",
                ContentValues().apply {
                    put("stars", mark.stars)
                    put("label", mark.label)
                    put("protected", if (mark.protected) 1 else 0)
                    put("recipe", if (mark.edited) mark.recipe.encode() else null)
                    put("changed", 1)
                },
                "k=?",
                arrayOf(p.key)
            ) == 1
        )
    }

    fun xmp(p: Photo): List<String> {
        val raw = readableDatabase.rawQuery("SELECT xmp FROM photos WHERE k=?", arrayOf(p.key))
            .use { if (it.moveToFirst() && !it.isNull(0)) it.getString(0) else null }
            ?: return List(xmpFieldLabels.size) { "" }
        val parts = raw.split('\u001f')
        return List(xmpFieldLabels.size) { parts.getOrElse(it) { "" } }
    }

    fun saveXmp(p: Photo, values: List<String>) {
        val normalized = List(xmpFieldLabels.size) { values.getOrElse(it) { "" } }
        val encoded = if (normalized.any { it.isNotEmpty() }) normalized.joinToString("\u001f") else null
        writableDatabase.update(
            "photos",
            ContentValues().apply { put("xmp", encoded) },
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

    fun deleteVersion(p: Photo, name: String) {
        writableDatabase.delete("versions", "k=? AND name=?", arrayOf(p.key, name))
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
        val encodedOpts = if (kind == "copy") "" else options.encode()
        items.forEach { p ->
            db.execSQL(
                "INSERT INTO tasks(id,k,kind,recipe,options) VALUES(?,?,?,?,?)",
                arrayOf(UUID.randomUUID().toString(), p.key, kind, marks.getValue(p.key).recipe.encode(), encodedOpts)
            )
        }
    }

    fun queue(): List<Work> = buildList {
        readableDatabase.rawQuery(
            """SELECT p.uri,p.name,p.revision,p.folder,t.id,t.kind,t.recipe,t.options
               FROM tasks t JOIN photos p ON p.k=t.k ORDER BY t.rowid""",
            null
        ).use {
            while (it.moveToNext()) {
                val kind = it.getString(5)
                add(
                    Work(
                        id = it.getString(4),
                        photo = it.photo(),
                        kind = kind,
                        edit = Recipe.parse(it.getString(6)),
                        options = ExportOptions.parse(it.getString(7), kind)
                    )
                )
            }
        }
    }

    fun complete(task: Work) {
        writableDatabase.delete("tasks", "id=?", arrayOf(task.id))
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
