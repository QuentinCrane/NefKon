package io.github.quentincrane.nefkon

/** SAF child display names only. Explicitly selected paths and internal assets
 * deliberately do not pass through automatic gallery enumeration. */
internal object GalleryVisibility {
    fun automaticChild(displayName:String):Boolean = !displayName.startsWith('.')
    fun automaticPath(displayName:String,relativeFolder:String):Boolean=
        automaticChild(displayName) && relativeFolder.split('/').none{!automaticChild(it)}
}
