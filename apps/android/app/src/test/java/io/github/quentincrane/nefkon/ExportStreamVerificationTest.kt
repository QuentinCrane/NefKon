package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import java.io.*
import java.security.MessageDigest
import kotlin.random.Random

class ExportStreamVerificationTest {
    private val bytes=Random(42).nextBytes(131072*3+17)
    private fun sha(input:ByteArray)=MessageDigest.getInstance("SHA-256").digest(input).joinToString(""){"%02x".format(it)}

    @Test fun freshCopyHashesExactWrittenBytesAndDoesNotReadLocalSourceTwice() {
        var opens=0
        val verification=ExportStreamVerification{opens++;bytes.inputStream()}
        val out=ByteArrayOutputStream()
        val actual=verification.copyTo(out)
        assertArrayEquals(bytes,out.toByteArray())
        assertEquals(sha(bytes),actual)
        assertEquals(actual,verification.expectedHash())
        assertEquals(actual,streamSha256(out.toByteArray().inputStream()))
        assertEquals(1,opens)
    }
    @Test fun recoveryReadsExistingLocalHashOnlyOnceAndChecksSourceHasNotChanged() {
        var opens=0;var current=bytes
        val verification=ExportStreamVerification{opens++;current.inputStream()}
        val expected=verification.expectedHash()
        assertEquals(expected,verification.expectedHash());assertEquals(1,opens)
        val output=ByteArrayOutputStream()
        assertEquals(expected,verification.copyTo(output));assertEquals(2,opens)
        assertArrayEquals(bytes,output.toByteArray())
        current=bytes.copyOf().also{it[0]=(it[0].toInt() xor 1).toByte()}
        assertTrue(runCatching{verification.copyTo(ByteArrayOutputStream())}.isFailure)
        assertEquals(expected,verification.expectedHash());assertEquals(3,opens)
    }
    @Test fun failedPartialCopyDoesNotRecordDigest() {
        var opens=0;var writes=0
        val verification=ExportStreamVerification{opens++;bytes.inputStream()}
        val output=object:OutputStream(){
            override fun write(b:Int){error("unexpected single byte")}
            override fun write(b:ByteArray,off:Int,len:Int){if(++writes==2)throw IOException("fault")}
        }
        assertTrue(runCatching{verification.copyTo(output)}.exceptionOrNull() is IOException)
        assertEquals(1,opens)
        assertEquals(sha(bytes),verification.expectedHash())
        assertEquals(2,opens)
    }
    @Test fun intermittentZeroReadStillCopiesEveryByteExactlyOnce() {
        val backing=bytes.inputStream()
        val source=object:InputStream(){
            var zero=true
            override fun read()=backing.read()
            override fun read(b:ByteArray,off:Int,len:Int):Int =
                if(zero){zero=false;0}else{zero=true;backing.read(b,off,len)}
        }
        val out=ByteArrayOutputStream()
        assertEquals(sha(bytes),streamSha256(source,out))
        assertArrayEquals(bytes,out.toByteArray())
    }
    @Test fun emptyInputFailsWithoutHashAndCancellationStillWorks() {
        assertTrue(runCatching{streamSha256(ByteArray(0).inputStream())}.isFailure)
        var checks=0
        val out=ByteArrayOutputStream()
        val failure=runCatching{
            streamSha256(bytes.inputStream(),out){if(++checks==2)throw java.util.concurrent.CancellationException()}
        }.exceptionOrNull()
        assertTrue(failure is java.util.concurrent.CancellationException)
        assertEquals(131072,out.size())
    }
    @Test fun independentProviderReadDetectsCorruptedCopy() {
        val verification=ExportStreamVerification{bytes.inputStream()}
        val out=ByteArrayOutputStream()
        val expected=verification.copyTo(out)
        val received=out.toByteArray().also{it[it.lastIndex]=(it.last().toInt() xor 1).toByte()}
        assertNotEquals(expected,streamSha256(received.inputStream()))
        assertEquals(expected,verification.expectedHash())
    }

    /** Optional real-host performance check. No Android-device or cold-disk claim.
     * Every run verifies both SHA and the exact local byte count; owned temp
     * copies are removed immediately. */
    @Test fun actualExportStreamBenchmarkWhenRequested(){
        val filename=System.getenv("NEFKON_EXPORT_STREAM_BENCH_FILE")?:return
        val root=File(checkNotNull(System.getenv("NEFKON_EXPORT_STREAM_BENCH_DIR")))
        root.mkdirs()
        val source=File(filename)
        assertTrue(source.isFile && source.length()>1024*1024)
        val expected=source.inputStream().use{streamSha256(it)}
        val rows=mutableListOf("round,variant,elapsed_ms,local_bytes,output_bytes,sha256")
        fun run(round:Int,new:Boolean){
            var readBytes=0L
            fun countedInput()=object:FilterInputStream(source.inputStream()){
                override fun read():Int=super.read().also{if(it>=0)readBytes++}
                override fun read(b:ByteArray,off:Int,len:Int):Int=super.read(b,off,len).also{if(it>0)readBytes+=it}
            }
            val target=File.createTempFile("stream-export-", ".tif",root)
            try{
                val t=System.nanoTime()
                val computed=if(new){
                    val verification=ExportStreamVerification{countedInput()}
                    target.outputStream().use{verification.copyTo(it)}
                    verification.expectedHash()
                }else{
                    val hash=countedInput().use{streamSha256(it)}
                    target.outputStream().use{out->countedInput().use{it.copyTo(out)}}
                    hash
                }
                val verified=target.inputStream().use{streamSha256(it)}
                val ms=(System.nanoTime()-t)/1e6
                assertEquals(expected,computed);assertEquals(expected,verified)
                assertEquals(source.length(),target.length())
                assertEquals(source.length()*(if(new)1 else 2),readBytes)
                rows+="$round,${if(new)"new"else"old"},$ms,$readBytes,${target.length()},$verified"
            }finally{check(target.delete())}
        }
        run(-1,false);run(-1,true)
        repeat(5){round->if(round%2==0){run(round,false);run(round,true)}else{run(round,true);run(round,false)}}
        assertEquals(expected,source.inputStream().use{streamSha256(it)})
        File(root,"actual-export-stream.csv").writeText(rows.joinToString("\n")+"\n")
    }
}