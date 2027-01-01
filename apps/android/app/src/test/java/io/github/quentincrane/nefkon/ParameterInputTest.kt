package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test

class ParameterInputTest {
    @Test fun exactSignedDecimalAndLocaleInput() {
        val range=-5f..5f
        assertEquals(1.37f,ParameterInput.parse("+1.37",range,.01f)!!,.000001f)
        assertEquals(-1.37f,ParameterInput.parse("−1,37",range,.01f)!!,.000001f)
        assertEquals(.05f,ParameterInput.parse(".05",range,.01f)!!,.000001f)
        assertEquals(.05f,ParameterInput.parse(" 0,05 ",range,.01f)!!,.000001f)
        assertEquals(0f,ParameterInput.parse("-0",range,.01f)!!,0f)
        assertEquals("-1.4",ParameterInput.toggleSign("1.4"))
        assertEquals("1.4",ParameterInput.toggleSign("−1.4"))
        assertEquals("-1.4",ParameterInput.toggleSign("+1.4"))
    }
    @Test fun invalidNonFiniteAndAmbiguousInputNeverCommits() {
        for(text in listOf("","-",".","NaN","Infinity","1e3","1.2.3","1,2.3","5.01","-5.01","5 EV","123456789012345678901234567890123")) {
            assertNull(text,ParameterInput.parse(text,-5f..5f,.01f))
        }
        assertNull(ParameterInput.parse("-1",0f..100f,1f))
    }
    @Test fun oneClampedStepMappingAcrossEntryPoints() {
        val range=-5f..5f
        assertEquals(ParameterInput.quantize(1.376f,range,.01f),ParameterInput.parse("1.376",range,.01f))
        assertEquals(5f,ParameterInput.quantize(5.5f,range,.01f),0.000001f)
        assertEquals(-5f,ParameterInput.quantize(-5.5f,range,.01f),0.000001f)
        assertEquals(2500f,ParameterInput.parse("2500",2500f..10000f,50f)!!,0f)
        assertEquals(4875f,ParameterInput.parse("4875",2500f..10000f,25f)!!,0f)
        assertEquals(.99f,ParameterInput.quantize(1f,0f..0.99f,.1f),0.000001f)
        assertEquals(0f,ParameterInput.quantize(-1e-5f,range,.01f),0f)
    }
}
