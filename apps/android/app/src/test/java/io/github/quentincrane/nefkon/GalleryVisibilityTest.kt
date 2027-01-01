package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class GalleryVisibilityTest {
    @Test fun automaticSafWalkSkipsDotBasenamesBeforeRecursion() {
        // Model the scanner's directory-first traversal: a filtered parent
        // must not have its children visited, even when they look like photos.
        val tree=mapOf("" to listOf("visible.NEF",".thumb.NEF",".DS_Store",".hidden/","photos/","NefKon Edits/"),
            "photos/" to listOf("child.NEF","photo.final.jpg",".cache/"),
            ".hidden/" to listOf("hidden.NEF"),"photos/.cache/" to listOf("cached.NEF"))
        val visited=mutableListOf<String>();val indexed=mutableListOf<String>()
        fun walk(parent:String) {
            for(entry in tree[parent].orEmpty()) {
                val basename=entry.removeSuffix("/")
                if(!GalleryVisibility.automaticChild(basename))continue
                val path=parent+entry
                visited+=path
                if(entry.endsWith("/")) {
                    if(entry!="NefKon Edits/")walk(path)
                } else if(entry.substringAfterLast('.').lowercase() in listOf("nef","jpg"))indexed+=path
            }
        }
        walk("")
        assertEquals(listOf("visible.NEF","photos/child.NEF","photos/photo.final.jpg"),indexed)
        assertFalse(visited.any{it.startsWith(".") || "/." in it})
        assertTrue("known sidecar root remains available",visited.contains("NefKon Edits/"))
        for(name in listOf(".",".thumb.NEF",".DS_Store",".cache",".hidden"))assertFalse(GalleryVisibility.automaticChild(name))
        for(name in listOf("a.NEF","photo.final.jpg","NefKon Edits","NefKon Masks","NefKon Versions"))assertTrue(GalleryVisibility.automaticChild(name))
    }
    @Test fun hiddenAliasDoesNotConsumeVisibleDocumentIdentity() {
        val seen=hashSetOf<String>()
        val visible=listOf("id" to ".hidden.NEF","id" to "visible.NEF","id" to "duplicate.NEF")
            .filter{(_,name)->GalleryVisibility.automaticChild(name)}
            .filter{(id,_)->seen.add(id)}
        assertEquals(listOf("id" to "visible.NEF"),visible)
    }
    @Test fun restoredAutomaticDirectoryUsesRelativePathOnly() {
        assertTrue(GalleryVisibility.automaticPath("photo.NEF",""))
        assertTrue(GalleryVisibility.automaticPath("photo.final.NEF","album/holiday/"))
        assertFalse(GalleryVisibility.automaticPath(".thumb.NEF","album/"))
        assertFalse(GalleryVisibility.automaticPath("photo.NEF","album/.cache/"))
        assertFalse(GalleryVisibility.automaticPath("photo.NEF",".hidden/album/"))
    }
}
