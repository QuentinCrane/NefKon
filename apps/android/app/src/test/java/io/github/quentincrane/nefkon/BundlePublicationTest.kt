package io.github.quentincrane.nefkon

import java.io.*
import java.util.concurrent.CancellationException
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class BundlePublicationTest {
    @get:Rule val folder=TemporaryFolder()
    private fun zip():File=folder.newFile("bundle.zip").also{file->
        ZipOutputStream(file.outputStream()).use{out->
            for((name,body) in listOf("manifest.json" to """{"version":2,"photos":[]}""","README.txt" to "hand off")){
                out.putNextEntry(ZipEntry(name));out.write(body.toByteArray());out.closeEntry()
            }
        }
    }

    @Test fun independentlyReopensCompletedArchiveAndPreservesExactBytes(){
        val source=zip();val dest=folder.newFile("provider.zip");var writes=0;var reads=0
        val sha=publishVerifiedBundle(source,{writes++;dest.outputStream()},{reads++;dest.inputStream()})
        assertEquals(1,writes);assertEquals(1,reads)
        assertEquals(source.inputStream().use{streamSha256(it)},sha)
        assertArrayEquals(source.readBytes(),dest.readBytes())
        assertEquals(setOf("manifest.json","README.txt"),dest.inputStream().use{readBundleZipEntries(it)}.keys)
    }
    @Test fun corruptAndUnavailableProviderNeverReportSuccess(){
        val source=zip();val out=ByteArrayOutputStream()
        assertTrue(runCatching{publishVerifiedBundle(source,{out},{out.toByteArray().also{it[0]=(it[0].toInt() xor 1).toByte()}.inputStream()})}.isFailure)
        assertTrue(runCatching{publishVerifiedBundle(source,{null},{error("must not read")})}.isFailure)
        assertTrue(runCatching{publishVerifiedBundle(source,{ByteArrayOutputStream()},{null})}.isFailure)
    }
    @Test fun invalidStageAndPreexistingCancellationDoNotOpenProvider(){
        val empty=folder.newFile("empty.zip")
        var opened=false
        assertTrue(runCatching{publishVerifiedBundle(empty,{opened=true;ByteArrayOutputStream()},{null})}.isFailure)
        assertFalse(opened)
        val source=zip()
        assertTrue(runCatching{publishVerifiedBundle(source,{opened=true;ByteArrayOutputStream()},{null}){throw CancellationException()}}.exceptionOrNull() is CancellationException)
        assertFalse(opened)
    }
    @Test fun midCopyCancellationAndWriteFaultDoNotStartReadBack(){
        val source=folder.newFile("large.zip").also{it.writeBytes(ByteArray(393447){(it%255).toByte()})}
        var read=false;var checks=0;val out=ByteArrayOutputStream()
        assertTrue(runCatching{publishVerifiedBundle(source,{out},{read=true;null}){if(++checks==4)throw CancellationException()}}.exceptionOrNull() is CancellationException)
        assertEquals(131072,out.size());assertFalse(read)
        val fault=object:OutputStream(){override fun write(b:Int){throw IOException("provider fault")}}
        assertTrue(runCatching{publishVerifiedBundle(source,{fault},{read=true;null})}.exceptionOrNull() is IOException)
        assertFalse(read)
    }
    @Test fun writerUsesSameCountTotalAndPerEntryCaps(){
        val budget=BundleWriteBudget(3,20)
        budget.add("one",10);budget.add("two",10)
        assertTrue(runCatching{budget.add("three",1)}.isFailure)
        budget.add("zero",0)
        assertTrue(runCatching{budget.add("four",0)}.isFailure)
        assertTrue(runCatching{BundleWriteBudget().add("manifest.json",bundleEntryLimit("manifest.json")+1)}.isFailure)
        assertTrue(runCatching{BundleWriteBudget().add("x.nkmask",bundleEntryLimit("x.nkmask")+1)}.isFailure)
        assertTrue(runCatching{BundleWriteBudget().add("recipe.toml",bundleEntryLimit("recipe.toml")+1)}.isFailure)
    }
}
