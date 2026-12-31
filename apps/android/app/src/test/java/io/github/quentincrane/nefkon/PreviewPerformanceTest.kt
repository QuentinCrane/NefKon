package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import java.io.File
import java.nio.file.Files

class PreviewPerformanceTest {
    @Test fun visualMemoryBudgetRetainsSmallWarmCacheButReleasesUnderPressure() {
        val max = 64 * 1024 * 1024
        assertNull(visualTrimBudget(5, max))
        assertEquals(max / 2, visualTrimBudget(10, max))
        assertEquals(0, visualTrimBudget(15, max))
        assertEquals(max / 4, visualTrimBudget(20, max))
        assertEquals(0, visualTrimBudget(40, max))
        assertEquals(0, visualTrimBudget(80, max))
    }

    @Test fun recentSourcesReusePrivateCopiesAndBudgetEvictsExactly() {
        val dir=Files.createTempDirectory("nefkon-stage-test").toFile()
        try {
            val cache=StageCache(3, 18)
            fun file(n:String,size:Int)=File(dir,n).apply{writeBytes(ByteArray(size){it.toByte()})}
            val a=file("a",6);val b=file("b",6);val c=file("c",6)
            cache.put("a",a,"ha");cache.put("b",b,"hb");cache.put("c",c,"hc")
            assertEquals(a,cache.get("a","ha"))
            val d=file("d",6);cache.put("d",d,"hd")
            assertFalse(b.exists());assertEquals(c,cache.get("c","hc"));assertEquals(a,cache.get("a","ha"))
            // Old digest cannot authorize a source with the same key.
            assertNull(cache.get("a","different"));assertFalse(a.exists())
            val huge=file("huge",20);cache.put("huge",huge,"hh")
            assertFalse(c.exists());assertFalse(d.exists());assertEquals(huge,cache.get("huge","hh"))
            cache.detach(huge);cache.clear();assertTrue(huge.exists())
            val low=StageCache(1,18); val first=file("first",6);val second=file("second",6)
            low.put("first",first,"1");low.put("second",second,"2");assertFalse(first.exists());low.clear();assertFalse(second.exists())
        }finally{dir.deleteRecursively()}
    }
    @Test fun exactBitmapSizingAndHandshakeCannotSilentlyShrinkPreview(){
        val hash="a".repeat(64);val a=PreviewLayout.of(hash,DevelopMode.Independent,Recipe())
        assertEquals(a,PreviewLayout.of(hash,DevelopMode.Independent,Recipe(ev=1f)))
        assertNotEquals(a,PreviewLayout.of(hash,DevelopMode.Independent,Recipe(turns=1)))
        assertNotEquals(a,PreviewLayout.of(hash,DevelopMode.Independent,Recipe(crop=listOf(.1f,0f,0f,0f))))
        assertNotEquals(a,PreviewLayout.of(hash,DevelopMode.CameraMatched,Recipe()))
        fun pack(w:Int,h:Int,status:Int)=(status.toLong() shl 32) or ((w.toLong() shl 16) or h.toLong())
        assertEquals(PreviewReport(1280,853,1,false),PreviewReport.fromPacked(pack(1280,853,1)))
        assertEquals(PreviewReport(853,1280,2,true),PreviewReport.fromPacked(pack(853,1280,0x8002)))
        assertNull(PreviewReport.fromPacked(pack(1281,853,0)));assertNull(PreviewReport.fromPacked(pack(1280,853,5)))
    }
    @Test fun disposablePreviewCopyCanCancelWithoutReadingEntireSource(){
        val input=java.io.ByteArrayInputStream(ByteArray(300000){7});var checks=0
        try { digest(input,checkActive={if(++checks==2)throw java.util.concurrent.CancellationException()}); fail("expected cancellation") }
        catch(_:java.util.concurrent.CancellationException){assertTrue(input.available()>0)}
    }
}
