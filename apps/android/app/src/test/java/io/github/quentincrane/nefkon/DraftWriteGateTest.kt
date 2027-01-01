package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicReference

class DraftWriteGateTest {
    private fun wait(latch:CountDownLatch)=check(latch.await(3,TimeUnit.SECONDS))

    @Test fun delayedOldEncodingWouldResurrectWithoutGateButCannotAfterDiscard() {
        val worker=Executors.newSingleThreadExecutor()
        try {
            // Reproduce the original ordering: a non-suspending encoder has
            // already passed the debounce and reaches publication after clear.
            val stored=AtomicReference<String?>("current")
            val entered=CountDownLatch(1);val release=CountDownLatch(1)
            val old=worker.submit { entered.countDown();wait(release);stored.set("old") }
            wait(entered);stored.set(null);release.countDown();old.get(3,TimeUnit.SECONDS)
            assertEquals("old",stored.get())
            val gate=DraftWriteGate();val stale=gate.advance()
            val prepared=CountDownLatch(1);val resume=CountDownLatch(1)
            val delayed=worker.submit<Boolean>{prepared.countDown();wait(resume);gate.publish(stale){stored.set("old")}}
            wait(prepared)
            val discard=gate.advance()
            assertTrue(gate.publish(discard){stored.set(null)})
            resume.countDown()
            assertFalse(delayed.get(3,TimeUnit.SECONDS))
            assertNull(stored.get())
        }finally{worker.shutdownNow()}
    }

    @Test fun latestFlushWinsEvenWhenOldPublicationHasAlreadyEnteredLock() {
        val worker=Executors.newFixedThreadPool(2)
        try{
            val gate=DraftWriteGate();val old=gate.advance()
            val stored=AtomicReference<String?>()
            val entered=CountDownLatch(1);val release=CountDownLatch(1);val flushStarted=CountDownLatch(1)
            val prior=worker.submit<Boolean>{gate.publish(old){entered.countDown();wait(release);stored.set("old")}}
            wait(entered)
            val flush=worker.submit<Boolean>{flushStarted.countDown();val now=gate.advance();gate.publish(now){stored.set("flush")}}
            wait(flushStarted);release.countDown()
            assertTrue(prior.get(3,TimeUnit.SECONDS));assertTrue(flush.get(3,TimeUnit.SECONDS))
            assertEquals("flush",stored.get())
        }finally{worker.shutdownNow()}
    }

    @Test fun rapidlyChangingAndSwitchingOwnerOnlyPublishesLatestOnce() {
        val gate=DraftWriteGate()
        val generations=List(1000){gate.advance()}
        var publications=0
        generations.dropLast(1).reversed().forEach{assertFalse(gate.publish(it){publications++})}
        assertTrue(gate.publish(generations.last()){publications++})
        assertFalse(gate.publish(generations.last()){publications++})
        assertEquals(1,publications)
        val stale=gate.advance();gate.advance() // binding a different owner
        assertFalse(gate.isCurrent(stale));assertFalse(gate.publish(stale){publications++})
        assertEquals(1,publications)
    }

    @Test fun preparedDraftPreservesExactPhotoAndFullStrokeRecipe() {
        val geometry=ManualMaskGeometry(ManualMaskKind.Stroke,radiusX=.03f,stroke=listOf(
            BrushStrokePath.pack(MaskPoint(.1f,.2f)),BrushStrokePath.pack(MaskPoint(.4f,.7f))))
        val recipe=Recipe(ev=.3f,maskStack=DesktopMaskStack().addManual(geometry).second)
        val prepared=SessionRecovery.prepareDraft("photo:revision-a",recipe)
        assertEquals("photo:revision-a",prepared.photoKey)
        assertEquals(recipe,Recipe.parse(checkNotNull(prepared.toml)))
        val snapshot=SessionSnapshot(draftPhotoKey=checkNotNull(prepared.photoKey),draftToml=checkNotNull(prepared.toml))
        assertEquals(recipe,snapshot.draftRecipeFor("photo:revision-a"))
        assertNull(snapshot.draftRecipeFor("photo:revision-b"))
        assertNull(SessionRecovery.prepareDraft(null,recipe).toml)
        assertNull(SessionRecovery.prepareDraft("photo:revision-a",null).photoKey)
    }
}
