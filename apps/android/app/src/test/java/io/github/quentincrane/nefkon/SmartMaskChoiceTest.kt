package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class SmartMaskChoiceTest {
    private fun candidate(id: Int, index: Int?, alpha: ByteArray, confidence: Float = 0.8f) = MobileMaskCandidate(
        categoryId = id, name = "label-$id", isThing = id <= 90, instanceIndex = index,
        confidence = confidence, queries = listOf(index ?: id), alpha = alpha, width = 2, height = 1
    )
    @Test fun peopleAreIndependentAndUnionUsesMaximum() {
        val a = candidate(1, 1, byteArrayOf(200.toByte(), 0))
        val b = candidate(1, 2, byteArrayOf(0, 230.toByte()))
        val groups = smartMaskChoices(listOf(a, b)).toMap()
        val people = groups.getValue("人物")
        assertEquals(3, people.size)
        val union = combineSmartMaskChoice(people.first())
        assertArrayEquals(byteArrayOf(200.toByte(),230.toByte()), union.alpha)
        assertArrayEquals(a.alpha, combineSmartMaskChoice(people[1]).alpha)
        assertArrayEquals(b.alpha, combineSmartMaskChoice(people[2]).alpha)
        assertTrue(groups.getValue("主体与背景")[1].invert)
        assertArrayEquals(union.alpha, combineSmartMaskChoice(groups.getValue("主体与背景")[1]).alpha)
        assertArrayEquals(byteArrayOf(200.toByte(),0), a.alpha)
    }
    @Test fun noThingDoesNotInventPeopleOrSky() {
        val wall = candidate(199, null, byteArrayOf(1, 2))
        val groups = smartMaskChoices(listOf(wall)).toMap()
        assertEquals(setOf("场景"),groups.keys)
        assertTrue(smartMaskChoices(emptyList()).isEmpty())
    }
}
