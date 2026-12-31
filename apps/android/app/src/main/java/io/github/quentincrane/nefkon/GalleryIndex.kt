package io.github.quentincrane.nefkon

import java.util.Locale

/** Immutable inventory inputs. No recipe, mark or query state is cached here. */
internal data class GalleryFile<T>(
    val photo: T,
    val key: String,
    val name: String,
    val folder: String,
    val ext: String,
    val bytes: Long,
    val modifiedMs: Long
) {
    val raw = ext == "nef" || ext == "nrw"
    val jpeg = ext == "jpg" || ext == "jpeg"
}

internal fun Photo.galleryFile() = GalleryFile(this, key, name, folder, ext, bytes, modifiedMs)

internal data class InventoryPair<T>(val file: GalleryFile<T>, val jpeg: GalleryFile<T>? = null)

/** Only merge unambiguous RAW/JPEG pairs in the same exact folder. */
internal fun <T> pairInventory(files: List<GalleryFile<T>>, mergePairs: Boolean): List<InventoryPair<T>> {
    if (!mergePairs) return files.map { InventoryPair(it) }
    val buckets = HashMap<Pair<String, String>, Pair<MutableList<GalleryFile<T>>, MutableList<GalleryFile<T>>>>()
    for (f in files) {
        val stem = f.name.substringBeforeLast('.').lowercase(Locale.ROOT)
        val bucket = buckets.getOrPut(f.folder to stem) { mutableListOf<GalleryFile<T>>() to mutableListOf() }
        if (f.raw) bucket.first += f
        else if (f.jpeg) bucket.second += f
    }
    val paired = HashMap<String, GalleryFile<T>>()
    val hidden = HashSet<String>()
    for ((raws, jpgs) in buckets.values) {
        if (raws.size == 1 && jpgs.size == 1) {
            paired[raws[0].key] = jpgs[0]
            hidden += jpgs[0].key
        }
    }
    return files.filter { it.key !in hidden }.map { InventoryPair(it, paired[it.key]) }
}

/** Reused between query, filter, sort and rating changes; rebuild on inventory/pair-mode changes. */
internal class GalleryIndex<T, I>(
    files: List<GalleryFile<T>>,
    mergePairs: Boolean,
    createItem: (T, T?) -> I
) {
    private data class Entry<T, I>(val file: GalleryFile<T>, val item: I, val sortName: String, val searchText: String)
    private data class Matched<T, I>(val entry: Entry<T, I>, val mark: Mark)

    private val entries = pairInventory(files, mergePairs).map { pair ->
        val f = pair.file
        Entry(f, createItem(f.photo, pair.jpeg?.photo), f.name.lowercase(), f.folder + f.name)
    }
    private val uniqueKeys = entries.mapTo(HashSet(entries.size)) { it.file.key }.size == entries.size

    fun visible(
        query: String,
        folder: String,
        sort: Int,
        mark: (T) -> Mark,
        matches: (T, Mark) -> Boolean
    ): List<I> {
        val filtered = ArrayList<Matched<T, I>>()
        for (entry in entries) {
            val f = entry.file
            // Keep Kotlin's ignoreCase=true semantics (Unicode char-folding is
            // not equivalent to lowercasing the whole query or candidate).
            if (!f.folder.startsWith(folder) || !entry.searchText.contains(query, true)) continue
            val current = mark(f.photo)
            if (matches(f.photo, current)) filtered += Matched(entry, current)
        }
        // The old filtered.associateBy(key) was last-wins in input order. Preserve
        // that exact behavior even for ambiguous inventories with duplicate keys.
        val lookup = if (uniqueKeys) null else filtered.associateBy { it.entry.file.key }
        val comparator = when (sort) {
            0 -> compareBy<Matched<T, I>> { it.entry.sortName }
            1 -> compareByDescending<Matched<T, I>> { it.entry.sortName }
            2 -> compareByDescending<Matched<T, I>> { it.entry.file.modifiedMs }.thenBy { it.entry.sortName }
            3 -> compareBy<Matched<T, I>> { it.entry.file.modifiedMs }.thenBy { it.entry.sortName }
            4 -> compareByDescending<Matched<T, I>> { it.mark.stars }.thenBy { it.entry.sortName }
            5 -> compareBy<Matched<T, I>> { it.mark.stars }.thenBy { it.entry.sortName }
            6 -> compareBy<Matched<T, I>> { it.mark.label }.thenBy { it.entry.sortName }
            7 -> compareByDescending<Matched<T, I>> { it.mark.label }.thenBy { it.entry.sortName }
            8 -> compareBy<Matched<T, I>> { it.entry.file.bytes }.thenBy { it.entry.sortName }
            9 -> compareByDescending<Matched<T, I>> { it.entry.file.bytes }.thenBy { it.entry.sortName }
            10 -> compareBy<Matched<T, I>> { it.entry.file.ext }.thenBy { it.entry.sortName }
            11 -> compareByDescending<Matched<T, I>> { it.mark.edited }.thenBy { it.entry.sortName }
            else -> null
        }
        if (comparator != null) filtered.sortWith(comparator)
        return filtered.map { (lookup?.getValue(it.entry.file.key) ?: it).entry.item }
    }
}
