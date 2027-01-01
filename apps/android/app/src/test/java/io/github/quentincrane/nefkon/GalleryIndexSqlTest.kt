package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class GalleryIndexSqlTest {
    @Test fun sqliteCapabilityUsesRuntimeVersion() {
        for(v in listOf("3.24.0","3.28.0","3.49.1","4.0.0")) assertTrue(v,GalleryIndexSql.supportsUpsert(v))
        for(v in listOf(null,"","3","3.23.1","2.99.0","3.foo.1","-1.99.0","4.-1")) assertFalse(v,GalleryIndexSql.supportsUpsert(v))
    }
    @Test fun indexAndReconciliationDoNotAuthorRecipeOrMarks() {
        val mutations=listOf(GalleryIndexSql.upsert,GalleryIndexSql.update,GalleryIndexSql.hideMissing,GalleryIndexSql.reactivateSeen)
        for(sql in mutations) {
            val set=sql.substringAfter("SET ").substringBefore("WHERE")
            for(forbidden in listOf("recipe","xmp","stars","label","favorite","protected","changed","tree","hash"))
                assertFalse("$forbidden in $set",set.contains(forbidden))
        }
        assertTrue(GalleryIndexSql.insertSeen.contains("temp.nefkon_scan_seen"))
        assertTrue(GalleryIndexSql.dropSeen.contains("temp.nefkon_scan_seen"))
    }
}