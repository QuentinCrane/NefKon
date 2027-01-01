package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class DesktopRecipeImportPlanTest {
    @Test fun conflictNeverEncodesAndExactNoOpWritesNothing(){
        val row=DesktopRecipeRow(0,3,2,1,1,"exact")
        var calls=0
        fun plan(r:DesktopRecipeRow?,overwrite:Boolean=false)=desktopRecipeImportPlan(r,3,2,true,null,overwrite){calls++;"exact"}
        assertSame(DesktopRecipeImportPlan.Conflict,plan(null));assertSame(DesktopRecipeImportPlan.Conflict,plan(row.copy(changed=1)));assertSame(DesktopRecipeImportPlan.Conflict,plan(row.copy(changed=null)));assertEquals(0,calls)
        assertSame(DesktopRecipeImportPlan.Unchanged,plan(row));assertSame(DesktopRecipeImportPlan.Unchanged,plan(row.copy(changed=1),true));assertEquals(2,calls)
    }
    @Test fun ratingPatchDoesNotRewriteRecipeAndExplicitFavoriteIsScoped(){
        val row=DesktopRecipeRow(0,1,2,0,1,"exact")
        val patch=(desktopRecipeImportPlan(row,4,2,false,null,false){"exact"} as DesktopRecipeImportPlan.Apply).patch
        assertEquals(4,patch.stars);assertNull(patch.label);assertNull(patch.protected);assertNull(patch.favorite);assertSame(RecipeColumnWrite.Preserve,patch.recipe)
        val erase=(desktopRecipeImportPlan(row,1,2,false,false,false){null} as DesktopRecipeImportPlan.Apply).patch
        assertEquals(0,erase.favorite);assertEquals(RecipeColumnWrite.Replace(null),erase.recipe)
        val normalize=(desktopRecipeImportPlan(row.copy(stars=null),0,2,false,null,false){"exact"} as DesktopRecipeImportPlan.Apply).patch
        assertEquals(0,normalize.stars)
    }
    @Test fun refreshMergesOnlyIndependentLiveChanges(){
        val before=Mark(stars=1,recipe=Recipe(ev=.1f),edited=true)
        val live=before.copy(stars=5,offline=true)
        val fresh=before.copy(stars=2,recipe=Recipe(ev=.8f),label=3,hasXmp=true)
        val merged=mergeHandoffMark(before,live,fresh)
        assertEquals(5,merged.stars);assertEquals(.8f,merged.recipe.ev,0f);assertEquals(3,merged.label);assertTrue(merged.offline&&merged.hasXmp)
        val draft=live.copy(recipe=Recipe(ev=-.2f))
        assertEquals(-.2f,mergeHandoffMark(before,draft,fresh).recipe.ev,0f)
    }
}
