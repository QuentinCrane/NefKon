package io.github.quentincrane.nefkon

import java.util.Locale

internal enum class PresetOrigin(val title:String) { All("全部"), Builtin("内置"), Custom("自定义") }
internal object PresetCatalogPolicy {
    const val PAGE_SIZE=12
    private val splitter=Regex("\\s+")
    fun forOrigin(presets:List<AdjustmentPreset>,origin:PresetOrigin)=
        when(origin){PresetOrigin.All->presets;PresetOrigin.Builtin->presets.filter{it.builtin};PresetOrigin.Custom->presets.filter{!it.builtin}}
    fun tokens(query:String)=query.trim().lowercase(Locale.ROOT).split(splitter).filter{it.isNotBlank()}
    fun matchesTerms(terms:List<String>,vararg values:String):Boolean {
        if(terms.isEmpty())return true
        val content=values.joinToString(" ").lowercase(Locale.ROOT)
        return terms.all{it in content}
    }
    fun matches(query:String,vararg values:String)=matchesTerms(tokens(query),*values)
    fun categories(presets:List<AdjustmentPreset>,origin:PresetOrigin)=forOrigin(presets,origin).map{it.category}.distinct()
    fun matching(presets:List<AdjustmentPreset>,origin:PresetOrigin,category:String,query:String):List<AdjustmentPreset> {
        val terms=tokens(query)
        return forOrigin(presets,origin).filter{(category.isBlank()||it.category==category)&&matchesTerms(terms,it.name,it.category)}
    }
    fun duplicateName(custom:List<AdjustmentPreset>,name:String)=custom.any{!it.builtin && it.name==name.trim()}
}
internal data class PresetSaveIntent(val name:String,val category:String,val recipe:Recipe,val fields:PasteFields,val sourceRaw:Boolean)
