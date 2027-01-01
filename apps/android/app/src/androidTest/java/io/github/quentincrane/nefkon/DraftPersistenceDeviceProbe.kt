package io.github.quentincrane.nefkon

import android.content.Context
import org.json.JSONObject
import java.util.UUID
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit

/** Real SharedPreferences publication ordering probe in an isolated private file. */
internal object DraftPersistenceDeviceProbe {
    fun run(context:Context):JSONObject {
        val name="nefkon-draft-probe-"+UUID.randomUUID()
        val prefs=context.getSharedPreferences(name,Context.MODE_PRIVATE)
        val gate=DraftWriteGate();val worker=Executors.newSingleThreadExecutor()
        val prepared=CountDownLatch(1);val finish=CountDownLatch(1)
        try {
            val old=gate.advance()
            val stale=worker.submit<Boolean>{
                val draft=SessionRecovery.prepareDraft("photo:old",Recipe(ev=.4f))
                prepared.countDown();check(finish.await(3,TimeUnit.SECONDS))
                gate.publish(old){SessionRecovery.savePreparedDraft(prefs,draft)}
            }
            check(prepared.await(3,TimeUnit.SECONDS))
            val clear=gate.advance()
            check(gate.publish(clear){check(SessionRecovery.savePreparedDraft(prefs,SessionRecovery.PreparedDraft(null,null),true))})
            finish.countDown();check(!stale.get(3,TimeUnit.SECONDS))
            check(SessionRecovery.load(prefs).draftPhotoKey.isEmpty())
            val latest=Recipe(ev=-.5f,contrast=.2f)
            val current=gate.advance()
            check(gate.publish(current){check(SessionRecovery.savePreparedDraft(prefs,SessionRecovery.prepareDraft("photo:new",latest),true))})
            val snapshot=SessionRecovery.load(prefs)
            check(snapshot.draftRecipeFor("photo:new")==latest)
            check(snapshot.draftRecipeFor("photo:old")==null)
            check(!gate.publish(old){error("Stale publication must not happen")})
            return JSONObject().put("discard_resurrection_blocked",true).put("latest_flush_exact",true).put("wrong_source_rejected",true)
        }finally{gate.advance();finish.countDown();worker.shutdownNow();worker.awaitTermination(3,TimeUnit.SECONDS);prefs.edit().clear().commit();context.deleteSharedPreferences(name)}
    }
}
