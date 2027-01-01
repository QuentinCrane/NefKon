package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import java.io.File
import kotlin.random.Random

class ShelfRecipeCacheTest {
    @Test fun sharesOnlyRepeatedDeepReadOnlyRecipesAndNeverCrossEdits(){
        val authored=Recipe(ev=.3f,bwMix=List(8){it/20f},maskStack=DesktopMaskStack().addRaster("a".repeat(64)),freeCurves=List(4){FreeCurveState(true,listOf(.2f to .3f))},nativeFlexTone=listOf(1,2,3,4,5,6))
        val text=authored.encode();val expected=Recipe.parse(text);val cache=ShelfRecipeCache()
        val first=cache.parse(text);val second=cache.parse(text);val third=cache.parse(text)
        assertEquals(expected,first);assertEquals(expected,second);assertNotSame(first,second);assertSame(second,third)
        assertTrue(runCatching{(second.bwMix as MutableList)[0]=0f}.isFailure)
        assertTrue(runCatching{(second.curves[0] as MutableList)[0]=1f}.isFailure)
        assertTrue(runCatching{(second.freeCurves[0].nodes as MutableList)[0]=.1f to .9f}.isFailure)
        assertTrue(runCatching{(second.maskStack.components.first().shape as MutableList)[0]="bad"}.isFailure)
        assertTrue(runCatching{(second.maskStack.layers as MutableList).clear()}.isFailure)
        assertTrue(runCatching{(second.nativeFlexTone as MutableList).clear()}.isFailure)
        assertTrue(runCatching{(cache.defaultRecipe.bwMix as MutableList)[0]=.2f}.isFailure)
        assertTrue(runCatching{(shelfDefaultRecipe().maskStack.layers as MutableList).clear()}.isFailure)
        val changed=second.setBwMix(0,.8f);assertNotEquals(changed,second);assertEquals(expected,third)
        assertEquals(expected.encode(),third.encode())
    }
    @Test fun boundedCacheUsesExactTextAndEvictsWithoutChangingValues(){
        val cache=ShelfRecipeCache();val text=Recipe(ev=.25f).encode()
        val a=cache.parse(text);val shared=cache.parse(text);assertNotSame(a,shared);assertSame(shared,cache.parse(text))
        for(i in 1..4)cache.parse(Recipe(ev=i/10f).encode())
        val evicted=cache.parse(text);assertNotSame(shared,evicted);assertEquals(shared,evicted)
        assertSame(cache.defaultRecipe,cache.parse(null));assertSame(cache.defaultRecipe,cache.parse("invalid,recipe"))
        val oversized=text+" ".repeat(65537);val x=cache.parse(oversized);val y=cache.parse(oversized);assertEquals(x,y);assertNotSame(x,y)
    }
    @Test fun actualImportedRasterAndStrokeValuesAreExact(){
        val files=listOfNotNull(System.getenv("NEFKON_MARK_SCOPE_RECIPE")?.let(::File),System.getenv("NEFKON_STROKE_INTEROP_DIR")?.let{File(it,"android-stroke.toml")})
        for(file in files){assertTrue(file.isFile);val raw=file.readText();val expected=Recipe.parse(raw);val cache=ShelfRecipeCache();repeat(17){assertEquals(expected,cache.parse(raw));assertEquals(expected.encode(),cache.parse(raw).encode())}}
    }
    @Test fun xmpFlagDoesNotChangeMeaning(){
        val values=listOf(null,"","\u001f","\u001f\u001f"," ","\u0000","\u001f标题\u001f","\n","\u001f\u0000", "a\u001fb")
        for(x in values)assertEquals(x?.split('\u001f')?.any{it.isNotEmpty()}==true,hasShelfXmp(x))
    }
    @Test fun fusedRevisionParsersMatchLegacyBoundaryAndFuzz(){
        fun check(r:String){
            val base=r.split('|').take(2).joinToString("|")
            assertEquals(base,SourceRevision.base(r));assertEquals(base.substringAfter('|',"0").toLongOrNull()?:0L,SourceRevision.modified(r))
            assertEquals(r.substringBefore('|').toLongOrNull()?:0L,SourceRevision.bytes(r));assertEquals("uri|$base",SourceRevision.mappingKey("uri",r))
        }
        val edge=listOf("","|","||","a","0|0|","+123|-4","-9223372036854775808|9223372036854775807","-9223372036854775809|9223372036854775808","٣٠|１２٣"," 1|2 ","0|a|b","0|+000001","０|１","001|+9223372036854775807")
        edge.forEach(::check)
        val random=Random(360);repeat(15000){check(buildString{repeat(random.nextInt(0,65)){append(listOf('0','1','9','|','-','+','a','٣','０','\u0000')[random.nextInt(10)])}})}
        for(c in Char.MIN_VALUE..Char.MAX_VALUE)if(Character.digit(c,10)>=0)check("${c}123|-${c}6")
    }
}