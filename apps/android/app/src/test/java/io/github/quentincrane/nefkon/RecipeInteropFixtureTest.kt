package io.github.quentincrane.nefkon

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeNotNull
import org.junit.Assume.assumeTrue
import org.junit.Test

class RecipeInteropFixtureTest {
    private fun directory(): File {
        val path = System.getenv("NEFKON_INTEROP_FIXTURE_DIR")
        assumeNotNull(path)
        return File(checkNotNull(path))
    }
    private fun expected() = Recipe(ev=.93f, warmth=-.25f, wbPreset=3, wbKelvin=5200,
        shadows=.2f, nativeWb=3, nativeTint=0f, nativePcContrast=0f,
        nativeFlexTone=listOf(0,0,10,-5,0,0),
        nativeFlexGrading=listOf(359,10,-3,0,0,0,15,40,7),
        nativeFlexShared=listOf(50,0), crop=listOf(.05f,.04f,.07f,.08f),
        curves=listOf(listOf(.02f,-.03f,.04f),listOf(.01f,0f,-.01f),
            listOf(0f,.02f,0f),listOf(-.02f,0f,.02f)))

    @Test fun exportActualAndroidSerializerFixture() {
        val root=directory()
        assumeTrue(root.isDirectory)
        File(root,"android-generated.toml").writeText(expected().toToml(4,6,true))
    }

    @Test fun importActualDesktopSerializerFixture() {
        val fixture=File(directory(),"desktop-generated.toml")
        assumeTrue(fixture.isFile)
        val parsed=DesktopRecipeImport.parse(fixture.inputStream()){ it }!!
        assertEquals(expected().sanitized(),parsed.recipe)
        assertEquals(4,parsed.rating)
        assertEquals(6,parsed.label)
        assertEquals(true,parsed.protected)
    }
}
