package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import kotlin.math.abs
import kotlin.random.Random

class VisualCropTest {
    @Test fun freeEdgesMoveWithoutChangingOppositeEdges() {
        val initial=VisualCrop(.2f,.1f,.8f,.9f)
        val left=initial.move(CropHandle.Left,.1f,0f,null)
        assertEquals(.3f,left.left,.00001f);assertEquals(initial.right,left.right,0f)
        assertEquals(initial.height,left.height,0f)
        val moved=initial.move(CropHandle.Move,3f,-3f,null)
        assertTrue(moved.valid())
        assertEquals(initial.width,moved.width,.00001f)
        assertEquals(initial.height,moved.height,.00001f)
        assertEquals(1f,moved.right,0f);assertEquals(0f,moved.top,0f)
    }
    @Test fun aspectLockedCornerStaysAnchoredAndBounded() {
        for(ratio in listOf(.3f,.5f,1f,1.8f,4f)) {
            val initial=VisualCrop.centered(ratio)!!
            for(handle in listOf(CropHandle.TopLeft,CropHandle.TopRight,CropHandle.BottomLeft,CropHandle.BottomRight)) {
                for(delta in listOf(-2f,-.2f,.07f,2f)) {
                    val box=initial.move(handle,delta,delta,ratio)
                    assertTrue(box.valid())
                    assertEquals(ratio,box.width/box.height,.0001f)
                    if(handle.x<0)assertEquals(initial.right,box.right,0f)else assertEquals(initial.left,box.left,0f)
                    if(handle.y<0)assertEquals(initial.bottom,box.bottom,0f)else assertEquals(initial.top,box.top,0f)
                }
            }
        }
        assertNull(VisualCrop.centered(.0001f));assertNull(VisualCrop.centered(Float.NaN))
    }
    @Test fun allFreeHandlesMaintainRecipeConstraints() {
        val rng=Random(42)
        var box=VisualCrop.Full
        repeat(5000) {
            val handle=CropHandle.entries[rng.nextInt(CropHandle.entries.size)]
            box=box.move(handle,rng.nextFloat()*2-1,rng.nextFloat()*2-1,null)
            assertTrue(box.valid());assertTrue(box.margins()[0]+box.margins()[2]<=.960001f)
            assertTrue(box.margins()[1]+box.margins()[3]<=.960001f)
        }
    }
    @Test fun hitTargetsAndLetterbox() {
        val b=VisualCrop(.2f,.2f,.8f,.8f)
        assertEquals(CropHandle.TopLeft,b.hit(.19f,.18f,.04f,.05f,false))
        assertEquals(CropHandle.Left,b.hit(.2f,.5f,.04f,.05f,false))
        assertEquals(CropHandle.Move,b.hit(.5f,.5f,.04f,.05f,true))
        assertNull(b.hit(.07f,.5f,.04f,.05f,true))
        val fit=MaskViewport.fit(500f,800f,1000,500)!!
        assertEquals(275f,fit.top,.001f);assertNull(fit.point(250f,200f))
    }
    @Test fun recipeCropOnlyAndRotatedDimensions() {
        val before=Recipe(turns=1,ev=.4f,straighten=2f,perspective=listOf(.1f,-.1f),crop=listOf(.12f,.08f,.15f,.2f))
        val rect=VisualCrop.centered(1f/(3712f/5568f))!!
        val after=before.copy(crop=rect.margins())
        assertEquals(before,after.copy(crop=before.crop))
        assertEquals(rect,VisualCrop.from(after.crop))
        assertTrue(VisualCrop.from(before.crop).valid())
    }
    @Test fun actualCropRecipeFixtureWhenRequested() {
        val root=System.getenv("NEFKON_VISUAL_CROP_INTEROP_DIR")?.let{java.io.File(it)}?:return
        root.mkdirs()
        val base=Recipe(turns=1,ev=.4f,straighten=2f,perspective=listOf(.1f,-.1f))
        val crop=VisualCrop.centered(1.5f)!!.move(CropHandle.TopLeft,.08f,.12f,1.5f)
        val edited=base.copy(crop=crop.margins())
        assertTrue(crop.valid())
        val decoded=Recipe.parse(edited.toToml())
        assertEquals(edited.toToml(),decoded.toToml())
        edited.crop.zip(decoded.crop).forEach{(a,b)->assertEquals(a,b,.000006f)}
        java.io.File(root,"uncropped.toml").writeText(base.toToml())
        java.io.File(root,"cropped.toml").writeText(edited.toToml())
        java.io.File(root,"margins.txt").writeText(decoded.crop.joinToString(","))
    }
}
