package io.github.quentincrane.nefkon

import java.io.File
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.MessageDigest
import java.util.zip.ZipFile
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test

/** Opt-in exact regression of previously captured CPU/CUDA outputs from the
 * pinned DETR model. The local tensors are not packaged or redistributed. */
class RealMaskTensorFixtureTest {
    private fun npy(zip:ZipFile,name:String,vararg shape:Int):FloatArray {
        val entry=checkNotNull(zip.getEntry(name))
        val count=shape.fold(1){n,x->Math.multiplyExact(n,x)}
        val expectedBytes=Math.multiplyExact(count,4)
        require(entry.size in (expectedBytes+10L)..(expectedBytes+4096L))
        val bytes=zip.getInputStream(entry).use{stream->val result=stream.readNBytes(expectedBytes+4097);require(result.size<=expectedBytes+4096 && stream.read()==-1);result}
        require(bytes.size.toLong()==entry.size && (bytes[0].toInt() and 255)==147 &&
            String(bytes,1,5,Charsets.US_ASCII)=="NUMPY")
        val header=ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        val version=bytes[6].toInt() and 255
        require(version in 1..2)
        val offset=if(version==1)10 else 12
        val length=if(version==1)header.getShort(8).toInt() and 65535 else header.getInt(8)
        require(length>0 && offset+length+expectedBytes==bytes.size)
        val text=String(bytes,offset,length,Charsets.US_ASCII)
        require(text.contains("'<f4'") && text.contains("False") && text.contains(shape.joinToString(", ","(",")")))
        val values=FloatArray(count);header.position(offset+length);header.slice().order(ByteOrder.LITTLE_ENDIAN).asFloatBuffer().get(values)
        return values
    }
    private fun digest(candidates:List<MobileMaskCandidate>):String {
        val sha=MessageDigest.getInstance("SHA-256")
        for(c in candidates){
            for(v in listOf(c.categoryId,c.name,c.isThing,c.instanceIndex,c.confidence.toRawBits(),c.queries,c.width,c.height))
                sha.update("$v|".toByteArray(Charsets.UTF_8))
            sha.update(c.alpha)
        }
        return sha.digest().joinToString(""){"%02x".format(it.toInt() and 255)}
    }
    @Test fun realSavedCpuAndCudaModelTensorsRemainByteExact(){
        val root=System.getenv("NEFKON_MASK_TENSOR_ROOT")
        assumeTrue("Set NEFKON_MASK_TENSOR_ROOT to isolated pinned-model tensor fixtures",!root.isNullOrBlank())
        val expected=mapOf(
            "cpu512-b/DSC_4345" to "c0af5cc25ca4822d73ee9f56cef71a3ead4411402f3ec5f50c55eede055726ce",
            "cpu512-b/public-z30" to "b5928db7dfbe24828edc9f6a5dedd285ba89cce05a27622787ea50a5d8dd30f1",
            "cpu512-b/moraine-cc0" to "bfe3fc7493e38f2c58d2d909c098c7ae864b78ae558ad25a783f3241ab7ab5eb",
            "cpu512-b/grass-lake-cc0" to "a3fe8ba9f5a0306254a4ffd46b75370b9874dd13a80f6a8fb5af509d66ebf11a",
            "cuda512-2g/DSC_4345" to "fde2164f14eae93e2d32844e5f92679896e8661929a06eb6f3706c1e6ad9816e",
            "cuda512-2g/public-z30" to "d1f1a66f00bf836581630127091177bd76a48afedd80a39861b4c30d745b79d7",
            "cuda512-2g/moraine-cc0" to "2cd9c9da3d31943ba496c3b3d75d601022f1a2244be1b7b7ceb5af5e38678966",
            "cuda512-2g/grass-lake-cc0" to "a7cdfa9850e600c587b6d5c77609ef3946b7255c56a51a2b63b7a59c636b029e"
        )
        for((path,sha) in expected){
            val w=if(path.contains("cc0"))683 else 768;val h=512
            ZipFile(File(checkNotNull(root),"$path/outputs.npz")).use{zip->
                val logits=npy(zip,"logits.npy",1,100,251)
                val masks=npy(zip,"pred_masks.npy",1,100,(h+3)/4,(w+3)/4)
                val result=MaskPostprocess.select(java.nio.FloatBuffer.wrap(logits),java.nio.FloatBuffer.wrap(masks),w,h)
                assertEquals(path,sha,digest(result))
            }
        }
    }
}
