package io.github.quentincrane.nefkon

/** Review/rating operations must not serialize or validate a recipe they
 * did not author. If authoring changes, the complete recipe path is required. */
internal fun recipeWriteRequired(before:Mark?,after:Mark):Boolean =
    before==null || before.edited!=after.edited || before.recipe!=after.recipe

/** Merge only fields this successful operation wrote to the database.
 * Source presence/XMP are always live; a review-only write also leaves a
 * concurrently refreshed authored recipe untouched. */
internal fun mergePublishedMark(pending:Mark,current:Mark,recipeWritten:Boolean):Mark {
    val recipe=if(recipeWritten)pending.recipe else current.recipe
    val edited=if(recipeWritten)pending.edited else current.edited
    if(pending.offline==current.offline && pending.hasXmp==current.hasXmp &&
        pending.recipe===recipe && pending.edited==edited)return pending
    return pending.copy(offline=current.offline,hasXmp=current.hasXmp,recipe=recipe,edited=edited)
}

/** One-entry per-batch reuse only; no process cache or retained large
 * catalog. Typed recipes are immutable and encode canonically. */
internal class BatchRecipeEncoding(private val compute:(Recipe)->String={it.encode()}) {
    private var previous:Recipe?=null
    private var text:String?=null
    fun encode(recipe:Recipe):String {
        val ready=text
        if(ready!=null && previous==recipe)return ready
        return compute(recipe).also{previous=recipe;text=it}
    }
}