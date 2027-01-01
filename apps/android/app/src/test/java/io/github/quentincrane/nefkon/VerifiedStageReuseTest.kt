package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import java.io.File
import java.io.IOException
import java.nio.file.Files
import kotlinx.coroutines.CancellationException

class VerifiedStageReuseTest {
    private fun readHash(file:File)=file.inputStream().use{digest(it)}
    private fun fixture(action:(File,File,String)->Unit) {
        val root=Files.createTempDirectory("nefkon-stage-verify").toFile()
        try{
            val source=File(root,"source.nef")
            source.writeBytes(ByteArray(271315){(it*17).toByte()})
            val cache=File(root,"private-stage.nef")
            val expected=source.inputStream().use{digest(it,cache,syncDestination=true)}
            action(source,cache,expected)
        }finally{root.deleteRecursively()}
    }

    @Test fun syncedImmutableCacheReusesOnlyAfterBothByteDigestsMatch(){
        fixture{source,file,sha->
            val cache=StageCache(2,1_000_000);cache.put("photo",file,sha,synced=true)
            val originalModified=source.lastModified();val cachedModified=file.lastModified()
            var cachedReads=0;var originalReads=0
            repeat(3){
                val r=cache.verifySynced("photo",sha,source.length(),
                    hashCached={cachedReads++;readHash(it)},hashSource={originalReads++;readHash(source)})
                assertEquals(VerifiedStage.Match(file,sha),r)
            }
            assertEquals(3,cachedReads);assertEquals(3,originalReads)
            assertEquals(originalModified,source.lastModified());assertEquals(cachedModified,file.lastModified())
            assertEquals(sha,readHash(source));assertEquals(sha,readHash(file))
        }
    }
    @Test fun unsyncedAndUnexpectedLengthAvoidExtraHashWork(){
        fixture{source,file,sha->
            val cache=StageCache(1,1_000_000);cache.put("photo",file,sha)
            assertEquals(VerifiedStage.Miss,cache.verifySynced("photo",sha,source.length(),{error("unexpected cached hash")},{error("unexpected original hash")}))
            val synced=File(file.parentFile,"synced.nef");source.inputStream().use{digest(it,synced)}
            cache.put("photo",synced,sha,synced=true)
            assertEquals(VerifiedStage.Miss,cache.verifySynced("photo",sha,source.length()+1,{error("unexpected cached hash")},{error("unexpected original hash")}))
        }
    }
    @Test fun corruptSameSizeCacheRejectsWithoutTouchingOriginal(){
        fixture{source,file,sha->
            val cache=StageCache(1,1_000_000);cache.put("photo",file,sha,synced=true)
            val bytes=file.readBytes();bytes[31]=(bytes[31].toInt() xor 0x55).toByte();file.writeBytes(bytes)
            assertEquals(source.length(),file.length())
            val result=cache.verifySynced("photo",sha,source.length(),::readHash,{error("must not read source until cache valid")})
            assertEquals(VerifiedStage.Miss,result)
            cache.forget("photo");assertFalse(file.exists());assertEquals(sha,readHash(source))
        }
    }
    @Test fun changedSourceOrUnavailableSourceNeverReusesOldCache(){
        fixture{source,file,sha->
            val cache=StageCache(1,1_000_000);cache.put("photo",file,sha,synced=true)
            val bytes=source.readBytes();bytes[15]=(bytes[15].toInt() xor 0x44).toByte();source.writeBytes(bytes)
            val actual=readHash(source)
            assertEquals(VerifiedStage.SourceMismatch(actual),cache.verifySynced("photo",sha,source.length(),::readHash,{readHash(source)}))
            assertEquals(sha,readHash(file))
            assertTrue(runCatching{cache.verifySynced("photo",sha,source.length(),::readHash,{throw IOException("unavailable")})}.exceptionOrNull() is IOException)
            assertTrue(runCatching{cache.verifySynced("photo",sha,source.length(),{throw CancellationException("cancel")},{error("not called")})}.exceptionOrNull() is CancellationException)
            assertEquals(VerifiedStage.Miss,cache.verifySynced("photo",sha,source.length(),{null},{error("not called")}))
        }
    }
}
