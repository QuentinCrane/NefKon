package io.github.quentincrane.nefkon

import org.junit.Assert.assertEquals
import org.junit.Test

class ShelfQueryTest {
    @Test fun fullShelfKeepsExistingVisibilityRules() {
        assertEquals(ShelfSelection("tree=? AND visible=1", listOf("tree")), shelfSelection("tree"))
        assertEquals(ShelfSelection("hash <> ''", emptyList()), shelfSelection(null))
    }

    @Test fun boundedShelfKeepsTreeAndLiteralUniqueKeys() {
        val unsafe = "key') OR 1=1 --"
        assertEquals(
            ShelfSelection("tree=? AND visible=1 AND k IN (?,?)", listOf("tree", unsafe, "normal")),
            shelfSelection("tree", listOf(unsafe, "normal", unsafe))
        )
        assertEquals(ShelfSelection("hash <> '' AND k IN (?)", listOf("one")), shelfSelection(null, listOf("one")))
        assertEquals(ShelfSelection("tree=? AND visible=1 AND 0", listOf("tree")), shelfSelection("tree", emptyList()))
    }
}
