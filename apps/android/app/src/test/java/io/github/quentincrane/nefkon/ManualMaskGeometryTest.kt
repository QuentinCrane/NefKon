package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import java.io.File

class ManualMaskGeometryTest {
    @Test fun canonicalShapesRoundTripAndPreserveUnchangedAssets() {
        val asset = "ab".repeat(32)
        val original=DesktopMaskStack().addRaster(asset)
        val (layer,s1)=original.addManual(ManualMaskGeometry(ManualMaskKind.Linear),0,MaskCombine.Subtract)
        assertEquals(0,layer)
        val (_,s2)=s1.addManual(ManualMaskGeometry(ManualMaskKind.Radial),0,MaskCombine.Intersect)
        val (_,s3)=s2.addManual(ManualMaskGeometry(ManualMaskKind.Brush),null)
        val (_,s4)=s3.addManual(ManualMaskGeometry(ManualMaskKind.Luminance),1,MaskCombine.Add)
        assertEquals(listOf(asset),s4.rasterIds)
        assertEquals(listOf("add","subtract","intersect","add","add"),s4.components.map { it.operation })
        assertEquals(original.components.first(),s4.components.first())
        val recipe=Recipe(maskStack=s4).setGroupEnabled(GROUP_LOCAL,true)
        assertEquals(s4,Recipe.parse(recipe.toToml()).maskStack)
        assertEquals(ManualMaskKind.entries.filter { it!=ManualMaskKind.ColorRange && it!=ManualMaskKind.Stroke }.toSet(),s4.components.mapNotNull { ManualMaskGeometry.from(it)?.kind }.toSet())
        val new=s4.editManual(1,ManualMaskGeometry(ManualMaskKind.Linear,end=MaskPoint(.95f,.2f)),MaskCombine.Add)
        assertEquals(s4.components[0],new.components[0]);assertEquals(s4.components[2],new.components[2])
        assertEquals("add",new.components[1].operation)
        assertEquals(s4.layers,new.layers)
        val removed=new.removeComponent(3).removeComponent(3)
        assertFalse(removed.layers[1].active)
        assertEquals(3,removed.components.size)
        assertEquals(listOf(asset),removed.rasterIds)
    }
    @Test fun colorRangeRoundTripAndCombination() {
        val color=ManualMaskGeometry(ManualMaskKind.ColorRange,target=MaskRgb(.12f,.23f,.75f),tolerance=.27f,feather=.6f)
        assertEquals(color,ManualMaskGeometry.from(DesktopMaskComponent(shape=color.shape())))
        assertFalse(color.copy(target=MaskRgb(Float.NaN,0f,1f)).valid())
        assertFalse(color.copy(tolerance=0f).valid())
        assertTrue(color.copy(tolerance=.001f).valid())
        val a=DesktopMaskStack().addManual(ManualMaskGeometry(ManualMaskKind.Linear)).second
        val b=a.addManual(color,0,MaskCombine.Intersect).second
        assertEquals(b,Recipe.parse(Recipe(maskStack=b).toToml()).maskStack)
        assertEquals(a.components[0],b.components[0])
        val c=b.editManual(1,color.copy(tolerance=.45f),MaskCombine.Subtract)
        assertEquals(MaskCombine.Subtract.wire,c.components[1].operation)
        assertEquals(.45f,ManualMaskGeometry.from(c.components[1])!!.tolerance,0.00001f)
    }
    @Test fun writeActualColorInteropRecipeWhenRequested() {
        val location=System.getenv("NEFKON_MANUAL_INTEROP_DIR")
        org.junit.Assume.assumeTrue(!location.isNullOrBlank())
        val s=DesktopMaskStack().addManual(ManualMaskGeometry(ManualMaskKind.ColorRange,target=MaskRgb(.70f,.45f,.20f),tolerance=.40f,feather=.3f)).second
        val recipe=Recipe(maskStack=s.updateLayer(0,s.layers[0].copy(ev=1.0f))).setGroupEnabled(GROUP_LOCAL,true)
        val out=File(checkNotNull(location),"android-color-mask.toml")
        out.parentFile!!.mkdirs()
        if(out.exists()) assertEquals(recipe.toToml(),out.readText()) else out.writeText(recipe.toToml())
    }
    @Test fun geometryBoundariesAndCapacity() {
        val linear=ManualMaskGeometry(ManualMaskKind.Linear)
        assertFalse(linear.copy(end=linear.start).valid())
        assertFalse(linear.copy(start=MaskPoint(-.1f,.5f)).valid())
        assertFalse(ManualMaskGeometry(ManualMaskKind.Radial,radiusX=Float.NaN).valid())
        assertFalse(ManualMaskGeometry(ManualMaskKind.Brush,radiusX=.6f).valid())
        assertFalse(ManualMaskGeometry(ManualMaskKind.Luminance,low=.9f,high=.2f).valid())
        var s=DesktopMaskStack()
        repeat(4) { s=s.addManual(linear).second }
        assertThrows(IllegalArgumentException::class.java) { s.addManual(linear) }
        repeat(28) { s=s.addManual(linear,0,MaskCombine.Add).second }
        assertEquals(32,s.components.size)
        assertThrows(IllegalArgumentException::class.java) { s.addManual(linear,0,MaskCombine.Add) }
        assertEquals(s,Recipe.parse(Recipe(maskStack=s).toToml()).maskStack)
        assertThrows(IllegalArgumentException::class.java) { DesktopMaskStack().addManual(linear,null,MaskCombine.Intersect) }
    }
    @Test fun letterboxGeometryUsesSourceSpace() {
        val viewport=checkNotNull(MaskViewport.fit(200f,200f,400,200))
        assertEquals(MaskViewport(0f,50f,200f,100f),viewport)
        assertNull(viewport.point(10f,30f))
        assertEquals(MaskPoint(.5f,.5f),viewport.point(100f,100f))
        assertEquals(MaskPoint(1f,0f),viewport.point(300f,-50f,true))
        val portrait=checkNotNull(MaskViewport.fit(200f,200f,200,400))
        assertNotNull(portrait.point(50f,0f));assertNull(portrait.point(49f,0f))
        assertNull(MaskViewport.fit(0f,100f,1,1))
    }
    @Test fun writeActualInteropRecipeWhenRequested() {
        val location=System.getenv("NEFKON_MANUAL_INTEROP_DIR")
        org.junit.Assume.assumeTrue(!location.isNullOrBlank())
        val s=DesktopMaskStack().addManual(ManualMaskGeometry(ManualMaskKind.Linear)).second
            .addManual(ManualMaskGeometry(ManualMaskKind.Radial),0,MaskCombine.Intersect).second
            .addManual(ManualMaskGeometry(ManualMaskKind.Brush),0,MaskCombine.Subtract).second
            .addManual(ManualMaskGeometry(ManualMaskKind.Luminance)).second
        val recipe=Recipe(maskStack=s.updateLayer(0,s.layers[0].copy(ev=1.0f)).updateLayer(1,s.layers[1].copy(ev=-.5f))).setGroupEnabled(GROUP_LOCAL,true)
        val out=File(checkNotNull(location),"android-manual.toml")
        out.parentFile!!.mkdirs()
        if(out.exists()) assertEquals(recipe.toToml(),out.readText()) else out.writeText(recipe.toToml())
    }
}
