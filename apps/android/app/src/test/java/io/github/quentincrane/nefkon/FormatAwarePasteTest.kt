package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import java.io.File

class FormatAwarePasteTest {
    private val source=Recipe(ev=.75f,warmth=.125f,tint=-.25f,wbPreset=3,wbKelvin=4500,
        nativeWb=3,nativeKelvin=4500,nativeTint=.25f,nativePicture=2,nativeProcess=1,
        nativePcContrast=.5f,nativePcSaturation=.25f,nativePcBrightness=-.25f,nativePcHue=.25f,
        nativePcSharpness=.5f,nativePcClarity=.25f,nativePcMidSharp=.25f,
        nativeFlexTone=listOf(0,5,-5,0,0,0),nativeFlexMixer=List(24){0},
        nativeFlexGrading=listOf(359,100,-100,0,0,0,10,20,30),nativeFlexShared=listOf(50,0),
        nativeAdl=3,nativeDehaze=1,nativePortrait=listOf(-.25f,0f),nativeNr=2,nativeGrain=listOf(0,0),
        rawDenoise=55,aiDenoise=50,aiModel=1,aiDetail=15,aiLastAmount=55,
        dynamicTone=.5f,dynamicToneExplicit=true,style=5,monochrome=true,bwMix=listOf(.25f,0f,0f,0f,0f,0f,0f,-.5f),
        saturation=.25f,brightness=.125f,contrast=.5f,clarity=.25f,turns=1,crop=listOf(.125f,0f,0f,.25f),
        disabledGroups=GROUP_STYLE).sanitized()
    private val target=Recipe(ev=-.25f,warmth=-.125f,tint=.125f,wbPreset=2,wbKelvin=6500,
        nativeWb=2,nativeKelvin=6500,nativeTint=-.25f,nativePicture=1,nativeProcess=2,
        nativePcContrast=-.25f,nativePcSaturation=-.25f,nativePcBrightness=.25f,nativePcHue=-.25f,
        nativePcSharpness=.25f,nativePcClarity=-.25f,nativePcMidSharp=.5f,
        nativeFlexTone=listOf(0,-5,5,0,0,0),nativeFlexMixer=List(24){1},
        nativeFlexGrading=listOf(10,20,30,0,0,0,359,100,-100),nativeFlexShared=listOf(25,0),
        nativeAdl=2,nativeDehaze=0,nativePortrait=listOf(0f,0f),nativeNr=1,nativeGrain=listOf(1,0),
        rawDenoise=25,aiDenoise=20,aiModel=0,aiDetail=5,aiLastAmount=22,
        dynamicTone=.125f,dynamicToneExplicit=false,style=1,monochrome=false,bwMix=listOf(-.125f,0f,0f,0f,0f,0f,0f,.25f),
        saturation=-.125f,brightness=-.25f,contrast=-.125f,clarity=.125f,crop=listOf(.25f,.125f,0f,0f),
        disabledGroups=GROUP_EXPOSURE,bypass=true).sanitized()

    // Independent enumeration of protected Raw-authoring fields.
    private fun rawFields(r:Recipe):List<Any?> = listOf(
        r.wbPreset,r.wbKelvin,r.nativeWb,r.nativeKelvin,r.nativeTint,r.nativePicture,r.nativeProcess,
        r.nativePcContrast,r.nativePcSaturation,r.nativePcBrightness,r.nativePcHue,r.nativePcSharpness,r.nativePcClarity,r.nativePcMidSharp,
        r.nativeFlexTone,r.nativeFlexMixer,r.nativeFlexGrading,r.nativeFlexShared,r.nativeAdl,r.dynamicToneExplicit,
        r.nativeDehaze,r.nativePortrait,r.nativeNr,r.nativeGrain,r.rawDenoise,r.aiDenoise,r.aiModel,r.aiDetail,r.aiLastAmount)
    private val modes=listOf("style" to PasteFields(style=true),"color" to PasteFields(color=true),
        "wb" to PasteFields(whiteBalance=true),"all" to PasteFields.all())

    @Test fun rawOnlyFieldsPreservedWheneverDomainDisallowsThem() {
        assertNotEquals(rawFields(source),rawFields(target))
        for(targetRaw in listOf(true,false))for(sourceRaw in listOf(true,false,null)) {
            val result=PasteFields.all().apply(target,source,targetRaw,sourceRaw)
            if(targetRaw&&sourceRaw!=false)assertEquals(rawFields(source),rawFields(result))
            else assertEquals(rawFields(target),rawFields(result))
            assertEquals(source.ev,result.ev,0f)
            assertEquals(source.warmth,result.warmth,0f);assertEquals(source.tint,result.tint,0f)
            assertEquals(source.dynamicTone,result.dynamicTone,0f)
            assertEquals(source.style,result.style);assertEquals(source.monochrome,result.monochrome)
            assertEquals(source.bwMix,result.bwMix);assertEquals(source.saturation,result.saturation,0f)
            assertEquals(source.crop,result.crop);assertEquals(target.bypass,result.bypass)
        }
    }
    @Test fun styleOwnsMonochromeAndColorLeavesStyleUntouched() {
        val style=PasteFields(style=true).apply(target,source)
        assertEquals(source.monochrome,style.monochrome);assertEquals(source.bwMix,style.bwMix)
        assertEquals(target.saturation,style.saturation,0f);assertEquals(target.dynamicTone,style.dynamicTone,0f)
        assertFalse(style.isGroupEnabled(GROUP_STYLE));assertEquals(target.crop,style.crop)
        val color=PasteFields(color=true).apply(target,source)
        assertEquals(target.monochrome,color.monochrome);assertEquals(target.bwMix,color.bwMix)
        assertEquals(source.saturation,color.saturation,0f);assertEquals(target.style,color.style)
        assertEquals(target.disabledGroups,color.disabledGroups)
    }
    @Test fun batchUndoKeepsNewRawAuthoringAndUnrelatedColor() {
        val fields=PasteFields(style=true)
        val applied=fields.apply(target,source,true,false)
        val now=applied.copy(nativePicture=3,saturation=.5f)
        val restored=checkNotNull(PasteFields.reverseBatchGrade(fields,source,target,now,true,false))
        assertEquals(target.monochrome,restored.monochrome);assertEquals(target.bwMix,restored.bwMix)
        assertEquals(3,restored.nativePicture);assertEquals(.5f,restored.saturation,0f)
        assertNull(PasteFields.reverseBatchGrade(fields,source,target,now.copy(monochrome=false),true,false))
    }
    @Test fun oldPresetMaskBitsCompatibleAndNewRasterPresetRemembersDomain() {
        for(fields in listOf(PasteFields(),PasteFields.all(),PasteFields.tone())) {
            for(domain in listOf(true,false,null)) {
                val mask=fields.encodeMask() or presetDomainBits(domain)
                assertEquals(fields,decodePasteFieldsMask(mask));assertEquals(domain,decodePresetSourceRaw(mask))
            }
        }
        assertEquals(false,decodePresetSourceRaw(0x180))
        val rasterPreset=AdjustmentPreset("raster","test",source,sourceRaw=false)
        val rawResult=rasterPreset.applyTo(target,true)
        assertEquals(rawFields(target),rawFields(rawResult))
        assertEquals(rawFields(source),rawFields(rasterPreset.copy(sourceRaw=null).applyTo(target,true)))
        assertEquals(rawFields(target),rawFields(rasterPreset.copy(sourceRaw=true).applyTo(target,false)))
    }
    @Test fun activeAiDenoiseSourceCannotOverwriteProtectedTarget() {
        val s=source.copy(rawDenoise=0,aiDenoise=50,aiModel=1).sanitized()
        val d=target.copy(rawDenoise=0,aiDenoise=20,aiModel=2).sanitized()
        assertEquals(50,s.aiDenoise);assertEquals(20,d.aiDenoise)
        for(targetRaw in listOf(true,false))for(sourceRaw in listOf(true,false,null)) {
            val result=PasteFields.all().apply(d,s,targetRaw,sourceRaw)
            assertEquals(if(targetRaw&&sourceRaw!=false)50 else 20,result.aiDenoise)
            assertEquals(if(targetRaw&&sourceRaw!=false)1 else 2,result.aiModel)
            assertEquals(if(targetRaw&&sourceRaw!=false)55 else 22,result.aiLastAmount)
        }
    }
    @Test fun actualCanonicalRustParityWhenRequested() {
        val dir=System.getenv("NEFKON_FORMAT_PASTE_INTEROP_DIR")?.let(::File)?:return
        dir.mkdirs()
        val strict=System.getenv("NEFKON_FORMAT_PASTE_INTEROP_REQUIRE_RUST")=="1"
        fun checkCases(prefix:String,s:Recipe,d:Recipe,groups:List<Pair<String,PasteFields>>) {
            File(dir,"${prefix}source.toml").writeText(s.toToml(rating=-1,label=2))
            File(dir,"${prefix}target.toml").writeText(d.toToml(rating=4,label=3,protected=true))
            for((name,fields) in groups)for(targetRaw in listOf(true,false))for(sourceRaw in listOf(true,false,null)) {
                val key="$prefix$name-${if(targetRaw)"raw"else"raster"}-${sourceRaw?.let{if(it)"raw"else"raster"}?:"unknown"}"
                val expected=fields.apply(d,s,targetRaw,sourceRaw)
                File(dir,"android-$key.toml").writeText(expected.toToml(rating=4,label=3,protected=true))
                val rust=File(dir,"rust-$key.toml")
                if(strict)assertTrue("Missing Rust parity fixture $key",rust.isFile)
                if(rust.isFile){
                    val expectedDoc=Recipe.parseDocument(expected.toToml(rating=4,label=3,protected=true))
                    assertEquals("Rust parity $key",expectedDoc,Recipe.parseDocument(rust.readText()))
                }
            }
        }
        checkCases("",source,target,modes)
        checkCases("ai-",source.copy(rawDenoise=0,aiDenoise=50,aiModel=1).sanitized(),
            target.copy(rawDenoise=0,aiDenoise=20,aiModel=2).sanitized(),listOf("all" to PasteFields.all()))
    }
}
