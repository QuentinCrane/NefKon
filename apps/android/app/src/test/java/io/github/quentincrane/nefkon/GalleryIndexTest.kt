package io.github.quentincrane.nefkon

import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** JVM fixtures use the production pure inventory implementation, without Android Uri stubs. */
class GalleryIndexTest {
    private data class TestPhoto(
        val id: Int, val key: String, val name: String, val folder: String,
        val bytes: Long = 1, val modifiedMs: Long = 0
    ) {
        val ext = name.substringAfterLast('.', "").lowercase()
        val raw = ext == "nef" || ext == "nrw"
        val jpeg = ext == "jpg" || ext == "jpeg"
        fun inventory() = GalleryFile(this, key, name, folder, ext, bytes, modifiedMs)
    }
    private data class Item(val photo: TestPhoto, val pairedJpeg: TestPhoto? = null)

    // Reference: r33 Metadata.pairPhotos, MainActivity.Workspace filter and
    // TabletWorkspace.orderedBy, using equivalent plain JVM photo records.
    private fun referencePair(photos: List<TestPhoto>, mergePairs: Boolean): List<Item> {
        if (!mergePairs) return photos.map { Item(it) }
        val buckets = HashMap<Pair<String, String>, Pair<MutableList<TestPhoto>, MutableList<TestPhoto>>>()
        for (p in photos) {
            val stem = p.name.substringBeforeLast('.').lowercase(Locale.ROOT)
            val bucket = buckets.getOrPut(p.folder to stem) { mutableListOf<TestPhoto>() to mutableListOf() }
            if (p.raw) bucket.first += p
            else if (p.jpeg) bucket.second += p
        }
        val paired = HashMap<String, TestPhoto>()
        val hidden = HashSet<String>()
        for ((raws, jpgs) in buckets.values) {
            if (raws.size == 1 && jpgs.size == 1) {
                paired[raws[0].key] = jpgs[0]
                hidden += jpgs[0].key
            }
        }
        return photos.filter { it.key !in hidden }.map { Item(it, paired[it.key]) }
    }

    private fun referenceVisible(
        photos: List<TestPhoto>, mergePairs: Boolean, query: String, folder: String, order: Int,
        mark: (TestPhoto) -> Mark, matches: (TestPhoto, Mark) -> Boolean
    ): List<Item> {
        val paired = referencePair(photos, mergePairs)
        val filtered = paired.filter { item ->
            val p = item.photo
            val current = mark(p)
            p.folder.startsWith(folder) && (p.folder + p.name).contains(query, true) && matches(p, current)
        }
        val plain = filtered.map { it.photo }
        val ordered = when (order) {
            0 -> plain.sortedBy { it.name.lowercase() }
            1 -> plain.sortedByDescending { it.name.lowercase() }
            2 -> plain.sortedWith(compareByDescending<TestPhoto> { it.modifiedMs }.thenBy { it.name.lowercase() })
            3 -> plain.sortedWith(compareBy<TestPhoto> { it.modifiedMs }.thenBy { it.name.lowercase() })
            4 -> plain.sortedWith(compareByDescending<TestPhoto> { mark(it).stars }.thenBy { it.name.lowercase() })
            5 -> plain.sortedWith(compareBy<TestPhoto> { mark(it).stars }.thenBy { it.name.lowercase() })
            6 -> plain.sortedWith(compareBy<TestPhoto> { mark(it).label }.thenBy { it.name.lowercase() })
            7 -> plain.sortedWith(compareByDescending<TestPhoto> { mark(it).label }.thenBy { it.name.lowercase() })
            8 -> plain.sortedWith(compareBy<TestPhoto> { it.bytes }.thenBy { it.name.lowercase() })
            9 -> plain.sortedWith(compareByDescending<TestPhoto> { it.bytes }.thenBy { it.name.lowercase() })
            10 -> plain.sortedWith(compareBy<TestPhoto> { it.ext }.thenBy { it.name.lowercase() })
            11 -> plain.sortedWith(compareByDescending<TestPhoto> { mark(it).edited }.thenBy { it.name.lowercase() })
            else -> plain
        }
        val pairLookup = filtered.associateBy { it.photo.key }
        return ordered.map { pairLookup.getValue(it.key) }
    }

    private fun indexed(photos: List<TestPhoto>, mergePairs: Boolean) =
        GalleryIndex(photos.map { it.inventory() }, mergePairs, ::Item)

    private fun mixedPhotos() = listOf(
        TestPhoto(0, "a", "A.NEF", "旅行/", 8, 3),
        TestPhoto(1, "b", "a.jpeg", "旅行/", 2, 3),
        TestPhoto(2, "c", "A.JPG", "别处/", 2, 4),
        TestPhoto(3, "d", "B.NEF", "旅行/", 8, 2),
        TestPhoto(4, "e", "b.NRW", "旅行/", 8, 3),
        TestPhoto(5, "f", "B.jpg", "旅行/", 2, 2),
        TestPhoto(6, "g", "i.NEF", "I/", 10, 8),
        TestPhoto(7, "h", "İ.jpg", "I/", 3, 8),
        TestPhoto(8, "i", "ı.png", "İ/", 9, 5),
        TestPhoto(9, "j", "Σ.tiff", "希腊/", 9, 7),
        TestPhoto(10, "k", "ς.NEF", "希腊/", 10, 7),
        TestPhoto(11, "l", "ß.JPG", "德语/", 3, 0),
        TestPhoto(12, "m", "Å.NEF", "旅行/", 8, 2),
        TestPhoto(13, "m", "z.NRW", "别处/", 7, 1), // repeated identity, different name/path
        TestPhoto(14, "b", "q.PNG", "别处/", 7, 1), // key of a hidden paired JPEG
        TestPhoto(15, "n", "same.JPG", "旅行/", 1, 1),
        TestPhoto(16, "o", "SAME.jpg", "旅行/", 1, 1),
        TestPhoto(17, "p", "同名.jpg", "旅行/", 1, 1),
        TestPhoto(18, "q", "同名.jpg", "旅行/", 1, 1),
        TestPhoto(19, "x", "z.jpg", "别处/", 7, 1)
    )

    @Test fun allOrdersMatchOldPairingFilteringUnicodeAndDuplicateKeys() {
        val photos = mixedPhotos()
        val empty = Recipe()
        val marks = photos.associate { p -> p.key to Mark(stars = p.id % 7 - 1, label = p.id % 10,
            protected = p.id % 3 == 1, recipe = empty, edited = p.id % 4 == 0) }.toMutableMap()
        val mark: (TestPhoto) -> Mark = { marks.getValue(it.key) }
        val predicates = listOf<(TestPhoto, Mark) -> Boolean>(
            { _, _ -> true }, { p, _ -> p.raw }, { p, _ -> p.jpeg },
            { _, m -> m.stars >= 2 && !m.protected }, { p, m -> p.ext == "png" || m.edited },
            { _, m -> m.label in setOf(1, 3, 7) }
        )
        for (merge in listOf(false, true)) {
            val index = indexed(photos, merge)
            for (order in -1..12) for (query in listOf("", "a", "I", "İ", "ı", "σ", "Σ", "ß", "同", "旅行/", "没找到")) {
                for (folder in listOf("", "旅行/", "I/")) for (predicate in predicates) {
                    assertEquals(referenceVisible(photos, merge, query, folder, order, mark, predicate),
                        index.visible(query, folder, order, mark, predicate))
                }
            }
            // Marks and filters are not cached; changing them with a warm index
            // may change both membership and stable ordering, not just labels.
            marks["a"] = Mark(stars = 5, label = 9, protected = false, recipe = empty, edited = true)
            marks["m"] = Mark(stars = -1, label = 0, protected = true, recipe = empty, edited = false)
            for (order in 0..11) for (predicate in predicates) {
                assertEquals(referenceVisible(photos, merge, "", "", order, mark, predicate),
                    index.visible("", "", order, mark, predicate))
            }
        }
        val original = indexed(photos, true)
        val changed = photos.filterNot { it.id == 1 } + TestPhoto(99, "new", "a.JPG", "旅行/", 11, 9)
        marks["new"] = Mark(recipe = empty)
        val updated = indexed(changed, true)
        val everything: (TestPhoto, Mark) -> Boolean = { _, _ -> true }
        assertEquals(referenceVisible(changed, true, "", "", 0, mark, everything), updated.visible("", "", 0, mark, everything))
        assertEquals(referenceVisible(photos, true, "", "", 0, mark, everything), original.visible("", "", 0, mark, everything))
        assertTrue(updated.visible("", "", 0, mark, everything).any { it.pairedJpeg?.key == "new" })
    }

    @Test fun fiftyThousandWarmEntriesBenchmarkWithExactResults() {
        val photos = List(50_000) { i ->
            val stem = (i / 2).toString().padStart(5, '0')
            val ext = if (i % 2 == 0) "NEF" else "jpg"
            TestPhoto(i, "id-$i", if (i % 17 == 0) "Photo${stem}.$ext" else "photo${stem}.$ext",
                "批次${(i / 2) % 23}/", (i % 11 + 1).toLong(), (i % 57).toLong())
        }
        val defaultRecipe = Recipe()
        val states = List(42) { n -> Mark(stars = n % 7 - 1, label = n % 10, recipe = defaultRecipe, edited = n % 2 == 0) }
        val mark: (TestPhoto) -> Mark = { states[it.id % states.size] }
        val all: (TestPhoto, Mark) -> Boolean = { _, _ -> true }
        val index = indexed(photos, true)
        // Warm the exact tested implementations and validate all sorts on 50k.
        for (sort in 0..11) assertEquals(referenceVisible(photos, true, "", "", sort, mark, all), index.visible("", "", sort, mark, all))
        for (query in listOf("", "photo012")) {
            val expected = referenceVisible(photos, true, query, "", 0, mark, all)
            val oldTimes = mutableListOf<Long>()
            val newTimes = mutableListOf<Long>()
            repeat(10) { round ->
                repeat(2) { offset ->
                    val old = (round + offset) % 2 == 0
                    val start = System.nanoTime()
                    val actual = if (old) referenceVisible(photos, true, query, "", 0, mark, all)
                        else index.visible(query, "", 0, mark, all)
                    val duration = System.nanoTime() - start
                    assertEquals(expected, actual)
                    (if (old) oldTimes else newTimes).add(duration)
                }
            }
            fun median(values: List<Long>) = values.sorted().let { (it[4] + it[5]) / 2_000_000.0 }
            println("gallery 50k warm query='$query' old=${median(oldTimes)}ms new=${median(newTimes)}ms exact=${expected.size}")
        }
    }
}
