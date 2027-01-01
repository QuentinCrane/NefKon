package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

class BundleZipEntriesTest {
    private fun zip(vararg entries:Pair<String,ByteArray>):ByteArray=ByteArrayOutputStream().use{out->
        ZipOutputStream(out).use{zip->for((name,bytes)in entries){zip.putNextEntry(ZipEntry(name));zip.write(bytes);zip.closeEntry()}}
        out.toByteArray()
    }
    @Test fun payloadAndNormalizedPathsPreservePreviouslyAcceptedEntries(){
        val valid=byteArrayOf(1,2,3)
        val bytes=zip("manifest.json" to valid,"/folder\\recipe.toml" to valid,"../ignored.txt" to byteArrayOf(9),"directory/" to byteArrayOf(8))
        val got=readBundleZipEntries(bytes.inputStream(),maxBytes=16)
        assertEquals(setOf("manifest.json","folder/recipe.toml"),got.keys)
        assertArrayEquals(valid,got.getValue("manifest.json"));assertArrayEquals(valid,got.getValue("folder/recipe.toml"))
    }
    @Test fun ignoredPathAndDirectoryCannotBypassDecompressedBudget(){
        for(path in listOf("../ignored.txt","directory/","blank//x.txt")){
            val bytes=zip("manifest.json" to ByteArray(16),path to ByteArray(4096))
            assertTrue(path,runCatching{readBundleZipEntries(bytes.inputStream(),maxBytes=1024)}.isFailure)
        }
        val exact=zip("one" to ByteArray(15),"../ignored" to ByteArray(1))
        assertEquals(15,readBundleZipEntries(exact.inputStream(),maxBytes=16).getValue("one").size)
        assertTrue(runCatching{readBundleZipEntries(exact.inputStream(),maxBytes=15)}.isFailure)
    }
    @Test fun duplicateNormalizedPathsAndEntryCountFailClosed(){
        val bytes=zip("x\\a" to byteArrayOf(1),"x/a" to byteArrayOf(2))
        assertTrue(runCatching{readBundleZipEntries(bytes.inputStream())}.isFailure)
        val two=zip("manifest.json" to byteArrayOf(1),"../ignored" to byteArrayOf(2))
        assertTrue(runCatching{readBundleZipEntries(two.inputStream(),maxEntries=1)}.isFailure)
        assertTrue(runCatching{readBundleZipEntries(zip("a" to ByteArray(4*1024*1024+1)).inputStream())}.isFailure)
    }
    @Test fun cancellationInterruptsIgnoredPayloadRead(){
        val data=zip("../ignored" to ByteArray(65536))
        var checks=0
        val result=runCatching{readBundleZipEntries(data.inputStream(),checkActive={if(++checks==4)throw kotlinx.coroutines.CancellationException("cancel")})}
        assertTrue(result.exceptionOrNull() is kotlinx.coroutines.CancellationException);assertEquals(4,checks)
    }
    @Test fun onePassIndexMatchesPriorExactDirectChildrenAndOrder(){
        val a="a".repeat(64);val b="b".repeat(64);val c="c".repeat(64);val prefix="d/NefKon Masks/DSC.NEF/"
        val bytes=byteArrayOf(1,2,3)
        val files=linkedMapOf(prefix+b+".nkmask" to bytes,prefix+a+".nkmask" to byteArrayOf(4),prefix+"child/"+c+".nkmask" to bytes,prefix+a.uppercase()+".nkmask" to bytes,prefix+a+".NKMASK" to bytes,"other/"+a+".nkmask" to bytes)
        val old=files.filterKeys{it.startsWith(prefix)&&it.removePrefix(prefix).matches(Regex("[0-9a-f]{64}\\.nkmask"))}.mapKeys{it.key.removePrefix(prefix).removeSuffix(".nkmask")}
        val index=BundleMaskIndex(files);val got=index.assets(prefix)
        assertEquals(old,got);assertEquals(listOf(b,a),got.keys.toList());assertSame(bytes,got[b]);assertTrue(index.assets("absent/").isEmpty())
        assertTrue(runCatching{(got as MutableMap).clear()}.isFailure)
    }
}