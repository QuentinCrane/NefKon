package io.github.quentincrane.nefkon

import java.io.File
import java.io.InputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.nio.file.Files
import java.security.MessageDigest

/** Byte-for-byte NKMSK001 envelope shared with the desktop. */
internal object MaskEnvelope {
    const val MODEL_SHA = "f41a80cd659d1ae2e4981f2423955d983d28657d747e965ddc980b7768042de1"
    const val MAX_BYTES = 4*1024*1024+2048
    const val TOTAL_BYTES = 32*1024*1024
    private val magic="NKMSK001".toByteArray(Charsets.US_ASCII)
    fun hash(data:ByteArray):String=MessageDigest.getInstance("SHA-256").digest(data).hex()
    fun ByteArray.hex()=joinToString("") { "%02x".format(it) }
    fun unhex(s:String):ByteArray {
        require(s.matches(Regex("[0-9a-f]{64}")))
        return s.chunked(2).map { it.toInt(16).toByte() }.toByteArray()
    }
    fun read(input:InputStream):ByteArray {
        val output=java.io.ByteArrayOutputStream()
        val block=ByteArray(65536)
        while(true){
            val n=input.read(block);if(n<0)break
            require(output.size()+n<=MAX_BYTES) { "Mask asset exceeds size limit" }
            output.write(block,0,n)
        }
        return output.toByteArray()
    }
    fun validate(bytes:ByteArray,source:String,id:String):Int {
        require(bytes.size in 96..MAX_BYTES && hash(bytes)==id && bytes.copyOfRange(0,8).contentEquals(magic))
        require(bytes.copyOfRange(8,40).contentEquals(unhex(source)))
        require(bytes.copyOfRange(40,72).any { it.toInt()!=0 })
        val buffer=ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN);buffer.position(72)
        val sourceW=buffer.int;val sourceH=buffer.int;val w=buffer.int;val h=buffer.int
        require(sourceW>0 && sourceH>0 && w in 1..2048 && h in 1..2048)
        repeat(4){
            require(buffer.remaining()>=2)
            val n=buffer.short.toInt() and 65535
            require(n in 1..256 && buffer.remaining()>=n)
            val field=ByteArray(n);buffer.get(field)
            val text=Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(field)).toString()
            require(text.isNotEmpty() && text.none { it.isISOControl() })
        }
        require(buffer.remaining()==w*h)
        return w*h
    }
    fun encode(source:String,sourceW:Int,sourceH:Int,w:Int,h:Int,label:String,alpha:ByteArray):ByteArray{
        require(sourceW>0 && sourceH>0 && w in 1..2048 && h in 1..2048 && alpha.size==w*h)
        val fields=listOf("facebook/detr-resnet-50-panoptic","xenova-onnx-fp32-v1",label,
            "whole-photo-srgb-exif-positive; detr-512x768; threshold-0.5; overlap-0.8").map {
            require(it.isNotEmpty() && it.none { c->c.isISOControl() })
            it.toByteArray(Charsets.UTF_8).also { b->require(b.size<=256) }
        }
        val buf=ByteBuffer.allocate(88+fields.sumOf { 2+it.size }+alpha.size).order(ByteOrder.LITTLE_ENDIAN)
        buf.put(magic).put(unhex(source)).put(unhex(MODEL_SHA))
        buf.putInt(sourceW).putInt(sourceH).putInt(w).putInt(h)
        fields.forEach { buf.putShort(it.size.toShort()).put(it) }
        buf.put(alpha)
        return buf.array()
    }
}
internal class MaskAssetStore(root: File) {
    private val root=root.apply { mkdirs() }
    fun directory(source:String):File {
        MaskEnvelope.unhex(source)
        return File(root,source)
    }
    private fun file(source:String,id:String):File {
        MaskEnvelope.unhex(id)
        return File(directory(source),"$id.nkmask")
    }
    @Synchronized fun install(source:String,id:String,bytes:ByteArray) {
        MaskEnvelope.validate(bytes,source,id)
        val path=file(source,id);path.parentFile!!.mkdirs()
        if(path.exists()){
            MaskEnvelope.validate(path.inputStream().use(MaskEnvelope::read),source,id)
            return
        }
        val temp=File.createTempFile("mask-",".part",path.parentFile!!)
        try {
            temp.outputStream().use { f->f.write(bytes);f.fd.sync() }
            Files.move(temp.toPath(),path.toPath())
        } finally { temp.delete() }
    }
    fun bytes(source:String,id:String):ByteArray {
        val path=file(source,id)
        require(path.isFile && path.canonicalFile.parentFile==directory(source).canonicalFile)
        val bytes=path.inputStream().use(MaskEnvelope::read)
        MaskEnvelope.validate(bytes,source,id)
        return bytes
    }
    // Save/drag checks use verified private immutable files and a bounded
    // stat-key cache. Actual JNI render and transfer still hash asset bytes.
    private data class Verified(val length:Long,val modified:Long,val pixels:Int)
    private val verified=LinkedHashMap<String,Verified>(32,0.75f,true)
    @Synchronized fun checkReferences(source:String,recipe:Recipe){
        if(recipe.maskStack.rasterIds.isEmpty())return
        var total=0
        for(id in recipe.maskStack.rasterIds){
            val path=file(source,id)
            require(path.isFile && path.canonicalFile.parentFile==directory(source).canonicalFile)
            val key="$source/$id"
            val old=verified[key]
            val stamp=if(old!=null && old.length==path.length() && old.modified==path.lastModified()) old else {
                val pixels=MaskEnvelope.validate(bytes(source,id),source,id)
                Verified(path.length(),path.lastModified(),pixels).also {
                    verified[key]=it
                    while(verified.size>128) verified.remove(verified.keys.first())
                }
            }
            total+=stamp.pixels
            require(total<=MaskEnvelope.TOTAL_BYTES)
        }
    }
}