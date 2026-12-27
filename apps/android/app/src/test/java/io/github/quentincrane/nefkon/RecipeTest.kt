package io.github.quentincrane.nefkon

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class RecipeTest {
    @Test fun oldPhotoAndQueuedTaskKeepRotationAndStyle() {
        val recipe=Recipe.parse("41,0,0,0,0,0,0,0,0,0,1,2,3,4,3,2")
        assertEquals(3,recipe.turns)
        assertEquals(2,recipe.style)
        assertEquals(41,recipe.values.first())
        assertEquals(List(16) {0},recipe.values.drop(14))
        assertEquals(listOf(4,1,2,3),recipe.rotate().values.subList(10,14))
        assertEquals(recipe,Recipe.parse(recipe.encode()))
    }

    @Test fun rotatingDoesNotMoveToneControlsIntoCrop() {
        val edit=Recipe().change(10,8).change(14,24).change(20,-48).change(27,-25).change(29,15)
        assertEquals(edit,edit.rotate().rotate().rotate().rotate())
        assertEquals(edit,Recipe.parse(edit.encode()))
        val text=Mark(recipe=edit,edited=true).recipeText()
        assertTrue(text.contains("crop = [0.08, 0.0, 0.0, 0.0]"))
        assertTrue(text.contains("mid = 0.24"))
        assertTrue(text.contains("distortion = -0.48"))
        assertTrue(text.contains("curves = [[-0.25, 0.0, 0.15]"))
    }

    @Test fun rangeEndpointsMatchNativeValidation() {
        assertEquals(30,tools.size)
        for(i in tools.indices) assertTrue(0f in toolRange(i))
        assertEquals(0f..100f,toolRange(18))
        assertEquals(0f..100f,toolRange(19))
        for(i in 27..29) assertEquals(-25f..25f,toolRange(i))
    }
}
