package io.github.quentincrane.nefkon

import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteException
import org.json.JSONObject
import java.io.File

/** Actual isolated SQLite partial-write failure and retry via the production
 * history partition helper. Never opens the user album database. */
internal object HistoryPartitionDeviceProbe {
    private data class Change(val key:String,val target:Int)
    fun run(context:Context):JSONObject {
        val dir=java.nio.file.Files.createTempDirectory(context.cacheDir.toPath(),"history-retry-").toFile()
        val file=File(dir,"history.db")
        try {
            SQLiteDatabase.openOrCreateDatabase(file,null).use{db->
                db.execSQL("CREATE TABLE marks(k TEXT PRIMARY KEY, value INTEGER NOT NULL)")
                for((k,v) in mapOf("a" to 3,"b" to 4,"c" to 5))db.execSQL("INSERT INTO marks VALUES(?,?)",arrayOf<Any>(k,v))
                db.execSQL("CREATE TRIGGER fail_b BEFORE UPDATE ON marks WHEN NEW.k='b' BEGIN SELECT RAISE(ABORT,'injected write error'); END")
                fun current(key:String):Int?=db.rawQuery("SELECT value FROM marks WHERE k=?",arrayOf(key)).use{if(it.moveToFirst())it.getInt(0)else null}
                fun attempt(items:List<Change>)=settleHistory(items){item->
                    val now=current(item.key)
                    if(now==null)HistoryWrite.Missing else try{
                        db.execSQL("UPDATE marks SET value=? WHERE k=?",arrayOf<Any>(item.target,item.key))
                        HistoryWrite.Applied(Change(item.key,now))
                    }catch(_:SQLiteException){HistoryWrite.Retry}
                }
                val first=attempt(listOf(Change("a",1),Change("b",2),Change("gone",0),Change("c",0)))
                check(first.applied==listOf(Change("a",3),Change("c",5)))
                check(first.retry==listOf(Change("b",2))&&first.missing==1)
                check(current("a")==1&&current("b")==4&&current("c")==0)
                db.execSQL("DROP TRIGGER fail_b")
                val retry=attempt(first.retry)
                check(retry.applied==listOf(Change("b",4)))
                check(current("a")==1&&current("b")==2&&current("c")==0)
                check(attempt(retry.applied+first.applied).applied.size==3)
                check(current("a")==3&&current("b")==4&&current("c")==5)
                return JSONObject().put("partial_failure",true).put("retry_exact",true).put("redo_exact",true).put("missing_skipped",true)
            }
        }finally{dir.listFiles()?.forEach{it.delete()};dir.delete()}
    }
}