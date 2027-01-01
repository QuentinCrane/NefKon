package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import java.io.File
import java.lang.management.ManagementFactory

class MarkWriteScopeTest {
    private fun complex():Recipe =
        System.getenv("NEFKON_MARK_SCOPE_RECIPE")?.let {Recipe.parseDocument(File(it).readText()).recipe}
            ?: Recipe(ev=.25f,contrast=.3f,warmth=-.12f,crop=listOf(.1f,.2f,0f,0f))
    @Test fun onlyActualRecipeOrEditedStateRequiresRecipeWrite(){
        val recipe=complex()
        val base=Mark(recipe=recipe,edited=true)
        val review=base.copy(stars=4,label=2,protected=true,favorite=true)
        assertFalse(recipeWriteRequired(base,review))
        assertTrue(recipeWriteRequired(base,review.copy(recipe=recipe.copy(ev=recipe.ev+.25f))))
        assertTrue(recipeWriteRequired(base,review.copy(edited=false)))
        assertTrue(recipeWriteRequired(null,review))
    }
    @Test fun reviewPublicationNeverClobbersConcurrentRecipeOrTransientFlags(){
        val base=Mark(recipe=Recipe(ev=.1f),edited=true,stars=1)
        val requested=base.copy(stars=4)
        assertFalse(recipeWriteRequired(base,requested))
        val live=base.copy(recipe=Recipe(ev=.75f),offline=true,hasXmp=true)
        val merged=mergePublishedMark(requested,live,false)
        assertEquals(4,merged.stars);assertSame(live.recipe,merged.recipe);assertTrue(merged.edited)
        assertTrue(merged.offline);assertTrue(merged.hasXmp)
        val cleared=live.copy(recipe=Recipe(),edited=false)
        assertFalse(mergePublishedMark(requested,cleared,false).edited)
    }
    @Test fun pendingReviewRetainsLiveRecipeButFullWriteWinsSubsequentReview(){
        var live=mapOf("p" to Mark(recipe=Recipe(ev=.1f),edited=true))
        val buffer=MarkBatchBuffer()
        buffer.stage("p",live.getValue("p").copy(stars=4),false)
        live=mapOf("p" to live.getValue("p").copy(recipe=Recipe(ev=.8f),hasXmp=true))
        assertSame(live.getValue("p").recipe,buffer.current(live,"p")!!.recipe)
        assertEquals(4,buffer.merge(live).getValue("p").stars)
        val full=buffer.current(live,"p")!!.copy(recipe=Recipe(ev=.4f))
        buffer.stage("p",full,true)
        buffer.stage("p",buffer.current(live,"p")!!.copy(label=3),false)
        val merged=buffer.merge(live).getValue("p")
        assertEquals(.4f,merged.recipe.ev,0f);assertEquals(3,merged.label);assertEquals(4,merged.stars)
        assertTrue(merged.hasXmp)
    }
    @Test fun oneEntryCanonicalEncodingCacheOnlyReusesEqualTypedRecipes(){
        var encodes=0
        val cache=BatchRecipeEncoding{encodes++;it.encode()}
        val actual=complex()
        val first=cache.encode(actual)
        assertEquals(actual.encode(),first)
        assertEquals(first,cache.encode(actual.copy()))
        assertEquals(1,encodes)
        val varied=actual.copy(ev=actual.ev+.1f)
        assertEquals(varied.encode(),cache.encode(varied))
        assertEquals(2,encodes)
        assertEquals(first,cache.encode(actual));assertEquals(3,encodes)
    }
    @Test fun actualSourceBoundRecipeReviewDoesNotAuthorItsMaskWhenRequested(){
        val fixture=System.getenv("NEFKON_MARK_SCOPE_RECIPE")?:return
        val recipe=Recipe.parseDocument(File(fixture).readText()).recipe
        assertTrue(recipe.maskStack.rasterIds.isNotEmpty())
        val base=Mark(recipe=recipe,edited=true)
        assertFalse(recipeWriteRequired(base,base.copy(stars=5)))
        assertTrue(recipeWriteRequired(base,base.copy(recipe=recipe.copy(ev=recipe.ev+.1f))))
        assertEquals(recipe.encode(),BatchRecipeEncoding().encode(recipe.copy()))
    }

    /** Exact production scope and encode helper microbenchmark, not SQL or
     * Android elapsed memory. Actual HotSpot per-thread allocated bytes. */
    @Test fun realRecipeScopeBenchmarkWhenRequested(){
        val dir=System.getenv("NEFKON_MARK_SCOPE_BENCH_DIR")?.let(::File)?:return
        dir.mkdirs()
        val recipe=complex()
        val encoded=recipe.encode()
        val base=Mark(recipe=recipe,edited=true)
        val review=List(1000){base.copy(stars=it%6,label=it%10)}
        val same=List(1000){recipe.copy()}
        val varied=List(1000){recipe.copy(ev=-4.9f+it*.009f)}
        val checkCache=BatchRecipeEncoding()
        for(input in same+varied)assertEquals(input.encode(),checkCache.encode(input))
        val bean=ManagementFactory.getThreadMXBean()
        val type=Class.forName("com.sun.management.ThreadMXBean")
        assertTrue(type.isInstance(bean))
        assertEquals(true,type.getMethod("isThreadAllocatedMemorySupported").invoke(bean))
        type.getMethod("setThreadAllocatedMemoryEnabled",Boolean::class.javaPrimitiveType!!).invoke(bean,true)
        val getAllocated=type.getMethod("getThreadAllocatedBytes",Long::class.javaPrimitiveType!!)
        fun allocated():Long=getAllocated.invoke(bean,Thread.currentThread().id) as Long
        fun execute(kind:String,new:Boolean):Long{
            val cache=if(new)BatchRecipeEncoding()else null
            var sum=0L
            if(kind=="review")for(mark in review){
                val text=if(!new || recipeWriteRequired(base,mark))mark.recipe.encode()else encoded
                sum+=text.length
            }else for(input in if(kind=="same")same else varied){
                sum+=(cache?.encode(input)?:input.encode()).length
            }
            return sum
        }
        val rows=mutableListOf("kind,round,variant,elapsed_ms,allocated_bytes,checksum,recipe_bytes")
        for(kind in listOf("review","same","varied")){
            val expected=execute(kind,false)
            assertEquals(expected,execute(kind,true))
            repeat(5){round->
                fun run(new:Boolean){
                    val startAlloc=allocated();val t=System.nanoTime()
                    val sum=execute(kind,new)
                    val ms=(System.nanoTime()-t)/1e6;val delta=allocated()-startAlloc
                    assertEquals(expected,sum)
                    rows+="$kind,$round,${if(new)"new"else"old"},$ms,$delta,$sum,${encoded.toByteArray().size}"
                }
                if(round%2==0){run(false);run(true)}else{run(true);run(false)}
            }
        }
        File(dir,"actual-recipe-scope.csv").writeText(rows.joinToString("\n")+"\n")
    }
}