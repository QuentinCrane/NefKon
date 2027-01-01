package io.github.quentincrane.nefkon

import org.junit.Assert.*
import org.junit.Test
import java.io.File
import java.security.MessageDigest

class HandoffIdentityTest {
    @Test fun exactCasePathAndUniqueFallbackButNeverGuessAmbiguous(){
        val index=HandoffDestinationIndex(listOf(HandoffCandidate("1","A/DSC.NEF","DSC.NEF",1),HandoffCandidate("2","A/dsc.nef","dsc.nef",2),HandoffCandidate("3","B/UNIQUE.NEF","UNIQUE.NEF",3),HandoffCandidate("4","C/DSC.NEF","DSC.NEF",4)))
        fun found(path:String)=(index.match(path) as HandoffMatch.Found<Int>).candidate.value
        assertEquals(1,found("A/DSC.NEF"));assertEquals(2,found("A/dsc.nef"));assertEquals(3,found("b/unique.nef"));assertEquals(3,found("moved/UNIQUE.NEF"))
        assertSame(HandoffMatch.Ambiguous,index.match("a/Dsc.Nef"));assertSame(HandoffMatch.Ambiguous,index.match("moved/DSC.NEF"))
        assertSame(HandoffMatch.InvalidPath,index.match("../UNIQUE.NEF"));assertSame(HandoffMatch.InvalidPath,index.match(""));assertSame(HandoffMatch.Missing,index.match("absent.NEF"))
    }
    @Test fun duplicateManifestTargetsAreAllAmbiguousEvenViaUniqueFallback(){
        val index=HandoffDestinationIndex(listOf(HandoffCandidate("1","A/ONE.NEF","ONE.NEF",1),HandoffCandidate("2","B/TWO.NEF","TWO.NEF",2)))
        val matches=index.matchAll(listOf("A/ONE.NEF","moved/ONE.NEF","B/TWO.NEF"))
        assertSame(HandoffMatch.Ambiguous,matches[0]);assertSame(HandoffMatch.Ambiguous,matches[1]);assertEquals(2,(matches[2] as HandoffMatch.Found<Int>).candidate.value)
    }
    @Test fun manifestMustBeValidAndStoredShaCannotSubstituteForActualBytes(){
        val good="a".repeat(64);val other="b".repeat(64);var reads=0
        for(bad in listOf("","xyz","a".repeat(63),"g".repeat(64)))assertEquals(HandoffProof.InvalidManifest,verifyHandoffSource(bad,good){reads++;good})
        assertEquals(0,reads)
        assertEquals(HandoffProof.SourceMismatch,verifyHandoffSource(good,good){reads++;other})
        assertEquals(HandoffProof.SourceMismatch,verifyHandoffSource(good,other){reads++;good})
        assertEquals(HandoffProof.Verified,verifyHandoffSource(good,good.uppercase()){reads++;good})
        assertEquals(HandoffProof.Verified,verifyHandoffSource(good,""){reads++;good});assertEquals(4,reads)
    }
    @Test fun actualFixtureHashVerifiedAndSameSizeReplacementRejected(){
        val path=System.getenv("NEFKON_SMART_INTEROP_ORIGINAL")?:return
        val source=File(path);val expected="c65860153229e959330661f38eaded3ff3d29ed8787a2835fd52a3eb9fbb3b9a"
        fun digest(replace: Boolean):String{
            val md=MessageDigest.getInstance("SHA-256")
            source.inputStream().buffered().use{input->val buffer=ByteArray(65536);var first=true;while(true){val n=input.read(buffer);if(n<0)break;if(first&&replace)buffer[0]=(buffer[0].toInt() xor 1).toByte();first=false;md.update(buffer,0,n)}}
            return md.digest().joinToString(""){"%02x".format(it.toInt() and 255)}
        }
        assertEquals(HandoffProof.Verified,verifyHandoffSource(expected,expected){digest(false)})
        assertEquals(HandoffProof.SourceMismatch,verifyHandoffSource(expected,expected){digest(true)})
        assertEquals(expected,digest(false))
    }
}
