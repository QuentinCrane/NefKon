package io.github.quentincrane.nefkon

import java.security.MessageDigest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test

class ProofDigestPerformanceTest {
    private fun legacy(photo: String, recipe: Recipe, mode: DevelopMode, generation: Long, source: String): String {
        val digest = MessageDigest.getInstance("SHA-256").digest(recipe.toToml().toByteArray(Charsets.UTF_8)).joinToString("") { "%02x".format(it) }
        return "proof:$generation:${mode.wire}:$photo:$source:$digest"
    }
    private val recipes = List(200) { i ->
        Recipe(ev=(i-100)/23f, warmth=(i%19-9)/30f, tint=i/123f, nativePcContrast=if(i%3==0) i/20f else null,
            crop=listOf(0f,0f,1f,1f), saturation=(i%11)/13f)
    }
    private val hashes = listOf("", "a".repeat(64), "b".repeat(64))
    @Test fun exactCacheKeyAndSourceGenerationRevalidation() {
        for ((i, recipe) in recipes.withIndex()) for(mode in DevelopMode.entries) {
            val digest = proofRecipeDigest(recipe)
            for(source in hashes) {
                val key = proofKeyFromDigest("photo-$i", digest, mode, 7L, source)
                assertEquals(legacy("photo-$i", recipe, mode, 7L, source), key)
                assertEquals(key, proofKey("photo-$i", recipe, mode, 7L, source))
                assertNotEquals(key, proofKeyFromDigest("photo-$i", digest, mode, 8L, source))
            }
            assertNotEquals(proofKeyFromDigest("photo-$i",digest,mode,7L,hashes[1]),proofKeyFromDigest("photo-$i",digest,mode,7L,hashes[2]))
        }
    }
    @Test fun threeCacheKeysReuseOneRecipeDigest() {
        fun run(old: Boolean): List<String> = recipes.flatMapIndexed { i, recipe ->
            val photo="photo-$i"
            val mode=DevelopMode.CameraMatched
            if(old) hashes.map { legacy(photo,recipe,mode,7L,it) }
            else {
                val digest=proofRecipeDigest(recipe)
                hashes.map { proofKeyFromDigest(photo,digest,mode,7L,it) }
            }
        }
        val reference=run(true)
        repeat(4){assertEquals(reference,run(false))}
        val oldTimes=mutableListOf<Long>();val newTimes=mutableListOf<Long>()
        repeat(8){round->repeat(2){step->val old=(round+step)%2==0;val start=System.nanoTime();val result=run(old);val duration=System.nanoTime()-start;assertEquals(reference,result);(if(old)oldTimes else newTimes).add(duration)}}
        fun median(values: List<Long>)=values.sorted().let { (it[3]+it[4])/2_000_000.0 }
        println("200 recipes, 600 keys per round: old median=${median(oldTimes)}ms new median=${median(newTimes)}ms exact")
    }
}
