package io.github.quentincrane.nefkon

import java.io.InputStream

/** Desktop TOML is untrusted. A failed shared Rust schema check is a rejected
 * import, not a reason to fall back to the more permissive UI parser. */
internal object DesktopRecipeImport {
    private const val MAX = 65536

    fun readBounded(input: InputStream): ByteArray? = readBoundedScanPayload(input, MAX)

    fun parse(input: InputStream, normalize: (ByteArray) -> ByteArray?): ParsedRecipeDoc? {
        return parse(input,normalize,{})
    }

    fun parse(input:InputStream,normalize:(ByteArray)->ByteArray?,checkActive:()->Unit):ParsedRecipeDoc? {
        val bytes = readBoundedScanPayload(input, MAX, checkActive) ?: return null
        val normalized = normalize(bytes) ?: return null
        checkActive()
        if (normalized.size !in 1..MAX) return null
        return Recipe.parseDocument(normalized.toString(Charsets.UTF_8))
    }
}
