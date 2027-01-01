package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import kotlin.math.*
import java.io.File

class FreehandStrokeTest {
    private fun stroke(n:Int,offset:Int=0)=ManualMaskGeometry(ManualMaskKind.Stroke,radiusX=.025f,
        stroke=List(n){i->((i+offset)*417 and 65535) or (((i+offset)*739 and 65535) shl 16)})

    @Test fun packingCanonicalAndStrict() {
        val pts=listOf(BrushStrokePath.pack(MaskPoint(0f,1f)),BrushStrokePath.pack(MaskPoint(.5f,.5f)),
            0x89abcdef.toInt(),BrushStrokePath.pack(MaskPoint(1f,0f)))
        assertEquals("0000ffff00800080efcdab89ffff0000",BrushStrokePath.hex(pts))
        assertEquals(pts,BrushStrokePath.decode(BrushStrokePath.hex(pts)))
        assertEquals(MaskPoint(0f,1f),BrushStrokePath.unpack(pts[0]))
        assertTrue(abs(BrushStrokePath.unpack(pts[1]).x-.5f)<=.5f/65535f+1e-7f)
        assertTrue(runCatching{BrushStrokePath.decode("AAAA0000")}.isFailure)
        assertTrue(runCatching{BrushStrokePath.decode("0000000")}.isFailure)
        assertTrue(runCatching{BrushStrokePath.decode("00000000".repeat(513))}.isFailure)
    }
    @Test fun oneComponentPerStrokeAndRoundTrip() {
        var s=DesktopMaskStack().addManual(stroke(30)).second
        s=s.addManual(stroke(64,100),0,MaskCombine.Intersect).second
        s=s.addManual(ManualMaskGeometry(ManualMaskKind.Brush)).second
        assertEquals(3,s.components.size);assertEquals(94,s.strokePool.size)
        assertEquals(0..29,s.components[0].strokeRange);assertEquals(30..93,s.components[1].strokeRange)
        val recipe=Recipe(maskStack=s)
        assertEquals(s,Recipe.parse(recipe.toToml()).maskStack)
        assertEquals(stroke(64,100).stroke,ManualMaskGeometry.from(s.components[1],s.strokePool)?.stroke)
        val preset=PasteFields.all().apply(Recipe(),recipe)
        assertEquals(s,preset.maskStack)
        assertFalse(Recipe(maskStack=DesktopMaskStack().addManual(ManualMaskGeometry(ManualMaskKind.Brush)).second).toToml().contains("stroke_pool"))
        val changed=s.editManual(0,stroke(4,20),MaskCombine.Subtract)
        assertEquals(4..67,changed.components[1].strokeRange)
        assertEquals(s.strokePoints(s.components[1]),changed.strokePoints(changed.components[1]))
        val deleted=changed.removeComponent(0)
        assertEquals(0..63,deleted.components[0].strokeRange)
        assertEquals(64,deleted.strokePool.size)
        val removed=deleted.removeLayer(0)
        assertTrue(removed.strokePool.isEmpty());assertEquals(1,removed.components.size)
        assertFalse(removed.toml{it.toString()}.contains("stroke_pool"))
    }
    @Test fun capacityAndInvalidRangesRejectWithoutPartialStroke() {
        var s=DesktopMaskStack().addManual(stroke(128)).second
        repeat(3){s=s.addManual(stroke(128,it+1),0,MaskCombine.Add).second}
        assertEquals(512,s.strokePool.size)
        assertTrue(runCatching{s.addManual(stroke(1),0,MaskCombine.Add)}.isFailure)
        assertEquals(4,s.components.size)
        val recipe=Recipe(maskStack=s)
        val text=recipe.toToml()
        assertTrue(runCatching{Recipe.parse(text.replaceFirst("first = 0","first = 1"))}.isFailure)
        assertTrue(runCatching{Recipe.parse(text.replaceFirst("count = 128","count = 129"))}.isFailure)
        val idx=text.lastIndexOf("kind = \"linear\"")
        assertTrue(idx>=0)
        assertTrue(runCatching{Recipe.parse(text.substring(0,idx)+text.substring(idx).replaceFirst("kind = \"linear\"","kind = \"stroke\""))}.isFailure)
        assertTrue(runCatching{Recipe.parse(text.replaceFirst(Regex("stroke_pool = \"[^\"]+\""),"stroke_pool = \"00000000\""))}.isFailure)
    }
    @Test fun aspectCorrectRdpKeepsEndpointsAndRefusesComplexPath() {
        for(aspect in listOf(1.5f,2f/3f)) {
            val curve=List(512){i->val t=i/511.0;BrushStrokePath.pack(MaskPoint((.1+.8*t).toFloat(),(.5+.22*sin(t*2*PI)).toFloat()))}
            val s=checkNotNull(BrushStrokePath.simplify(curve,aspect,.025f,128))
            assertTrue(s.size in 15..40);assertEquals(curve.first(),s.first());assertEquals(curve.last(),s.last())
            assertEquals(s,BrushStrokePath.simplify(curve,aspect,.025f,128))
            assertNull(BrushStrokePath.simplify(curve,aspect,.025f,2))
            val wild=List(512){i->BrushStrokePath.pack(MaskPoint(i/511f,if(i%2==0).1f else .9f))}
            assertNull(BrushStrokePath.simplify(wild,aspect,.004f,128))
        }
    }
    @Test fun tapsDuplicatesAndOverflow() {
        val c=BrushStrokePath.Capture()
        repeat(500){c.add(MaskPoint(.5f,.5f))}
        assertEquals(listOf(BrushStrokePath.pack(MaskPoint(.5f,.5f))),c.finish(1f,.02f,1))
        assertNull(c.finish(1f,.02f,0))
        val crowded=BrushStrokePath.Capture()
        repeat(BrushStrokePath.RAW_LIMIT+1){crowded.add(MaskPoint((it%2).toFloat(),if(it%2==0).1f else .9f))}
        assertTrue(crowded.overflow);assertNull(crowded.finish(1f,.02f,128))
        assertEquals(BrushStrokePath.RAW_LIMIT,crowded.view().size)
    }
    @Test fun adaptivePaintingViewportKeepsControlsOutOfGestureSurface() {
        val phone=ManualMaskViewport.plan(344,672)
        assertFalse(phone.side);assertTrue(phone.sticky);assertTrue(phone.previewHeight in 122..300)
        val landscape=ManualMaskViewport.plan(760,304)
        assertTrue(landscape.side);assertTrue(landscape.controlWidth in 232..330)
        val tablet=ManualMaskViewport.plan(1200,900)
        assertEquals(780,tablet.width);assertEquals(670,tablet.height);assertTrue(tablet.side)
        val short=ManualMaskViewport.plan(300,250)
        assertFalse(short.side);assertFalse(short.sticky)
    }
    @Test fun actualCrossPlatformRecipeWhenRequested() {
        val dir=System.getenv("NEFKON_STROKE_INTEROP_DIR")
        org.junit.Assume.assumeTrue(!dir.isNullOrBlank())
        val root=File(checkNotNull(dir)).canonicalFile
        root.mkdirs()
        fun publish(name:String,value:String) {
            val file=File(root,name)
            if(file.exists())assertEquals(value,file.readText()) else file.writeText(value)
        }
        val old=ManualMaskGeometry(ManualMaskKind.Brush,start=MaskPoint(.1f,.1f),end=MaskPoint(.8f,.8f),radiusX=.06f,feather=.45f,flow=.9f)
        fun drawn(vararg points:MaskPoint)=ManualMaskGeometry(ManualMaskKind.Stroke,radiusX=.12f,feather=.4f,flow=.8f,stroke=points.map(BrushStrokePath::pack))
        val base=DesktopMaskStack().addManual(old).second
            .addManual(drawn(MaskPoint(.2f,.2f),MaskPoint(.3f,.7f),MaskPoint(.9f,.6f)),0,MaskCombine.Intersect).second
            .addManual(drawn(MaskPoint(.5f,.4f))).second
            .addManual(drawn(MaskPoint(.4f,.2f),MaskPoint(.8f,.5f)),1,MaskCombine.Subtract).second
        val authored=base.updateLayer(0,base.layers[0].copy(ev=.75f,shadows=.2f))
            .updateLayer(1,base.layers[1].copy(ev=-.75f,saturation=-.3f))
        val android=Recipe(maskStack=authored).setGroupEnabled(GROUP_LOCAL,true)
        publish("android-stroke.toml",android.toToml())
        val rustRdp=File(root,"rust-rdp.txt")
        if(rustRdp.isFile) {
            val points=List(512){i -> val u=i%128; val y=12000+(if(u<64)u else 127-u)*190+i%3
                (1000+i*121) or (y shl 16)}
            val actual=listOf(1.5f,2f/3f).map{aspect->BrushStrokePath.hex(checkNotNull(BrushStrokePath.simplify(points,aspect,.025f,128)))}
            assertEquals(rustRdp.readLines().filter{it.isNotBlank()},actual)
            publish("android-rdp.txt",actual.joinToString("\n",postfix="\n"))
        }
        val normalizedFile=File(root,"rust-android-stroke.toml")
        if(normalizedFile.isFile){
            val normalized=Recipe.parse(normalizedFile.readText())
            assertEquals(android.maskStack.strokePool,normalized.maskStack.strokePool)
            assertEquals(android.maskStack.layers,normalized.maskStack.layers)
            assertEquals(android.maskStack.components.map{it.operation},normalized.maskStack.components.map{it.operation})
            assertEquals(android.maskStack.components.map{ManualMaskGeometry.from(it,android.maskStack.strokePool)},
                normalized.maskStack.components.map{ManualMaskGeometry.from(it,normalized.maskStack.strokePool)})
            publish("android-rust-android-stroke.toml",normalized.toToml())
        }
        val desktopFile=File(root,"desktop-stroke.toml")
        if(desktopFile.isFile){
            val desktop=Recipe.parse(desktopFile.readText())
            assertTrue(desktop.maskStack.strokePool.isNotEmpty())
            assertTrue(desktop.maskStack.components.any { it.strokeRange!=null })
            assertEquals(desktop.maskStack,Recipe.parse(desktop.toToml()).maskStack)
            publish("android-desktop-stroke.toml",desktop.toToml())
        }
    }
}
