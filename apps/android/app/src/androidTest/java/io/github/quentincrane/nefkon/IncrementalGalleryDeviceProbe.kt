package io.github.quentincrane.nefkon

import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteException
import android.net.Uri
import org.json.JSONObject
import java.io.File

/** Actual production SQL in an isolated device database (run on connected hardware). */
internal object IncrementalGalleryDeviceProbe {
    private inline fun transaction(db:SQLiteDatabase,block:()->Unit){
        db.beginTransaction()
        try{block();db.setTransactionSuccessful()}finally{db.endTransaction()}
    }
    private fun photo(n:Int,name:String="DSC_$n.NEF",folder:String="folder/")=Photo(Uri.parse("content://fixture/$n"),name,"100|1",folder)
    private fun rows(db:SQLiteDatabase):List<List<String?>> = db.rawQuery("SELECT * FROM photos ORDER BY k",null).use { c ->
        buildList { while(c.moveToNext())add(List(c.columnCount){i->if(c.isNull(i))null else c.getString(i)}) }
    }
    private fun visibility(db:SQLiteDatabase,p:Photo):Int=db.rawQuery("SELECT visible FROM photos WHERE k=?",arrayOf(p.key)).use{check(it.moveToFirst());it.getInt(0)}
    fun run(context:Context):JSONObject{
        val dir=java.nio.file.Files.createTempDirectory(context.cacheDir.toPath(),"gallery-scan-").toFile()
        try{
            val outputs=mutableListOf<List<List<String?>>>()
            for(upsert in listOf(false,true)){
                SQLiteDatabase.openOrCreateDatabase(File(dir,"$upsert.db"),null).use{db->
                    val version=db.rawQuery("SELECT sqlite_version()",null).use{check(it.moveToFirst());it.getString(0)}
                    if(upsert && !GalleryIndexSql.supportsUpsert(version))continue
                    db.execSQL("""CREATE TABLE photos(k TEXT PRIMARY KEY,uri TEXT,name TEXT,revision TEXT,folder TEXT,tree TEXT,
                        stars INTEGER DEFAULT 0,label INTEGER DEFAULT 0,protected INTEGER DEFAULT 0,favorite INTEGER DEFAULT 0,recipe TEXT,xmp TEXT,
                        hash TEXT DEFAULT '',visible INTEGER DEFAULT 1,changed INTEGER DEFAULT 0)""")
                    db.execSQL("CREATE INDEX by_tree ON photos(tree,visible)")
                    val a=photo(1);val b=photo(2);val other=photo(3);val gone=photo(4);val added=photo(5)
                    transaction(db){
                        indexPhotoRow(db,"tree",a,1,upsert);indexPhotoRow(db,"tree",b,2,upsert)
                        indexPhotoRow(db,"other",other,3,upsert);indexPhotoRow(db,"tree",gone,4,upsert)
                        db.execSQL("UPDATE photos SET recipe='exact recipe',xmp='exact xmp',hash='exact hash',changed=1,label=4,protected=1,favorite=1 WHERE k=?",arrayOf(a.key))
                        db.execSQL("UPDATE photos SET name=NULL,folder=NULL,visible=0 WHERE k=?",arrayOf(b.key))
                        db.execSQL("UPDATE photos SET visible=0 WHERE k=?",arrayOf(other.key))
                    }
                    // Authored rows may not be rewritten even in the compatible two-statement fallback.
                    db.execSQL("CREATE TRIGGER no_authored_update BEFORE UPDATE OF recipe,xmp,hash,stars,changed,label,protected,favorite,tree ON photos BEGIN SELECT RAISE(ABORT,'authored update'); END")
                    db.execSQL("CREATE TRIGGER no_unchanged_update BEFORE UPDATE ON photos WHEN OLD.visible IS NEW.visible AND OLD.name IS NEW.name AND OLD.folder IS NEW.folder BEGIN SELECT RAISE(ABORT,'unchanged update'); END")
                    transaction(db){
                        indexPhotoRow(db,"tree",a,5,upsert);indexPhotoRow(db,"tree",a,0,upsert)
                        indexPhotoRow(db,"tree",b,5,upsert);indexPhotoRow(db,"tree",added,5,upsert)
                        // Standalone finish restores any seen keys irrespective of originally assigned tree.
                        finishPhotoIndex(db,"tree",sequenceOf(a.key,b.key,added.key,other.key,a.key,"missing"))
                    }
                    check(visibility(db,a)==1&&visibility(db,b)==1&&visibility(db,other)==1&&visibility(db,added)==1&&visibility(db,gone)==0)
                    val after=rows(db);check(after.first()[6]=="1"&&after.first()[10]=="exact recipe"&&after.first()[11]=="exact xmp"&&after.first()[12]=="exact hash"&&after.first()[14]=="1")
                    db.execSQL("CREATE TRIGGER fail_hide BEFORE UPDATE OF visible ON photos WHEN NEW.visible=0 BEGIN SELECT RAISE(ABORT,'failure injection'); END")
                    check(runCatching { transaction(db){finishPhotoIndex(db,"tree",emptySequence())} }.exceptionOrNull() is SQLiteException)
                    check(rows(db)==after)
                    db.execSQL("DROP TRIGGER fail_hide")
                    var checks=0
                    check(runCatching { transaction(db){finishPhotoIndex(db,"tree",sequenceOf(a.key)){
                        if(++checks==4)throw kotlinx.coroutines.CancellationException("cancel after hiding")
                    }} }.exceptionOrNull() is kotlinx.coroutines.CancellationException)
                    check(rows(db)==after)
                    // No leftover temp table after rollback, no changes on identical rescan.
                    transaction(db){finishPhotoIndex(db,"tree",sequenceOf(a.key,b.key,added.key,other.key))}
                    check(rows(db)==after)
                    outputs+=after
                }
            }
            check(outputs.isNotEmpty()&&outputs.all{it==outputs.first()})
            return JSONObject().put("paths",outputs.size).put("rows_exact",true).put("authored_fields_preserved",true).put("no_unchanged_update",true).put("rollback_retry",true)
        }finally{dir.listFiles()?.forEach{it.delete()};dir.delete()}
    }
}