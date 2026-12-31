package io.github.quentincrane.nefkon

/** Bind first-screen keys without scanning or parsing the rest of the shelf. */
internal data class ShelfSelection(val where: String, val args: List<String>)

internal fun shelfSelection(tree: String?, keys: Collection<String>? = null): ShelfSelection {
    val where = if (tree == null) "hash <> ''" else "tree=? AND visible=1"
    val args = listOfNotNull(tree)
    if (keys == null) return ShelfSelection(where, args)
    val distinct = keys.distinct()
    require(distinct.size <= 512)
    if (distinct.isEmpty()) return ShelfSelection("$where AND 0", args)
    val placeholders = distinct.joinToString(",") { "?" }
    return ShelfSelection("$where AND k IN ($placeholders)", args + distinct)
}
