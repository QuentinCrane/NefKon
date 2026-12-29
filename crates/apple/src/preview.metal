#include <metal_stdlib>
using namespace metal;

// The high bits select a segment. Adding the low bits rounds exactly
// like the RGB16 renderer without a dependent read or a divergent loop.
inline uchar encode(float sample, device const uint *table) {
    uint bits = as_type<uint>(abs(saturate(sample)));
    uint bin = max(bits >> 16, 114u * 128u) - 114u * 128u;
    return uchar((table[bin] + (bits & 65535u)) >> 16);
}

kernel void raw_preview(device const packed_float3 *linear [[buffer(0)]],
                        device uchar4 *rgba [[buffer(1)]],
                        device const uint *table [[buffer(2)]],
                        constant float *gains [[buffer(3)]],
                        constant uint *params [[buffer(4)]],
                        device atomic_uint *histogram [[buffer(5)]],
                        uint tid [[thread_index_in_threadgroup]],
                        uint2 group [[threadgroup_position_in_grid]]) {
    // Each group covers 16 x 128 pixels. Accumulate into local memory
    // before merging occupied bins. Idle edge threads still hit both barriers.
    threadgroup atomic_uint localBins[768];
    for (uint i=tid; i<768; i+=256)
        atomic_store_explicit(&localBins[i], 0u, memory_order_relaxed);
    threadgroup_barrier(mem_flags::mem_threadgroup);
    uint w = params[0], h = params[1];
    uint x = group.x * 16 + tid % 16;
    for (uint row=0; row<128; row+=16) {
        uint y = group.y * 128 + row + tid / 16;
        if (x >= w || y >= h) continue;
        uint idx = y * w + x;
        uint dst = idx;
        switch (params[2]) {
            case 2: dst = y*w + (w-1-x); break;
            case 3: dst = w*h-1-idx; break;
            case 4: dst = (h-1-y)*w + x; break;
            case 5: dst = x*h + y; break;
            case 6: dst = x*h + (h-1-y); break;
            case 7: dst = (w-1-x)*h + (h-1-y); break;
            case 8: dst = (w-1-x)*h + y; break;
        }
        float3 rgb = float3(linear[idx]) * float3(gains[0], gains[1], gains[2]);
        uchar4 out = uchar4(encode(rgb.r, table), encode(rgb.g, table), encode(rgb.b, table), 255);
        rgba[dst] = out;
        atomic_fetch_add_explicit(&localBins[out.r], 1u, memory_order_relaxed);
        atomic_fetch_add_explicit(&localBins[256 + out.g], 1u, memory_order_relaxed);
        atomic_fetch_add_explicit(&localBins[512 + out.b], 1u, memory_order_relaxed);
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);
    for (uint i=tid; i<768; i+=256) {
        uint n = atomic_load_explicit(&localBins[i], memory_order_relaxed);
        if (n) atomic_fetch_add_explicit(&histogram[i], n, memory_order_relaxed);
    }
}
