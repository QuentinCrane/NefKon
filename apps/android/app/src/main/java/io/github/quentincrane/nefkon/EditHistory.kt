package io.github.quentincrane.nefkon

/**
 * In-session undo/redo history for the active photo's live draft edits.
 * Continuous slider drags with the same `coalesceKey` inside the merge window
 * collapse into a single undoable step, while discrete edits (local control
 * points, clone patches, curve nodes, presets, rotations) create distinct steps.
 */
internal class EditHistory(
    initial: Recipe = Recipe(),
    private val maxSteps: Int = 64,
    private val coalesceWindowMs: Long = 650L
) {
    private data class Entry(
        val recipe: Recipe,
        val coalesceKey: String?,
        val timestampMs: Long
    )

    private val undoStack = ArrayDeque<Entry>()
    private val redoStack = ArrayDeque<Recipe>()
    var current: Recipe = initial
        private set

    val canUndo: Boolean get() = undoStack.isNotEmpty()
    val canRedo: Boolean get() = redoStack.isNotEmpty()
    val undoDepth: Int get() = undoStack.size
    val redoDepth: Int get() = redoStack.size

    fun reset(baseline: Recipe) {
        undoStack.clear()
        redoStack.clear()
        current = baseline
    }

    fun record(
        next: Recipe,
        coalesceKey: String? = null,
        nowMs: Long = System.currentTimeMillis()
    ): Recipe {
        if (next == current) return current
        redoStack.clear()
        val last = undoStack.lastOrNull()
        val merged = coalesceKey != null &&
            last != null &&
            last.coalesceKey == coalesceKey &&
            (nowMs - last.timestampMs) in 0L..coalesceWindowMs
        if (merged) {
            // Keep the original pre-drag snapshot, just refresh the merge timestamp.
            undoStack.removeLast()
            undoStack.addLast(last.copy(timestampMs = nowMs))
        } else {
            undoStack.addLast(Entry(current, coalesceKey, nowMs))
            while (undoStack.size > maxSteps) undoStack.removeFirst()
        }
        current = next
        return current
    }

    fun undo(): Recipe? {
        val entry = undoStack.removeLastOrNull() ?: return null
        redoStack.addLast(current)
        current = entry.recipe
        return current
    }

    fun redo(): Recipe? {
        val next = redoStack.removeLastOrNull() ?: return null
        undoStack.addLast(Entry(current, null, 0L))
        while (undoStack.size > maxSteps) undoStack.removeFirst()
        current = next
        return current
    }
}
