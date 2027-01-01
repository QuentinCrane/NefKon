package io.github.quentincrane.nefkon

internal object GalleryIndexSql {
    const val insert = "INSERT OR IGNORE INTO photos(k,uri,name,revision,folder,tree,stars) VALUES(?,?,?,?,?,?,?)"
    const val update = "UPDATE photos SET visible=1,name=?,folder=? WHERE k=? AND (visible IS NOT 1 OR name IS NOT ? OR folder IS NOT ?)"
    const val upsert = """INSERT INTO photos(k,uri,name,revision,folder,tree,stars) VALUES(?,?,?,?,?,?,?)
        ON CONFLICT(k) DO UPDATE SET visible=1,name=excluded.name,folder=excluded.folder
        WHERE photos.visible IS NOT 1 OR photos.name IS NOT excluded.name OR photos.folder IS NOT excluded.folder"""
    const val createSeen = "CREATE TEMP TABLE IF NOT EXISTS nefkon_scan_seen(k TEXT PRIMARY KEY) WITHOUT ROWID"
    const val emptySeen = "DELETE FROM temp.nefkon_scan_seen"
    const val insertSeen = "INSERT OR IGNORE INTO temp.nefkon_scan_seen(k) VALUES(?)"
    const val hideMissing = """UPDATE photos SET visible=0 WHERE tree=? AND visible IS NOT 0
        AND NOT EXISTS(SELECT 1 FROM temp.nefkon_scan_seen AS seen WHERE seen.k=photos.k)"""
    const val reactivateSeen = "UPDATE photos SET visible=1 WHERE k IN (SELECT k FROM temp.nefkon_scan_seen) AND visible IS NOT 1"
    const val dropSeen = "DROP TABLE temp.nefkon_scan_seen"

    /** UPSERT arrived in SQLite 3.24; malformed/unknown runtime versions take the compatible branch. */
    fun supportsUpsert(version: String?): Boolean {
        val parts = version?.split('.') ?: return false
        val major = parts.getOrNull(0)?.toIntOrNull() ?: return false
        val minor = parts.getOrNull(1)?.toIntOrNull() ?: return false
        return major >= 0 && minor >= 0 && (major > 3 || major == 3 && minor >= 24)
    }
}