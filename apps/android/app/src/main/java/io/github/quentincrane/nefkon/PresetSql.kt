package io.github.quentincrane.nefkon

import android.content.ContentValues
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteConstraintException

/** A create must never silently replace an existing user preset. */
internal fun writePresetRow(db:SQLiteDatabase,values:ContentValues,replaceExisting:Boolean) {
    if(replaceExisting){
        check(db.insertWithOnConflict("presets",null,values,SQLiteDatabase.CONFLICT_REPLACE)!=-1L){"预设写入失败"}
    }else{
        try{check(db.insertOrThrow("presets",null,values)!=-1L){"预设写入失败"}}
        catch(e:SQLiteConstraintException){throw IllegalStateException("同名预设已存在，请确认替换或使用新名称",e)}
    }
}
