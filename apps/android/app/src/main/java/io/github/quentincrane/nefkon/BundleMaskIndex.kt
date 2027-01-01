package io.github.quentincrane.nefkon

import java.util.Collections

/** One pass over ZIP entries groups exact direct-child mask names by their full folder. */
internal class BundleMaskIndex(files:Map<String,ByteArray>) {
    private val folders=HashMap<String,MutableMap<String,ByteArray>>()
    init{
        for((path,bytes)in files){
            val slash=path.lastIndexOf('/')
            if(slash<0)continue
            val name=path.substring(slash+1)
            if(name.length!=71||!name.endsWith(".nkmask"))continue
            val id=name.substring(0,64)
            if(!id.all{it in '0'..'9'||it in 'a'..'f'})continue
            folders.getOrPut(path.substring(0,slash+1)){LinkedHashMap()}[id]=bytes
        }
    }
    fun assets(prefix:String):Map<String,ByteArray> = folders[prefix]?.let(Collections::unmodifiableMap)?:emptyMap()
}
