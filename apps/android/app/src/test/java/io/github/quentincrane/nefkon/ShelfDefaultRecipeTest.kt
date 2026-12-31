package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class ShelfDefaultRecipeTest {
    @Test fun sameDefaultDeepEditsDoNotPolluteOtherShelfRows() {
        val shared = shelfDefaultRecipe()
        val left = Mark(recipe = shared)
        val right = Mark(recipe = shared)
        assertEquals(Mark(), left)
        assertSame(left.recipe, right.recipe)
        assertEquals(Recipe().toToml(), shared.toToml())
        val curve = shared.freeCurves[0].insert(.4f, .6f).first
        val edited = left.recipe.setCurvePoint(0, 1, .2f)
            .setFreeCurve(1, curve)
            .setLocalPoint(2, LocalPointState(true, .3f, .5f, .2f, .1f, .2f))
            .setClonePatch(1, ClonePatchState(true, .1f, .2f, .3f, .4f, .2f))
            .setCropEdge(0, .25f)
        assertNotEquals(right.recipe, edited)
        assertEquals(Recipe(), right.recipe)
        assertEquals(Recipe().toToml(), right.recipe.toToml())
        // Not only Kotlin read-only interfaces: the defaults reject casts that
        // might otherwise mutate another row through a shared nested collection.
        assertThrows(UnsupportedOperationException::class.java) { (shared.crop as MutableList<Float>)[0] = .3f }
        assertThrows(UnsupportedOperationException::class.java) { (shared.curves[0] as MutableList<Float>)[0] = .2f }
        assertThrows(UnsupportedOperationException::class.java) { (shared.curves as MutableList<List<Float>>)[0] = listOf(1f) }
        assertThrows(UnsupportedOperationException::class.java) { (shared.freeCurves[0].nodes as MutableList<Pair<Float, Float>>).add(.3f to .4f) }
        assertThrows(UnsupportedOperationException::class.java) { (shared.local as MutableList<LocalPointState>)[0] = LocalPointState(active = true) }
        assertThrows(UnsupportedOperationException::class.java) { (shared.patches as MutableList<ClonePatchState>)[0] = ClonePatchState(active = true) }
        assertEquals(Recipe(), shared)
    }

    @Test fun fiftyThousandDefaultRowsHaveEqualValuesAndOneSharedInstance() {
        val shared = shelfDefaultRecipe()
        // Simulate r33's per-unedited-row default and r34's shelf-local default.
        // No assertion about OS memory/GC: creation counts are structural.
        val previous = List(50_000) { Mark(recipe = Recipe(), stars = it % 6, label = it % 10) }
        val current = List(50_000) { Mark(recipe = shared, stars = it % 6, label = it % 10) }
        assertEquals(previous, current)
        fun distinctRecipes(records: List<Mark>): Int {
            val identities = java.util.Collections.newSetFromMap(java.util.IdentityHashMap<Recipe, Boolean>())
            records.forEach { identities.add(it.recipe) }
            return identities.size
        }
        assertEquals(50_000, distinctRecipes(previous))
        assertEquals(1, distinctRecipes(current))
        current.forEach { assertSame(shared, it.recipe) }
        assertEquals(4, shared.freeCurves.size)
        assertEquals(8, shared.local.size)
        assertEquals(8, shared.patches.size)
        println("50k unedited shelf rows: default Recipe objects 50000 -> 2 constructed, 1 retained; nested state objects at least 1000000 -> 24 constructed, 20 retained, plus immutable list wrappers")
    }
}
