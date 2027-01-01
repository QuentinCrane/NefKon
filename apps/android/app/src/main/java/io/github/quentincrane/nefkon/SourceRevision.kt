package io.github.quentincrane.nefkon

/** Keep legacy size|modified identity, but isolate detected same-metadata replacements. */
internal object SourceRevision {
    fun base(revision:String):String {
        val first=revision.indexOf('|')
        if(first<0)return revision
        val second=revision.indexOf('|',first+1)
        return if(second<0)revision else revision.substring(0,second)
    }
    private fun parseLong(s:String,start:Int,end:Int):Long? {
        if(start>=end)return null
        var i=start
        val negative=s[i]=='-'
        if(negative||s[i]=='+'){i++;if(i>=end)return null}
        val limit=if(negative)Long.MIN_VALUE else -Long.MAX_VALUE
        val min=limit/10
        var result=0L
        while(i<end){
            val d=Character.digit(s[i++],10)
            if(d<0||result<min)return null
            result*=10
            if(result<limit+d)return null
            result-=d
        }
        return if(negative)result else -result
    }
    fun modified(revision:String):Long {
        val first=revision.indexOf('|')
        if(first<0)return 0L
        val second=revision.indexOf('|',first+1)
        return parseLong(revision,first+1,if(second<0)revision.length else second)?:0L
    }
    fun bytes(revision:String):Long {
        val first=revision.indexOf('|')
        return parseLong(revision,0,if(first<0)revision.length else first)?:0L
    }
    fun expected(revision:String)=revision.substringAfter("|sha256=","").takeIf{it.length==64 && it.all{c->c in '0'..'9'||c in 'a'..'f'}}
    fun withDigest(revision:String,digest:String):String {
        require(digest.length==64 && digest.all{it in '0'..'9'||it in 'a'..'f'})
        return "${base(revision)}|sha256=$digest"
    }
    fun mappingKey(uri:String,revision:String)="$uri|${base(revision)}"
}
