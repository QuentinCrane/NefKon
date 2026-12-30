package io.github.quentincrane.nefkon

/** Keep legacy size|modified identity, but isolate detected same-metadata replacements. */
internal object SourceRevision {
    fun base(revision:String)=revision.split('|').take(2).joinToString("|")
    fun modified(revision:String)=base(revision).substringAfter('|',"0").toLongOrNull() ?: 0L
    fun expected(revision:String)=revision.substringAfter("|sha256=","").takeIf{it.length==64 && it.all{c->c in '0'..'9'||c in 'a'..'f'}}
    fun withDigest(revision:String,digest:String):String {
        require(digest.length==64 && digest.all{it in '0'..'9'||it in 'a'..'f'})
        return "${base(revision)}|sha256=$digest"
    }
    fun mappingKey(uri:String,revision:String)="$uri|${base(revision)}"
}
