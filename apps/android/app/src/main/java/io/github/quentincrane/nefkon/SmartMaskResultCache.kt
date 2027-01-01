package io.github.quentincrane.nefkon

import java.security.MessageDigest
import java.util.concurrent.atomic.AtomicBoolean

/** Only exact, verified foreground input can reuse an in-memory mask result. */
internal data class SmartMaskCacheKey(
    val sourceSha: String, val rgbSha: String, val modelSha: String,
    val sourceWidth: Int, val sourceHeight: Int, val width: Int, val height: Int,
    val policy: String
) {
    init {
        require(listOf(sourceSha,rgbSha,modelSha).all { it.length == 64 && it.all { c -> c in '0'..'9' || c in 'a'..'f' } })
        require(sourceWidth > 0 && sourceHeight > 0 && width in 1..768 && height in 1..768 && policy.isNotEmpty())
    }
}
internal data class MobileMaskRecognition(val candidates: List<MobileMaskCandidate>, val cached: Boolean)

/** Worker-confined LRU; it never owns a Bitmap or touches committed sidecars. */
internal class SmartMaskResultCache(private val maxEntries: Int = 2, private val maxBytes: Long = DEFAULT_MAX_BYTES) {
    companion object { const val DEFAULT_MAX_BYTES = 6L * 1024 * 1024 }
    private data class Entry(val results: List<MobileMaskCandidate>, val bytes: Long, val valid: AtomicBoolean)
    private val entries = LinkedHashMap<SmartMaskCacheKey, Entry>(maxEntries,.75f,true)
    var retainedBytes = 0L
        private set
    init { require(maxEntries in 1..8 && maxBytes > 0) }
    fun get(key: SmartMaskCacheKey): List<MobileMaskCandidate>? {
        val entry = entries[key] ?: return null
        if (!entry.valid.get()) { remove(key); return null }
        return clone(entry.results)
    }
    fun put(key: SmartMaskCacheKey, results: List<MobileMaskCandidate>, valid: AtomicBoolean): Boolean {
        require(results.size <= 100 && results.all { it.width == key.width && it.height == key.height && it.alpha.size == key.width*key.height })
        val bytes = results.sumOf { it.alpha.size.toLong() }
        if (!valid.get() || bytes > maxBytes) return false
        remove(key)
        while (entries.isNotEmpty() && (entries.size >= maxEntries || retainedBytes + bytes > maxBytes)) remove(entries.entries.first().key)
        entries[key] = Entry(clone(results),bytes,valid)
        retainedBytes += bytes
        if (!valid.get()) { remove(key); return false }
        return true
    }
    fun removeInvalid() { entries.filterValues { !it.valid.get() }.keys.toList().forEach(::remove) }
    private fun remove(key: SmartMaskCacheKey) { entries.remove(key)?.let { retainedBytes -= it.bytes } }
    fun clear() { entries.clear(); retainedBytes = 0 }
    private fun clone(results: List<MobileMaskCandidate>) = results.map { it.copy(alpha = it.alpha.copyOf(), queries = it.queries.toList()) }
}

/** Hash exactly the RGB channel bytes consumed by normalization, not padding/alpha. */
internal fun smartMaskRgbDigest(pixels: IntArray, check: () -> Unit = {}): String {
    val sha = MessageDigest.getInstance("SHA-256")
    val block = ByteArray(3*8192)
    var cursor = 0
    for ((i,pixel) in pixels.withIndex()) {
        if (i % 8192 == 0) check()
        block[cursor++] = (pixel ushr 16).toByte()
        block[cursor++] = (pixel ushr 8).toByte()
        block[cursor++] = pixel.toByte()
        if (cursor == block.size) { sha.update(block); cursor = 0 }
    }
    if (cursor > 0) sha.update(block,0,cursor)
    check()
    return sha.digest().joinToString("") { "%02x".format(it.toInt() and 255) }
}

/** Explicit owner/borrower lifetime: disposing UI never recycles a bitmap while a worker reads it. */
internal class MaskResource<T : Any>(private val value: T, private val dispose: (T) -> Unit) : AutoCloseable {
    private var owner = true
    private var readers = 0
    private var released = false
    @Synchronized fun acquire(): Lease<T>? {
        if (!owner) return null
        readers++
        return Lease(value,::releaseReader)
    }
    override fun close() { val free = synchronized(this) { owner = false; markReleased() }; if (free) dispose(value) }
    private fun releaseReader() { val free = synchronized(this) { check(readers > 0); readers--; markReleased() }; if (free) dispose(value) }
    private fun markReleased(): Boolean {
        if (owner || readers != 0 || released) return false
        released = true
        return true
    }
    class Lease<T : Any>(val value: T, private val release: () -> Unit) : AutoCloseable {
        private val open = AtomicBoolean(true)
        override fun close() { if (open.compareAndSet(true,false)) release() }
    }
}
