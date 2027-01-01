package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class LocalXmpStorageTest {
    @Test fun normalizedFieldsAndHistoricalMarkersRemainExact(){
        val fields=List(xmpFieldLabels.size){i->when(i){0->"标题🎞\u0000";1->"描述\n内容";16->"版权";else->""}}
        val raw=LocalXmpStorage.encode(fields)!!
        assertEquals(fields,LocalXmpStorage.decode("1$raw"))
        assertEquals(fields,LocalXmpStorage.decode("1$raw\u001funexpected historical extra"))
        assertNull(LocalXmpStorage.encode(emptyList()))
        assertTrue(LocalXmpStorage.decode(null).all{it.isEmpty()})
        assertTrue(LocalXmpStorage.decode("0").all{it.isEmpty()})
        assertTrue(LocalXmpStorage.decode("1").all{it.isEmpty()})
        assertTrue(runCatching{LocalXmpStorage.decode("2")}.exceptionOrNull() is LocalXmpStorage.Invalid)
        assertTrue(runCatching{LocalXmpStorage.decode("z")}.isFailure)
    }
    @Test fun localByteLimitIsExactAndRejectsReservedSeparator(){
        val remaining=LocalXmpStorage.MAX_BYTES-(xmpFieldLabels.size-1)
        val exact=LocalXmpStorage.encode(listOf("a".repeat(remaining)))!!
        assertEquals(LocalXmpStorage.MAX_BYTES,exact.toByteArray(Charsets.UTF_8).size)
        assertTrue(runCatching{LocalXmpStorage.encode(listOf("a".repeat(remaining+1)))}.exceptionOrNull() is LocalXmpStorage.Invalid)
        assertTrue(runCatching{LocalXmpStorage.encode(listOf("海".repeat(remaining/3+1)))}.exceptionOrNull() is LocalXmpStorage.Invalid)
        assertTrue(runCatching{LocalXmpStorage.encode(listOf("bad\u001ffield"))}.exceptionOrNull() is LocalXmpStorage.Invalid)
    }
    @Test fun localLargeReadDoesNotWeakenExistingExportLimit(){
        val value="海".repeat(220000)
        val local=LocalXmpStorage.encode(listOf(value))!!
        val loaded=LocalXmpStorage.decode("1$local")
        assertEquals(value,loaded[0]);assertTrue(runCatching{QueuedXmpSnapshot.capture(loaded)}.isFailure)
    }
}