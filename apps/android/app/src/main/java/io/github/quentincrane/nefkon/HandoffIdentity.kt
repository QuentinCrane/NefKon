package io.github.quentincrane.nefkon

internal data class HandoffCandidate<T>(val key:String,val path:String,val name:String,val value:T)
internal sealed interface HandoffMatch<out T>{
    data class Found<T>(val candidate:HandoffCandidate<T>):HandoffMatch<T>
    data object Missing:HandoffMatch<Nothing>
    data object Ambiguous:HandoffMatch<Nothing>
    data object InvalidPath:HandoffMatch<Nothing>
}
/** Exact path wins when unambiguous; name-only fallback is allowed only for a unique photo. */
internal class HandoffDestinationIndex<T>(candidates:List<HandoffCandidate<T>>){
    private val unique=candidates.distinctBy{it.key}
    private val byPath=unique.groupBy{it.path.lowercase()}
    private val byName=unique.groupBy{it.name.lowercase()}
    fun matchAll(paths:List<String>):List<HandoffMatch<T>> {
        val matches=paths.map(::match)
        val counts=HashMap<String,Int>()
        for(m in matches)if(m is HandoffMatch.Found){val key=m.candidate.key;counts[key]=(counts[key]?:0)+1}
        return matches.map{m->if(m is HandoffMatch.Found&&counts[m.candidate.key]!=1)HandoffMatch.Ambiguous else m}
    }
    fun match(path:String):HandoffMatch<T>{
        if(path.split('/').any{it.isBlank()||it=="."||it==".."})return HandoffMatch.InvalidPath
        val paths=byPath[path.lowercase()]
        if(paths!=null){
            val exact=paths.filter{it.path==path}
            if(exact.size==1)return HandoffMatch.Found(exact.single())
            return if(paths.size==1)HandoffMatch.Found(paths.single()) else HandoffMatch.Ambiguous
        }
        val names=byName[path.substringAfterLast('/').lowercase()]?:return HandoffMatch.Missing
        return if(names.size==1)HandoffMatch.Found(names.single()) else HandoffMatch.Ambiguous
    }
}
internal fun validHandoffSha(value:String)=value.length==64&&value.all{it in '0'..'9'||it in 'a'..'f'}
internal enum class HandoffProof { Verified, InvalidManifest, SourceMismatch }
/** A stored catalog digest is only a conflict guard, never proof of the currently opened bytes. */
internal fun verifyHandoffSource(manifest:String,stored:String,readActual:()->String):HandoffProof{
    if(!validHandoffSha(manifest))return HandoffProof.InvalidManifest
    val actual=readActual()
    return if(actual==manifest&&(stored.isBlank()||stored.equals(actual,ignoreCase=true)))HandoffProof.Verified else HandoffProof.SourceMismatch
}
