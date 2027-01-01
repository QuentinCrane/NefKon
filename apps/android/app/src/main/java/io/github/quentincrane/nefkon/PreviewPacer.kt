package io.github.quentincrane.nefkon

/** Start the first edit immediately and bound admission of later renders.
 * A deadline is based on the previous render start, not the latest input. */
internal class PreviewPacer {
    private var lastStart: Long? = null
    fun waitMs(now: Long, interval: Long): Long {
        require(interval >= 0L)
        val start=lastStart ?: return 0L
        return (interval-(now-start).coerceAtLeast(0L)).coerceAtLeast(0L)
    }
    fun started(now: Long) { lastStart=now }
}
