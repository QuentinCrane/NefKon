package io.github.quentincrane.nefkon

import java.nio.ByteBuffer
import java.nio.ByteOrder
import org.junit.Assert.*
import org.junit.Test

class MaskColorFrameTest {
    @Test fun exactLittleEndian16BitSelectionAndDisplay() {
        val bytes=ByteBuffer.allocate(20).order(ByteOrder.LITTLE_ENDIAN).putInt(2).putInt(1)
            .putShort(1234.toShort()).putShort(32768.toShort()).putShort(65535.toShort())
            .putShort(0.toShort()).putShort(65535.toShort()).putShort(256.toShort()).array()
        val frame=checkNotNull(MaskColorFrame.parse(bytes))
        assertEquals(MaskRgb(1234/65535f,32768/65535f,1f),frame.sample(MaskPoint(0f,.5f)))
        assertEquals(MaskRgb(0f,1f,256/65535f),frame.sample(MaskPoint(1f,1f)))
        assertEquals(0xff05_80ff.toInt(),frame.pixels()[0])
        assertNull(frame.sample(MaskPoint(-.01f,0f)))
        assertNull(MaskColorFrame.parse(bytes.copyOf(19)))
        assertNull(MaskColorFrame.parse(ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN).putInt(Int.MAX_VALUE).putInt(1).array()))
    }
}
