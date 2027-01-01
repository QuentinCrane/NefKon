package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class AutoToneMonochromeTest {
    @Test fun optionalFieldsPreserveOldRecipeAndRoundTripNewAuthorState() {
        val legacy=Recipe(nativeAdl=3,dynamicTone=.5f)
        val oldWire=legacy.toToml()
        assertFalse(oldWire.contains("dynamic_tone_explicit"))
        assertFalse(oldWire.contains("monochrome"))
        assertFalse(oldWire.contains("bw_mix"))
        assertEquals(legacy,Recipe.parseDocument(oldWire).recipe)
        val new=legacy.setDynamicTone(0f).copy(monochrome=true).setBwMix(0,.4f).setBwMix(7,-.3f)
        val wire=new.toToml()
        assertTrue(wire.contains("dynamic_tone_explicit = true"))
        assertTrue(wire.contains("monochrome = true"))
        assertTrue(wire.contains("bw_mix ="))
        val round=Recipe.parseDocument(wire).recipe
        assertEquals(new,round);assertEquals(3,round.nativeAdl)
        val colorOff=round.copy(monochrome=false)
        assertEquals(round.bwMix,Recipe.parseDocument(colorOff.toToml()).recipe.bwMix)
        assertEquals(round,Recipe.parseDocument(colorOff.toToml()).recipe.copy(monochrome=true))
        assertEquals(round.dynamicToneExplicit,PasteFields(color=true).apply(Recipe(),round).dynamicToneExplicit)
        assertEquals(Recipe().bwMix,PasteFields(color=true).apply(Recipe(),round).bwMix)
        assertEquals(round.bwMix,PasteFields(style=true).apply(Recipe(),round).bwMix)
        assertTrue(PasteFields(style=true).apply(Recipe(),round).monochrome)
        assertTrue(legacy.setNativeAdl(4).dynamicToneExplicit)
    }
    @Test fun autoAppliesOnlyTheDeclaredFieldsAndRecordsOneUndoStep() {
        val start=Recipe(ev=1f,style=2,warmth=.22f,tint=-.1f,turns=1,crop=listOf(.1f,.1f,0f,0f),
            nativeAdl=3,dynamicTone=.25f,dynamicToneExplicit=true,monochrome=true,bwMix=listOf(.4f,0f,0f,0f,0f,0f,0f,-.2f),
            saturation=.35f,colorBoost=.4f)
        val proposal=start.copy(ev=.4f,shadows=.3f,highlights=-.2f,contrast=.1f,toneEnds=listOf(.1f,-.1f))
        assertEquals(proposal,AutoToneMerge.merge(start,start,proposal))
        assertNull(AutoToneMerge.merge(start,start,proposal.copy(warmth=0f)))
        assertNull(AutoToneMerge.merge(start,start,proposal.copy(nativeAdl=0)))
        assertNull(AutoToneMerge.merge(start,start,proposal.copy(monochrome=false)))
        assertNull(AutoToneMerge.merge(start,start,proposal.copy(saturation=.6f)))
        assertNull(AutoToneMerge.merge(start,start,proposal.copy(colorBoost=.6f)))
        assertNull(AutoToneMerge.merge(start,start,proposal.copy(bwMix=List(8){0f})))
        val history=EditHistory(start)
        history.record(checkNotNull(AutoToneMerge.merge(start,start,proposal)))
        assertEquals(1,history.undoDepth);assertEquals(start,history.undo());assertEquals(proposal,history.redo())
        history.record(proposal);assertEquals(1,history.undoDepth)
        assertFalse(AutoToneMerge.allowed(start.copy(bypass=true)))
        assertFalse(AutoToneMerge.allowed(start.setGroupEnabled(GROUP_EXPOSURE,false)))
        assertFalse(AutoToneMerge.allowed(start.setGroupEnabled(GROUP_STYLE,false)))
        assertTrue(AutoToneMerge.allowed(start))
    }
    @Test fun staleAutoNeverAppliesToNewRevisionEnginePhotoOrDraft() {
        val start=Recipe(ev=.2f)
        val t=AutoToneTicket("photo","r1",DevelopMode.Independent,start)
        assertTrue(t.matches("photo","r1",DevelopMode.Independent,start,true))
        assertFalse(t.matches("photo","r2",DevelopMode.Independent,start,true))
        assertFalse(t.matches("other","r1",DevelopMode.Independent,start,true))
        assertFalse(t.matches("photo","r1",DevelopMode.CameraMatched,start,true))
        assertFalse(t.matches("photo","r1",DevelopMode.Independent,start.copy(ev=.3f),true))
        assertFalse(t.matches("photo","r1",DevelopMode.Independent,start,false))
    }
    @Test fun desktopCanonicalAndAndroidAuthoringRoundTrip() {
        val root=System.getenv("NEFKON_AUTO_INTEROP_DIR")?.let{java.io.File(it)} ?: return
        val mix=listOf(.35f,-.15f,.12f,0f,.2f,-.25f,.15f,.05f)
        val author=Recipe(style=2,ev=.25f,warmth=.1f,nativeAdl=3,dynamicTone=.5f,
            dynamicToneExplicit=true,monochrome=true,bwMix=mix)
        val desktop=java.io.File(root,"desktop-canonical.toml")
        assertTrue("Missing actual shared Rust fixture",desktop.isFile)
        val decoded=Recipe.parseDocument(desktop.readText())
        assertEquals(4,decoded.rating)
        assertEquals(author,decoded.recipe)
        java.io.File(root,"android-canonical.toml").writeText(author.toToml(rating=4))
        java.io.File(root,"android-roundtrip.toml").writeText(decoded.recipe.toToml(decoded.rating,decoded.label,decoded.protected))
        for(name in listOf("dynamic-legacy-zero","dynamic-legacy-half","dynamic-explicit-zero","dynamic-explicit-half","dynamic-explicit-full")) {
            val file=java.io.File(root,"$name.toml")
            assertTrue(file.isFile)
            val doc=Recipe.parseDocument(file.readText())
            assertEquals(3,doc.recipe.nativeAdl)
            assertEquals(name.contains("explicit"),doc.recipe.dynamicToneExplicit)
            assertFalse(doc.recipe.monochrome)
            java.io.File(root,"android-$name.toml").writeText(doc.recipe.toToml(doc.rating,doc.label,doc.protected))
        }
    }
}
