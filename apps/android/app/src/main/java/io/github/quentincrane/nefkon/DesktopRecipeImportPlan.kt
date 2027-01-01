package io.github.quentincrane.nefkon

internal enum class DesktopImportDisposition { Applied, Unchanged, Conflict }
internal data class DesktopRecipeRow(val changed:Int?,val stars:Int?,val label:Int?,val protected:Int?,val favorite:Int?,val recipe:String?)
internal data class DesktopRecipePatch(val stars:Int?,val label:Int?,val protected:Int?,val favorite:Int?,val recipe:RecipeColumnWrite)
internal sealed interface DesktopRecipeImportPlan {
    data object Conflict:DesktopRecipeImportPlan
    data object Unchanged:DesktopRecipeImportPlan
    data class Apply(val patch:DesktopRecipePatch):DesktopRecipeImportPlan
}
/** Only import fields with actual changes. Null legacy integers compare as unknown rather
 * than silently matching zero, and local authoring protection matches the SQL changed=0 guard. */
internal fun desktopRecipeImportPlan(row:DesktopRecipeRow?,rating:Int,label:Int,protected:Boolean,favorite:Boolean?,overwriteLocal:Boolean,encoded:()->String?):DesktopRecipeImportPlan {
    if(row==null||(!overwriteLocal&&row.changed!=0))return DesktopRecipeImportPlan.Conflict
    val desired=encoded()
    val p=if(protected)1 else 0
    val f=favorite?.let{if(it)1 else 0}
    val patch=DesktopRecipePatch(rating.takeIf{row.stars!=it},label.takeIf{row.label!=it},p.takeIf{row.protected!=it},f?.takeIf{row.favorite!=it},if(row.recipe==desired)RecipeColumnWrite.Preserve else RecipeColumnWrite.Replace(desired))
    return if(patch.stars==null&&patch.label==null&&patch.protected==null&&patch.favorite==null&&patch.recipe==RecipeColumnWrite.Preserve)DesktopRecipeImportPlan.Unchanged else DesktopRecipeImportPlan.Apply(patch)
}

/** View refresh after import must preserve only fields independently changed in the live editor. */
internal fun mergeHandoffMark(before:Mark,live:Mark,fresh:Mark):Mark=fresh.copy(
    stars=if(live.stars!=before.stars)live.stars else fresh.stars,
    label=if(live.label!=before.label)live.label else fresh.label,
    protected=if(live.protected!=before.protected)live.protected else fresh.protected,
    favorite=if(live.favorite!=before.favorite)live.favorite else fresh.favorite,
    recipe=if(live.recipe!=before.recipe||live.edited!=before.edited)live.recipe else fresh.recipe,
    edited=if(live.recipe!=before.recipe||live.edited!=before.edited)live.edited else fresh.edited,
    offline=if(live.offline!=before.offline)live.offline else fresh.offline,
    hasXmp=if(live.hasXmp!=before.hasXmp)live.hasXmp else fresh.hasXmp
)
