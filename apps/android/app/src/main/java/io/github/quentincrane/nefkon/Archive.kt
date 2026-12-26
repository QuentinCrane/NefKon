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
    val raw = name.endsWith(".nef", true) || name.endsWith(".nrw",true)
    val extension = if (raw) "." + name.substringAfterLast('.').lowercase() else ".jpg"
    val bytes = revision.substringBefore('|').toLongOrNull() ?: 0
}
data class Mark(val stars: Int = 0, val label: Int = 0, val recipe: Recipe = Recipe(),
    val edited: Boolean = false, val offline: Boolean = false)
data class Work(val id: String, val photo: Photo, val kind: String, val edit: Recipe)
data class Shelf(val photos: List<Photo>, val marks: Map<String,Mark>)

class Archive(app: Application) : SQLiteOpenHelper(app,"library.db",null,1) {
    private val legacy = app.getSharedPreferences("album",0)
    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL("""CREATE TABLE photos(k TEXT PRIMARY KEY, uri TEXT, name TEXT, revision TEXT,
            folder TEXT, tree TEXT, stars INTEGER DEFAULT 0, label INTEGER DEFAULT 0,
            recipe TEXT, hash TEXT DEFAULT '', visible INTEGER DEFAULT 1, changed INTEGER DEFAULT 0)""")
        db.execSQL("CREATE INDEX by_tree ON photos(tree, visible)")
        db.execSQL("""CREATE TABLE tasks(id TEXT PRIMARY KEY,k TEXT,kind TEXT,recipe TEXT,
            output TEXT, error TEXT)""")
    }
    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) = Unit

    private fun <T> transaction(block: (SQLiteDatabase) -> T): T {
        val db = writableDatabase
        db.beginTransaction()
        try { val result = block(db); db.setTransactionSuccessful(); return result }
        finally { db.endTransaction() }
    }

    fun index(tree: String, batch: List<Photo>) = transaction { db ->
        for (p in batch) {
            db.execSQL("INSERT OR IGNORE INTO photos(k,uri,name,revision,folder,tree,stars) VALUES(?,?,?,?,?,?,?)",
                arrayOf<Any>(p.key,p.uri.toString(),p.name,p.revision,p.folder,tree,legacy.getInt(p.key,0)))
            db.execSQL("UPDATE photos SET visible=1,name=?,folder=? WHERE k=?",arrayOf(p.name,p.folder,p.key))
        }
    }

    fun finish(tree: String, photos: List<Photo>) = transaction { db ->
        db.execSQL("UPDATE photos SET visible=0 WHERE tree=?",arrayOf(tree))
        for (p in photos) db.execSQL("UPDATE photos SET visible=1 WHERE k=?",arrayOf(p.key))
    }

    private fun Cursor.photo() = Photo(Uri.parse(getString(0)),getString(1),getString(2),getString(3))
    fun shelf(tree: String?, studio: Studio): Shelf {
        val items = mutableListOf<Photo>()
        val marks = mutableMapOf<String,Mark>()
        val where = if (tree == null) "hash <> ''" else "tree=? AND visible=1"
        readableDatabase.rawQuery("""SELECT uri,name,revision,folder,stars,label,recipe,hash FROM photos
            WHERE $where ORDER BY folder,name COLLATE NOCASE""",tree?.let { arrayOf(it) }).use { c ->
            while (c.moveToNext()) {
                val p = c.photo()
                val offline = studio.offline(p,c.getString(7))
                if (tree == null && !offline) continue
                items += p
                marks[p.key] = Mark(c.getInt(4),c.getInt(5),c.getString(6)?.let(Recipe::parse) ?: Recipe(),
                    !c.isNull(6),offline)
            }
        }
        return Shelf(items,marks)
    }

    fun save(p: Photo, mark: Mark) {
        check(writableDatabase.update("photos", ContentValues().apply {
            put("stars",mark.stars)
            put("label",mark.label)
            put("recipe",if (mark.edited) mark.recipe.encode() else null)
            put("changed",1)
        },"k=?",arrayOf(p.key)) == 1)
    }

    fun identify(p: Photo, hash: String) {
        writableDatabase.execSQL("UPDATE photos SET hash=? WHERE k=?",arrayOf(hash,p.key))
    }
    fun hash(p: Photo) = readableDatabase.rawQuery("SELECT hash FROM photos WHERE k=?",arrayOf(p.key))
        .use { if (it.moveToFirst()) it.getString(0) else "" }
    fun enqueue(items: List<Photo>, kind: String, marks: Map<String,Mark>) = transaction { db ->
        items.forEach { p ->
            db.execSQL("INSERT INTO tasks(id,k,kind,recipe) VALUES(?,?,?,?)",
                arrayOf(UUID.randomUUID().toString(),p.key,kind,marks.getValue(p.key).recipe.encode()))
        }
    }
    fun queue(): List<Work> = buildList {
        readableDatabase.rawQuery("""SELECT p.uri,p.name,p.revision,p.folder,t.id,t.kind,t.recipe
            FROM tasks t JOIN photos p ON p.k=t.k ORDER BY t.rowid""",null).use {
            while (it.moveToNext()) add(Work(it.getString(4),it.photo(),it.getString(5),Recipe.parse(it.getString(6))))
        }
    }
    fun complete(task: Work) { writableDatabase.delete("tasks","id=?",arrayOf(task.id)) }
    fun clearOutput(id: String) {
        writableDatabase.execSQL("UPDATE tasks SET output=NULL WHERE id=?",arrayOf(id))
    }
    fun output(id: String, uri: Uri) {
        writableDatabase.execSQL("UPDATE tasks SET output=? WHERE id=?",arrayOf(uri.toString(),id))
    }
    fun output(id: String): Uri? = readableDatabase.rawQuery("SELECT output FROM tasks WHERE id=?",arrayOf(id))
        .use { if (it.moveToFirst()) it.getString(0)?.let(Uri::parse) else null }
}
