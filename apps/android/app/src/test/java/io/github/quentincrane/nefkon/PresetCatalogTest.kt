package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class PresetCatalogTest {
    val builtin=AdjustmentPreset("高 ISO 夜景","夜景",Recipe(rawDenoise=55),builtin=true)
    val custom=AdjustmentPreset("日系人像","人像",Recipe(ev=.2f),builtin=false)
    val custom2=AdjustmentPreset("高 ISO 夜景","自定义",Recipe(ev=.9f),builtin=false)
    val all=listOf(builtin,custom,custom2)
    @Test fun categoriesAndOriginRetainOrderAndIdentity() {
        assertEquals(listOf("夜景","人像","自定义"),PresetCatalogPolicy.categories(all,PresetOrigin.All))
        assertEquals(listOf("人像","自定义"),PresetCatalogPolicy.categories(all,PresetOrigin.Custom))
        assertEquals(listOf(builtin),PresetCatalogPolicy.matching(all,PresetOrigin.Builtin,"",""))
        assertEquals(listOf(custom,custom2),PresetCatalogPolicy.matching(all,PresetOrigin.Custom,"",""))
        assertEquals(listOf(custom),PresetCatalogPolicy.matching(all,PresetOrigin.All,"人像",""))
    }
    @Test fun searchTermsCaseAndCategoryDoNotMutateRecipe() {
        assertEquals(listOf(builtin,custom2),PresetCatalogPolicy.matching(all,PresetOrigin.All,"","  iso   夜景  "))
        assertEquals(listOf(custom2),PresetCatalogPolicy.matching(all,PresetOrigin.Custom,"","ISO"))
        assertTrue(PresetCatalogPolicy.matching(all,PresetOrigin.All,"","不存在").isEmpty())
        val searched=PresetCatalogPolicy.matching(all,PresetOrigin.All,"","日系 人像").single()
        assertSame(custom,searched);assertEquals(.2f,searched.recipe.ev,0f)
    }
    @Test fun sameNameOverwriteIdentityOnlyUserExactName() {
        assertFalse(PresetCatalogPolicy.duplicateName(listOf(builtin),"高 ISO 夜景"))
        assertTrue(PresetCatalogPolicy.duplicateName(all," 高 ISO 夜景 "))
        assertFalse(PresetCatalogPolicy.duplicateName(all,"高 iso 夜景"))
        assertFalse(PresetCatalogPolicy.duplicateName(all,"人像"))
    }
    @Test fun pagingBoundKeepsStableCatalogAndVersionMatching() {
        val big=List(5000){i->AdjustmentPreset("Look $i",if(i%2==0)"风光" else "人像",Recipe())}
        val matches=PresetCatalogPolicy.matching(big,PresetOrigin.Custom,"风光","look")
        assertEquals(2500,matches.size);assertEquals(12,matches.take(PresetCatalogPolicy.PAGE_SIZE).size)
        assertEquals("Look 0",matches.first().name);assertEquals("Look 4998",matches.last().name)
        assertTrue(PresetCatalogPolicy.matches(" warm  1 ","Warm 1"))
    }
}
