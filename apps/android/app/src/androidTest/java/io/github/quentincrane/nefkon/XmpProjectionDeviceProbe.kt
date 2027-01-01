package io.github.quentincrane.nefkon

import android.content.Context
import android.database.sqlite.SQLiteDatabase
import org.json.JSONObject
import java.io.File

/** Actual Android statement vs CursorWindow projection with multi-megabyte historical metadata. */
internal object XmpProjectionDeviceProbe {
    fun run(context:Context):JSONObject{
        val dir=java.nio.file.Files.createTempDirectory(context.cacheDir.toPath(),"xmp-projection-").toFile()
        try{
            SQLiteDatabase.openOrCreateDatabase(File(dir,"isolated.db"),null).use{db->
                db.execSQL("CREATE TABLE photos(k TEXT PRIMARY KEY,xmp TEXT)")
                val fields=List(xmpFieldLabels.size){i->if(i==0)"标题\u0000"+"海".repeat(1024*1024) else if(i==1)"描述🎞" else ""}
                val large=LocalXmpStorage.encode(fields)!!
                val bytes=large.toByteArray(Charsets.UTF_8).size
                check(bytes>2*1024*1024&&bytes<LocalXmpStorage.MAX_BYTES)
                val values=listOf("a" to large,"b" to null,"c" to "\u001f".repeat(3*1024*1024),"d" to "a".repeat(LocalXmpStorage.MAX_BYTES+1),"e" to "\u001f\u0000")
                for((key,raw)in values)db.execSQL("INSERT INTO photos VALUES(?,?)",arrayOf<Any?>(key,raw))
                val flags=db.rawQuery("SELECT ${LocalXmpStorage.SHELF_FLAG} FROM photos ORDER BY k",null).use{c->buildList{while(c.moveToNext())add(c.getInt(0))}}
                check(flags==listOf(1,0,0,1,1))
                check(readPhotoXmp(db,"a")==fields)
                check(readPhotoXmp(db,"b").all{it.isEmpty()}&&readPhotoXmp(db,"c").all{it.isEmpty()}&&readPhotoXmp(db,"missing").all{it.isEmpty()})
                check(runCatching{readPhotoXmp(db,"d")}.exceptionOrNull() is LocalXmpStorage.Invalid)
                check(db.rawQuery("SELECT length(CAST(xmp AS BLOB)) FROM photos WHERE k='d'",null).use{it.moveToFirst();it.getInt(0)}==LocalXmpStorage.MAX_BYTES+1)
                check(readPhotoXmp(db,"e")[1]=="\u0000")
                check(runCatching{QueuedXmpSnapshot.capture(readPhotoXmp(db,"a"))}.isFailure)
                return JSONObject().put("large_bytes",bytes).put("projection_exact",true).put("full_statement_exact",true).put("oversized_preserved",true).put("export_limit_unchanged",true)
            }
        }finally{dir.listFiles()?.forEach{it.delete()};dir.delete()}
    }
}