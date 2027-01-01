package io.github.quentincrane.nefkon

import java.util.concurrent.Future
import java.util.concurrent.ScheduledThreadPoolExecutor
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/** A canceled queued request must not retain its entire prepared image until the
 * preceding native inference finishes. The executor uses removeOnCancelPolicy.
 * Do not interrupt a running native call: its existing termination flag owns that. */
internal class MaskWorkSubmission {
    private val task=AtomicReference<Future<*>?>(null)
    private val cancelled=AtomicBoolean(false)
    fun submit(executor:ScheduledThreadPoolExecutor,run:()->Unit) {
        val future=executor.submit { if(!cancelled.get())run() }
        check(task.compareAndSet(null,future))
        if(cancelled.get())future.cancel(false)
    }
    fun cancel() {
        cancelled.set(true)
        task.get()?.cancel(false)
    }
}

/** At most one queued cleanup; cache validity itself is already checked on read. */
internal class MaskCleanupQueue {
    private val pending=AtomicBoolean(false)
    fun schedule(executor:ScheduledThreadPoolExecutor,clean:()->Unit) {
        if(pending.compareAndSet(false,true)){
            executor.execute {
                pending.set(false)
                clean()
            }
        }
    }
}

/** Gate preparation as well as native execution. Pending callers never need a
 * second scaled RGB array, and a release/model epoch invalidates old waiters
 * before they acquire image ownership or allocate. */
internal class MaskPreparationGate(private val epoch:()->Long) {
    private val mutex=Mutex()
    fun check(generation:Long){if(generation!=epoch())throw CancellationException()}
    suspend fun <T> run(generation:Long,prepareAndRecognize:suspend ()->T):T=mutex.withLock{
        check(generation)
        prepareAndRecognize()
    }
}
