package io.github.quentincrane.nefkon

/**
 * Android ComponentCallbacks2 trim levels: RUNNING_LOW=10, RUNNING_CRITICAL=15,
 * UI_HIDDEN=20, BACKGROUND=40. Running-moderate (5) needs no cache churn.
 */
internal fun visualTrimBudget(level: Int, maxBytes: Int): Int? = when {
    level >= 40 -> 0
    level >= 20 -> maxBytes / 4
    level >= 15 -> 0
    level >= 10 -> maxBytes / 2
    else -> null
}
