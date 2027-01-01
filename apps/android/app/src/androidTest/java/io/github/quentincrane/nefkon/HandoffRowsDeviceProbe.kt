package io.github.quentincrane.nefkon

import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteException
import org.json.JSONObject
import java.io.File

/** Actual SQLite transaction helpers, scoped writes, source identity, version/XMP counts. */
internal object HandoffRowsDeviceProbe {
    private inline fun <T> transaction(db:SQLiteDatabase,block:()->T):T{
        db.beginTransaction();try{val value=block();db.setTransactionSuccessful();return value}finally{db.endTransaction()}
    }
    private fun text(db:SQLiteDatabase,column:String,key:String="p"):String?=db.rawQuery("SELECT $column FROM photos WHERE k=?",arrayOf(key)).use{check(it.moveToFirst());it.getString(0)}
    fun run(context:Context):JSONObject{
        val dir=java.nio.file.Files.createTempDirectory(context.cacheDir.toPath(),"handoff-rows-").toFile()
        try{
            SQLiteDatabase.openOrCreateDatabase(File(dir,"isolated.db"),null).use{db->
                db.execSQL("CREATE TABLE photos(k TEXT PRIMARY KEY,stars INTEGER,label INTEGER,protected INTEGER,favorite INTEGER,recipe TEXT,changed INTEGER,hash TEXT,xmp TEXT)")
                db.execSQL("CREATE TABLE versions(k TEXT,name TEXT,recipe TEXT,created INTEGER,PRIMARY KEY(k,name))")
                val recipe=Recipe(ev=.2f);val doc=ParsedRecipeDoc(1,2,false,recipe);val encoded=recipe.encode()
                db.execSQL("INSERT INTO photos VALUES('p',1,2,0,1,?,0,'',NULL)",arrayOf(encoded))
                db.execSQL("CREATE TRIGGER no_recipe BEFORE UPDATE OF recipe ON photos BEGIN SELECT RAISE(ABORT,'recipe write'); END")
                db.execSQL("CREATE TRIGGER no_unchanged BEFORE UPDATE ON photos WHEN OLD.stars IS NEW.stars AND OLD.label IS NEW.label AND OLD.protected IS NEW.protected AND OLD.favorite IS NEW.favorite AND OLD.recipe IS NEW.recipe AND OLD.changed IS NEW.changed AND OLD.hash IS NEW.hash AND OLD.xmp IS NEW.xmp BEGIN SELECT RAISE(ABORT,'no-op write'); END")
                var validations=0
                check(transaction(db){writeImportedRecipeRow(db,"p",doc,null,false){validations++}}==DesktopImportDisposition.Unchanged)
                check(transaction(db){writeImportedRecipeRow(db,"p",doc.copy(rating=4),null,false){validations++}}==DesktopImportDisposition.Applied)
                check(text(db,"stars")=="4"&&text(db,"recipe")==encoded&&text(db,"favorite")=="1")
                check(runCatching{transaction(db){writeImportedRecipeRow(db,"p",doc.copy(rating=3,recipe=Recipe(ev=.8f)),false,false)}}.exceptionOrNull() is SQLiteException)
                check(text(db,"stars")=="4"&&text(db,"recipe")==encoded)
                db.execSQL("UPDATE photos SET changed=1 WHERE k='p'")
                check(transaction(db){writeImportedRecipeRow(db,"p",doc,null,false){error("conflict validation")}}==DesktopImportDisposition.Conflict)
                check(transaction(db){writeImportedRecipeRow(db,"p",doc,null,true)}==DesktopImportDisposition.Applied);check(text(db,"changed")=="1")
                check(validations==2)
                val hash="a".repeat(64);val conflicting="b".repeat(64)
                check(transaction(db){acceptVerifiedHandoffHashRow(db,"p",hash)})
                check(transaction(db){acceptVerifiedHandoffHashRow(db,"p",hash)})
                check(!transaction(db){acceptVerifiedHandoffHashRow(db,"p",conflicting)})
                check(!transaction(db){acceptVerifiedHandoffHashRow(db,"missing",hash)})
                check(text(db,"hash")==hash)
                check(transaction(db){acceptVerifiedHandoffHashRow(db,"missing",hash,allowMissing=true)})
                check(runCatching{transaction(db){writeImportedRecipeRow(db,"p",doc.copy(rating=5),null,true,expectedHash=conflicting)}}.exceptionOrNull() is HandoffIdentityChanged)
                check(text(db,"stars")=="1")
                check(runCatching{transaction(db){writeImportedVersionRow(db,"p","wrong",recipe,1L,expectedHash=conflicting)}}.exceptionOrNull() is HandoffIdentityChanged)
                check(runCatching{transaction(db){writeImportedXmpRow(db,"p",listOf("wrong"),true,expectedHash=conflicting)}}.exceptionOrNull() is HandoffIdentityChanged)
                check(text(db,"xmp")==null)
                db.execSQL("UPDATE photos SET hash=? WHERE k='p'",arrayOf(hash.uppercase()))
                check(transaction(db){acceptVerifiedHandoffHashRow(db,"p",hash)}&&text(db,"hash")==hash)
                check(transaction(db){writeImportedVersionRow(db,"p","test",recipe,1L){validations++}})
                check(!transaction(db){writeImportedVersionRow(db,"p","test",Recipe(ev=1f),2L){error("existing version validation")}})
                check(!transaction(db){writeImportedVersionRow(db,"p","../invalid",recipe,3L){error("invalid version validation")}})
                check(db.rawQuery("SELECT recipe,created FROM versions WHERE k='p' AND name='test'",null).use{it.moveToFirst();it.getString(0)==encoded&&it.getLong(1)==1L})
                val xmp=listOf("标题","说明")
                check(!writeImportedXmpRow(db,"p",xmp,false));check(writeImportedXmpRow(db,"p",xmp,true));check(!writeImportedXmpRow(db,"p",xmp,true))
                check(readPhotoXmp(db,"p").take(2)==xmp)
                return JSONObject().put("no_recipe_noop_write",true).put("local_conflict_preserved",true).put("source_identity_atomic",true).put("unique_version_xmp_actual_counts",true).put("rollback_preserved",true)
            }
        }finally{dir.listFiles()?.forEach{it.delete()};dir.delete()}
    }
}