package io.github.quentincrane.nefkon

import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import org.json.JSONObject
import java.io.File

/** Exercise the exact production write helper against an isolated SQLite file. */
internal object PresetWriteDeviceProbe {
    fun run(context:Context):JSONObject {
        val dir=java.nio.file.Files.createTempDirectory(context.cacheDir.toPath(),"preset-write-").toFile()
        val file=File(dir,"test.db")
        try {
            SQLiteDatabase.openOrCreateDatabase(file,null).use{db->
                db.execSQL("CREATE TABLE presets(name TEXT PRIMARY KEY, category TEXT, recipe TEXT, fields_mask INTEGER, created INTEGER)")
                fun values(ev:Float,domain:Boolean?=null)=ContentValues().apply{
                    put("name","user-preset");put("category","test");put("recipe",Recipe(ev=ev).toToml());put("fields_mask",1 or presetDomainBits(domain));put("created",123L)
                }
                fun read():Float=db.rawQuery("SELECT recipe FROM presets WHERE name='user-preset'",null).use{
                    check(it.moveToFirst());Recipe.parse(it.getString(0)).ev
                }
                writePresetRow(db,values(.2f),false)
                check(read()==.2f)
                check(runCatching{writePresetRow(db,values(.7f),false)}.isFailure)
                check(read()==.2f) // Duplicate create did not overwrite.
                writePresetRow(db,values(.7f,false),true)
                check(read()==.7f)
                check(db.rawQuery("SELECT COUNT(*) FROM presets",null).use{it.moveToFirst();it.getInt(0)}==1)
                db.rawQuery("SELECT fields_mask FROM presets",null).use{
                    check(it.moveToFirst())
                    val mask=it.getInt(0)
                    check(decodePasteFieldsMask(mask)==decodePasteFieldsMask(1))
                    check(decodePresetSourceRaw(mask)==false)
                }
                return JSONObject().put("domain_preserved",true).put("duplicate_rejected",true).put("explicit_replace",true).put("isolated_database",true)
            }
        }finally{dir.listFiles()?.forEach{it.delete()};dir.delete()}
    }
}
