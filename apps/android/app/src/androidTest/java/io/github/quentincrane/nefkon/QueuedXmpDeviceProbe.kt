package io.github.quentincrane.nefkon

import android.content.Context
import android.database.sqlite.SQLiteDatabase
import org.json.JSONObject
import java.io.File

/** Isolated SQLite row/reopen using the real queue snapshot reader. No album or
 * user DB is opened. Invoke instrument mode queue_xmp_snapshot. */
internal object QueuedXmpDeviceProbe {
    fun run(context:Context):JSONObject {
        val dir=java.nio.file.Files.createTempDirectory(context.cacheDir.toPath(),"queue-meta-").toFile()
        val dbFile=File(dir,"test.db")
        val before=List(xmpFieldLabels.size){i->if(i==0)"排队标题\t原来" else ""}
        val changed=before.toMutableList().also{it[0]="后来改过"}
        val options=ExportOptions(format=3,colorSpace=1)
        try {
            SQLiteDatabase.openOrCreateDatabase(dbFile,null).use{db->
                db.execSQL("CREATE TABLE photos(k TEXT PRIMARY KEY,xmp TEXT)")
                db.execSQL("CREATE TABLE tasks(id TEXT PRIMARY KEY,options TEXT)")
                db.execSQL("INSERT INTO photos VALUES(?,?)",arrayOf("p",before.joinToString("\u001f")))
                db.execSQL("INSERT INTO photos VALUES(?,NULL)",arrayOf("empty"))
                db.beginTransaction()
                try{
                    db.execSQL("INSERT INTO tasks VALUES(?,?)",arrayOf("frozen",snapshotQueuedXmp(db,"p",options.encode(forceColorFields=true))))
                    db.execSQL("INSERT INTO tasks VALUES(?,?)",arrayOf("blank",snapshotQueuedXmp(db,"empty",options.encode(forceColorFields=true))))
                    db.execSQL("INSERT INTO tasks VALUES(?,?)",arrayOf("legacy",options.encode()))
                    db.setTransactionSuccessful()
                }finally{db.endTransaction()}
                db.execSQL("UPDATE photos SET xmp=? WHERE k IN ('p','empty')",arrayOf(changed.joinToString("\u001f")))
            }
            SQLiteDatabase.openOrCreateDatabase(dbFile,null).use{db->
                fun raw(id:String)=db.rawQuery("SELECT options FROM tasks WHERE id=?",arrayOf(id)).use{check(it.moveToFirst());it.getString(0)}
                val frozen=raw("frozen")
                check(ExportOptions.parse(frozen,"export")==options)
                check(QueuedXmpSnapshot.resolve(true,QueuedXmpSnapshot.decode(frozen)){readPhotoXmp(db,"p")}!!.contentEquals(before.joinToString("\u001f").toByteArray()))
                check(QueuedXmpSnapshot.resolve(true,QueuedXmpSnapshot.decode(raw("blank"))){readPhotoXmp(db,"empty")}==null)
                check(QueuedXmpSnapshot.resolve(true,QueuedXmpSnapshot.decode(raw("legacy"))){readPhotoXmp(db,"p")}!!.contentEquals(changed.joinToString("\u001f").toByteArray()))
            }
            return JSONObject().put("reopen",true).put("frozen_nonempty",true).put("frozen_empty",true).put("legacy_live",true)
        }finally{dir.listFiles()?.forEach{it.delete()};dir.delete()}
    }
}
