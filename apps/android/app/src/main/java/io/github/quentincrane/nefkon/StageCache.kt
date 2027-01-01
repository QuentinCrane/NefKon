package io.github.quentincrane.nefkon

import java.io.File

/** Only app-private, immutable staged copies. The caller serializes access. */
internal class StageCache(private val capacity: Int, private val byteLimit: Long) {
    private data class Entry(val file: File, val digest: String, val bytes: Long, val synced:Boolean)
    private val entries = LinkedHashMap<String, Entry>(capacity, .75f, true)
    init { require(capacity in 1..3 && byteLimit > 0) }
    fun get(key: String, digest: String): File? {
        val entry = entries[key] ?: return null
        if (digest != entry.digest || !entry.file.isFile || entry.file.length() != entry.bytes) {
            forget(key); return null
        }
        return entry.file
    }
    fun put(key: String, file: File, digest: String, synced:Boolean=false) {
        require(file.isFile && file.length() > 0)
        forget(key)
        entries[key] = Entry(file, digest, file.length(), synced)
        // One oversized active source is allowed, as before; never retain another with it.
        while (entries.size > 1 && (entries.size > capacity || entries.values.sumOf { it.bytes } > byteLimit)) {
            forget(entries.entries.first().key)
        }
    }
    /** Only a previously fsynced private stage is eligible. Both its complete
     * bytes and the current source are hashed again; source errors propagate.
     * A changed source is never a cache hit, even when length is unchanged. */
    internal fun verifySynced(key:String,digest:String,expectedBytes:Long,
        hashCached:(File)->String?,hashSource:()->String):VerifiedStage {
        val file=get(key,digest) ?: return VerifiedStage.Miss
        val entry=entries[key] ?: return VerifiedStage.Miss
        if(!entry.synced || (expectedBytes>0 && entry.bytes!=expectedBytes))return VerifiedStage.Miss
        if(hashCached(file)!=digest)return VerifiedStage.Miss
        val actual=hashSource()
        return if(actual==digest)VerifiedStage.Match(file,actual)else VerifiedStage.SourceMismatch(actual)
    }
    fun forget(key: String) { entries.remove(key)?.file?.delete() }
    fun detach(file: File) { entries.entries.removeAll { it.value.file == file } }
    fun clear() { entries.values.forEach { it.file.delete() }; entries.clear() }
}

internal sealed interface VerifiedStage {
    data object Miss:VerifiedStage
    data class Match(val file:File,val digest:String):VerifiedStage
    data class SourceMismatch(val actual:String):VerifiedStage
}

/** Exact previously returned bitmap dimensions; no image content or recipe is retained. */
internal data class PreviewLayout(
    val source: String,
    val mode: DevelopMode,
    val turns: Int,
    val crop: List<Float>,
    val straighten: Float,
    val perspective: List<Float>,
    val distortion: Float,
    val fit: CameraFitState?,
    val bypass: Boolean,
    val cropGroup: Boolean,
    val maxEdge: Int = 1280,
    val colorSpace: Int = 0
) {
    companion object {
        fun of(
            hash: String,
            mode: DevelopMode,
            r: Recipe,
            maxEdge: Int = 1280,
            colorSpace: Int = 0
        ) = PreviewLayout(
            hash, mode, r.turns, r.crop, r.straighten, r.perspective,
            r.distortion, r.cameraFit, r.bypass, r.isGroupEnabled(GROUP_CROP),
            maxEdge, colorSpace
        )
    }
}

internal data class PreviewReport(
    val width: Int,
    val height: Int,
    val status: Int,
    val needsResize: Boolean,
    val wideGamut: Boolean = false
) {
    companion object {
        const val CANCELLED: Long = -1L

        fun fromPacked(packed: Long): PreviewReport? {
            if (packed <= 0L) return null
            val rect = packed.toInt()
            val rawStatus = (packed ushr 32).toInt()
            val w = rect ushr 16
            val h = rect and 65535
            val modeStatus = rawStatus and 0x3fff
            if (w !in 1..1280 || h !in 1..1280 || (rawStatus and 0xffff.inv()) != 0 || modeStatus !in 0..2) {
                return null
            }
            return PreviewReport(
                width = w,
                height = h,
                status = modeStatus,
                needsResize = (rawStatus and 0x8000) != 0,
                wideGamut = (rawStatus and 0x4000) != 0
            )
        }
    }
}
