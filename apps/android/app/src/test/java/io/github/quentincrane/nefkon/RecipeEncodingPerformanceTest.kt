package io.github.quentincrane.nefkon

import java.util.Locale
import kotlin.math.abs
import org.junit.Assert.assertEquals
import org.junit.Test

class RecipeEncodingPerformanceTest {
    private fun reference(value: Float): String {
        val clean = if (abs(value) < 1e-6f) 0f else value
        val s = String.format(Locale.US, "%.5f", clean).trimEnd('0')
        return if (s.endsWith('.')) "${s}0" else s
    }

    @Test fun formatterPreservesFiveDecimalCodes() {
        val format = RecipeDecimalFormatter()
        val bounds = listOf(0f, -0f, 1f, -1f, 0.0000009f, -0.0000009f, 0.000001f,
            0.123455f, -0.123455f, 1.999995f, Float.NaN, Float.POSITIVE_INFINITY)
        val values = bounds + (0..2048).map { Float.fromBits(it * 1090873) }
        for (value in values) assertEquals(reference(value), format.format(value))
    }

    @Test fun repeatedSliderRecipeSerializationIsByteExact() {
        val base = Recipe(warmth=.25f, saturation=-.21f, crop=listOf(.1f,.2f,.1f,.2f),
            curves=listOf(listOf(.1f,0f,-.1f),listOf(0f,0f,0f),listOf(0f,0f,0f),listOf(0f,0f,0f)))
        val recipes=(0..199).map { base.copy(ev=it/50f-2f) }
        repeat(2) { for (r in recipes) assertEquals(r.encodeToml(0,0,false,::reference),r.toToml()) }
        val old = mutableListOf<Long>()
        val new = mutableListOf<Long>()
        repeat(5) { n ->
            repeat(2) { offset ->
                val start = System.nanoTime()
                if ((n+offset)%2==0) {
                    for (r in recipes) Recipe.parse(r.encodeToml(0,0,false,::reference))
                    old.add(System.nanoTime()-start)
                } else {
                    for (r in recipes) Recipe.parse(r.toToml())
                    new.add(System.nanoTime()-start)
                }
            }
        }
        println("200 recipe encode+parse old median=${old.sorted()[2]/1_000_000.0}ms new median=${new.sorted()[2]/1_000_000.0}ms")
    }
}
