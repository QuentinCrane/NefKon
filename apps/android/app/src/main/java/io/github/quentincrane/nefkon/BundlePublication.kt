package io.github.quentincrane.nefkon

import java.io.File
import java.io.InputStream
import java.io.OutputStream

/** A completed private archive is copied once. Expected SHA is calculated over
 * the exact bytes written, and success still needs a separate provider read. */
internal fun publishVerifiedBundle(
    staged:File,
    openOutput:()->OutputStream?,
    openDestination:()->InputStream?,
    checkActive:()->Unit={}
):String {
    checkActive()
    val length=staged.length()
    require(staged.isFile && length in 1..MAX_STUDIO_STREAM_BYTES){"配方包为空或超过文件容量限制"}
    val expected=staged.inputStream().use{source->
        checkActive()
        checkNotNull(openOutput()){"无法打开目标配方包"}.use{output->
            streamSha256(source,output,checkActive)
        }
    }
    checkActive()
    val actual=openDestination()?.use{streamSha256(it,checkActive=checkActive)}
    check(actual==expected){"目标配方包未通过读回校验"}
    return expected
}
