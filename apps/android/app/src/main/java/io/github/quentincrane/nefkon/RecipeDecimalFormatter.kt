package io.github.quentincrane.nefkon

import java.util.Locale
import kotlin.math.abs

/** One formatter per document. Repeated defaults need no Formatter allocation. */
internal class RecipeDecimalFormatter {
    private var memo: MutableMap<Int, String>? = null

    fun format(value: Float): String {
        val clean = if (abs(value) < 1e-6f) 0f else value
        when (clean) {
            0f -> return "0.0"
            1f -> return "1.0"
            -1f -> return "-1.0"
        }
        val values = memo ?: HashMap<Int, String>().also { memo = it }
        return values.getOrPut(clean.toRawBits()) {
            val s = String.format(Locale.US, "%.5f", clean).trimEnd('0')
            if (s.endsWith('.')) "${s}0" else s
        }
    }
}
