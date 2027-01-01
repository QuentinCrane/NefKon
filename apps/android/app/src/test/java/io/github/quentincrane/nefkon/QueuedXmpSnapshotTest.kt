package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import java.io.File

class QueuedXmpSnapshotTest {
    private val before=List(xmpFieldLabels.size){index->when(index){
        0->"排队标题";1->"说明\t制表符\n换行";2->"甲\n乙";3->"星空\n夜景";4->"版权所有";else->""
    }}
    private val changed=before.toMutableList().also{it[0]="后来改过";it[3]="不应进入旧任务"}
    private val base=ExportOptions().encode(forceColorFields=true)

    @Test fun snapshotsAreAppendOnlyAndOldOptionsStillParseExactly() {
        val variants=listOf(ExportOptions(),ExportOptions(format=3,keepExif=false,prefix="前缀"),
            ExportOptions(format=1,colorSpace=1,embedIcc=true),ExportOptions(format=2,colorSpace=3,
                iccUri="content://fixture/icc",iccSha256="A".repeat(64),embedIcc=false))
        val payload=QueuedXmpSnapshot.capture(before)
        for(options in variants) {
            assertNull(QueuedXmpSnapshot.decode(options.encode()))
            val padded=options.encode(forceColorFields=true)
            assertEquals(14,padded.split('\t').size)
            val queued=QueuedXmpSnapshot.append(padded,payload)
            assertEquals(options,ExportOptions.parse(queued,"export"))
            assertEquals(payload,QueuedXmpSnapshot.decode(queued))
        }
    }
    @Test fun onceQueuedNeverReadCurrentMetadataEvenOnRepeatedRetry() {
        val queued=QueuedXmpSnapshot.append(base,QueuedXmpSnapshot.capture(before))
        val snapshot=QueuedXmpSnapshot.decode(queued)
        var reads=0
        repeat(3){
            val resolved=QueuedXmpSnapshot.resolve(true,snapshot){reads++;changed}
            assertArrayEquals(before.joinToString("\u001f").toByteArray(),resolved)
        }
        assertEquals(0,reads)
        assertNotEquals(QueuedXmpSnapshot.capture(before),QueuedXmpSnapshot.capture(changed))
    }
    @Test fun emptySnapshotIsAnExplicitDecisionNotLegacyFallback() {
        val snapshot=QueuedXmpSnapshot.decode(QueuedXmpSnapshot.append(base,QueuedXmpSnapshot.capture(emptyList())))
        assertEquals("",snapshot)
        assertNull(QueuedXmpSnapshot.resolve(true,snapshot){error("must not read current metadata")})
        assertNull(QueuedXmpSnapshot.resolve(false,"not even validated when disabled"){error("must not read")})
    }
    @Test fun historicalTaskStillResolvesLiveMetadataWithoutSilentMigration() {
        val legacy=ExportOptions().encode()
        assertNull(QueuedXmpSnapshot.decode(legacy));assertNull(QueuedXmpSnapshot.read(legacy).error)
        var reads=0
        assertArrayEquals(changed.joinToString("\u001f").toByteArray(),QueuedXmpSnapshot.resolve(true,null){reads++;changed})
        assertEquals(1,reads)
        assertNull(QueuedXmpSnapshot.resolve(true,null){emptyList()})
    }
    @Test fun corruptOrOversizedSnapshotFailsIndividually() {
        assertNotNull(QueuedXmpSnapshot.read(base+"\txmp64-v1:%%%").error)
        assertNotNull(QueuedXmpSnapshot.read(base+"\tunknown-v2:abc").error)
        assertNotNull(QueuedXmpSnapshot.read(base+"\txmp64-v1:_w").error) // invalid UTF8
        assertTrue(runCatching{QueuedXmpSnapshot.capture(listOf("x".repeat(512*1024+1)))}.isFailure)
        assertTrue(runCatching{QueuedXmpSnapshot.append(base,"invalid number of fields")}.isFailure)
        assertNull(QueuedXmpSnapshot.read(QueuedXmpSnapshot.append(base,QueuedXmpSnapshot.capture(before))).error)
    }
    @Test fun actualSharedExportMetadataPayloadFixtureWhenRequested(){
        val dir=System.getenv("NEFKON_QUEUED_XMP_INTEROP_DIR")?.let(::File)?:return
        dir.mkdirs()
        val raw=QueuedXmpSnapshot.append(base,QueuedXmpSnapshot.capture(before))
        File(dir,"queued-options.txt").writeText(raw)
        File(dir,"queued-xmp.utf8").writeBytes(checkNotNull(QueuedXmpSnapshot.resolve(true,QueuedXmpSnapshot.decode(raw)){changed}))
        File(dir,"live-xmp.utf8").writeBytes(checkNotNull(QueuedXmpSnapshot.resolve(true,null){changed}))
    }
}
