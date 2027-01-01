package io.github.quentincrane.nefkon

import android.content.ContentValues
import android.database.sqlite.SQLiteDatabase

internal class HandoffIdentityChanged:IllegalStateException("Original changed")

/** A separately verified source identity is checked again inside each actual authoring transaction. */
private fun requireHandoffIdentityRow(db:SQLiteDatabase,key:String,expectedHash:String?) {
    if(expectedHash==null)return
    check(db.inTransaction())
    if(!db.rawQuery("SELECT hash FROM photos WHERE k=?",arrayOf(key)).use{it.moveToFirst()&&it.getString(0)==expectedHash})throw HandoffIdentityChanged()
}
internal fun writeImportedRecipeRow(db:SQLiteDatabase,key:String,doc:ParsedRecipeDoc,favorite:Boolean?,overwriteLocal:Boolean,expectedHash:String?=null,verify:()->Unit={}):DesktopImportDisposition {
    check(db.inTransaction())
    requireHandoffIdentityRow(db,key,expectedHash)
    val row=db.rawQuery("SELECT changed,stars,label,protected,favorite,recipe FROM photos WHERE k=?",arrayOf(key)).use{c->
        if(!c.moveToFirst())null else {
            fun int(i:Int)=if(c.isNull(i))null else c.getInt(i)
            DesktopRecipeRow(int(0),int(1),int(2),int(3),int(4),c.getString(5))
        }
    }
    val plan=desktopRecipeImportPlan(row,doc.rating,doc.label,doc.protected,favorite,overwriteLocal){if(doc.recipe!=Recipe())doc.recipe.encode() else null}
    if(plan==DesktopRecipeImportPlan.Conflict)return DesktopImportDisposition.Conflict
    verify()
    if(plan==DesktopRecipeImportPlan.Unchanged)return DesktopImportDisposition.Unchanged
    val patch=(plan as DesktopRecipeImportPlan.Apply).patch
    val values=ContentValues().apply {
        patch.stars?.let{put("stars",it)};patch.label?.let{put("label",it)}
        patch.protected?.let{put("protected",it)};patch.favorite?.let{put("favorite",it)}
        if(patch.recipe is RecipeColumnWrite.Replace)put("recipe",patch.recipe.encoded)
    }
    check(db.update("photos",values,"k=?",arrayOf(key))==1)
    return DesktopImportDisposition.Applied
}

internal fun cleanDesktopVersionName(name:String):String?=name.trim().takeIf{it.isNotEmpty()&&it.length<=150&&it.none{c->c in "/\\:*?\"<>|"}}
internal fun writeImportedVersionRow(db:SQLiteDatabase,key:String,name:String,recipe:Recipe,created:Long,expectedHash:String?=null,verify:()->Unit={}):Boolean {
    check(db.inTransaction())
    requireHandoffIdentityRow(db,key,expectedHash)
    val clean=cleanDesktopVersionName(name)?:return false
    if(db.rawQuery("SELECT 1 FROM versions WHERE k=? AND name=?",arrayOf(key,clean)).use{it.moveToFirst()})return false
    verify()
    return db.compileStatement("INSERT OR IGNORE INTO versions(k,name,recipe,created) VALUES(?,?,?,?)").use{stmt->
        stmt.bindString(1,key);stmt.bindString(2,clean);stmt.bindString(3,recipe.encode());stmt.bindLong(4,created)
        stmt.executeInsert()!=-1L
    }
}

internal fun writeImportedXmpRow(db:SQLiteDatabase,key:String,values:List<String>,overwriteLocal:Boolean,expectedHash:String?=null):Boolean {
    requireHandoffIdentityRow(db,key,expectedHash)
    val encoded=LocalXmpStorage.encode(values)?:return false
    val content=ContentValues().apply{put("xmp",encoded)}
    return if(overwriteLocal)db.update("photos",content,"k=? AND xmp IS NOT ?",arrayOf(key,encoded))==1
    else db.update("photos",content,"k=? AND (xmp IS NULL OR xmp='') AND changed=0",arrayOf(key))==1
}

/** Check and fill a proven digest under one transaction without replacing a conflicting photo identity. */
internal fun acceptVerifiedHandoffHashRow(db:SQLiteDatabase,key:String,hash:String,allowMissing:Boolean=false):Boolean {
    check(db.inTransaction());require(validHandoffSha(hash))
    db.execSQL("UPDATE photos SET hash=? WHERE k=? AND (hash IS NULL OR hash='' OR (lower(hash)=? AND hash IS NOT ?))",arrayOf(hash,key,hash,hash))
    return db.rawQuery("SELECT hash FROM photos WHERE k=?",arrayOf(key)).use{if(it.moveToFirst())it.getString(0)==hash else allowMissing}
}