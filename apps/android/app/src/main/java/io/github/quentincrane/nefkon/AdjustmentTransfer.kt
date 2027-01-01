package io.github.quentincrane.nefkon

/** Source format is session metadata, never a new authored recipe field. */
internal data class AdjustmentTransfer(val recipe:Recipe,val sourceRaw:Boolean?)
internal fun allowRawAuthoring(targetRaw:Boolean,sourceRaw:Boolean?)=targetRaw && sourceRaw!=false

/** Match the shared core: new cross-domain pastes keep target RAW authoring
 * intact instead of introducing invisible Nikon/sensor parameters. Existing
 * recipes are not normalized on load or when rendered. */
internal fun preserveRawAuthoring(before:Recipe,after:Recipe,allowRaw:Boolean):Recipe =
    if(allowRaw)after else after.copy(
        wbPreset=before.wbPreset,wbKelvin=before.wbKelvin,
        nativeWb=before.nativeWb,nativeKelvin=before.nativeKelvin,nativeTint=before.nativeTint,
        nativePicture=before.nativePicture,nativeProcess=before.nativeProcess,
        nativePcContrast=before.nativePcContrast,nativePcSaturation=before.nativePcSaturation,
        nativePcBrightness=before.nativePcBrightness,nativePcHue=before.nativePcHue,
        nativePcSharpness=before.nativePcSharpness,nativePcClarity=before.nativePcClarity,nativePcMidSharp=before.nativePcMidSharp,
        nativeFlexTone=before.nativeFlexTone,nativeFlexMixer=before.nativeFlexMixer,
        nativeFlexGrading=before.nativeFlexGrading,nativeFlexShared=before.nativeFlexShared,
        nativeAdl=before.nativeAdl,dynamicToneExplicit=before.dynamicToneExplicit,
        nativeDehaze=before.nativeDehaze,nativePortrait=before.nativePortrait,nativeNr=before.nativeNr,nativeGrain=before.nativeGrain,
        rawDenoise=before.rawDenoise,aiDenoise=before.aiDenoise,aiModel=before.aiModel,
        aiDetail=before.aiDetail,aiLastAmount=before.aiLastAmount
    )
