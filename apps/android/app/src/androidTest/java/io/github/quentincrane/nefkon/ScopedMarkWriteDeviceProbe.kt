package io.github.quentincrane.nefkon

import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteException
import org.json.JSONObject
import java.io.File

/** Isolated actual SQL proof: review-only statement does not mention recipe
 * even when an UPDATE OF recipe trigger forbids all recipe writes. */
internal object ScopedMarkWriteDeviceProbe {
    fun run(context:Context):JSONObject {
        val dir=java.nio.file.Files.createTempDirectory(context.cacheDir.toPath(),"review-only-").toFile()
        val file=File(dir,"marks.db")
        try{
            SQLiteDatabase.openOrCreateDatabase(file,null).use{db->
                db.execSQL("CREATE TABLE photos(k TEXT PRIMARY KEY,stars INTEGER,label INTEGER,protected INTEGER,favorite INTEGER,recipe TEXT,changed INTEGER)")
                val original="opaque historical recipe bytes"
                db.execSQL("INSERT INTO photos VALUES(?,1,0,0,0,?,0)",arrayOf("p",original))
                db.execSQL("CREATE TRIGGER forbid_recipe BEFORE UPDATE OF recipe ON photos BEGIN SELECT RAISE(ABORT,'recipe write forbidden'); END")
                val review=Mark(stars=4,label=3,protected=true,favorite=true)
                writeMarkColumns(db,"p",review,RecipeColumnWrite.Preserve)
                db.rawQuery("SELECT stars,label,protected,favorite,recipe,changed FROM photos WHERE k='p'",null).use{
                    check(it.moveToFirst());check(it.getInt(0)==4&&it.getInt(1)==3&&it.getInt(2)==1&&it.getInt(3)==1)
                    check(it.getString(4)==original&&it.getInt(5)==1)
                }
                check(runCatching{writeMarkColumns(db,"p",review,RecipeColumnWrite.Replace(Recipe(ev=.4f).encode()))}.exceptionOrNull() is SQLiteException)
                db.execSQL("DROP TRIGGER forbid_recipe")
                val authored=Recipe(ev=.4f).encode()
                writeMarkColumns(db,"p",review,RecipeColumnWrite.Replace(authored))
                check(db.rawQuery("SELECT recipe FROM photos WHERE k='p'",null).use{it.moveToFirst();it.getString(0)}==authored)
                return JSONObject().put("review_preserved_recipe_bytes",true).put("sql_trigger_not_touched",true).put("full_recipe_explicit",true)
            }
        }finally{dir.listFiles()?.forEach{it.delete()};dir.delete()}
    }
}