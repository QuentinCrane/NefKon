package io.github.quentincrane.nefkon

import java.io.InputStream
import java.io.ByteArrayOutputStream

/** Desktop TOML is untrusted. A failed shared Rust schema check is a rejected
 * import, not a reason to fall back to the more permissive UI parser. */
internal object DesktopRecipeImport {
    private const val MAX = 65536

    fun readBounded(input: InputStream): ByteArray? {
        val output = ByteArrayOutputStream(8192)
        val block = ByteArray(8192)
        var remaining = MAX + 1
        while (remaining > 0) {
            val n = input.read(block, 0, minOf(block.size, remaining))
            if (n < 0) break
            if (n == 0) {
                val byte = input.read()
                if (byte < 0) break
                output.write(byte)
                remaining--
            } else {
                output.write(block, 0, n)
                remaining -= n
            }
        }
        if (output.size() !in 1..MAX) return null
        return output.toByteArray()
    }

    fun parse(input: InputStream, normalize: (ByteArray) -> ByteArray?): ParsedRecipeDoc? {
        val bytes = readBounded(input) ?: return null
        val normalized = normalize(bytes) ?: return null
        if (normalized.size !in 1..MAX) return null
        return Recipe.parseDocument(normalized.toString(Charsets.UTF_8))
    }
}
