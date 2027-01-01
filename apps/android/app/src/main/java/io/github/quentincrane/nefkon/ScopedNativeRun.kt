package io.github.quentincrane.nefkon

import kotlinx.coroutines.suspendCancellableCoroutine

/** Runs blocking JNI on the caller's worker thread. A cancelled caller may
 * signal exactly its own generation from another thread; an old cancellation
 * must never advance or terminate the newly active native render. */
internal suspend fun <T> scopedNativeRun(token:Long,cancel:(Long)->Unit,work:()->T):T=
    suspendCancellableCoroutine{ continuation ->
        continuation.invokeOnCancellation{if(token!=0L)runCatching{cancel(token)}}
        if(!continuation.isActive)return@suspendCancellableCoroutine
        continuation.resumeWith(runCatching(work))
    }
