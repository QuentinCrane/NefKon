#include <metal_stdlib>
using namespace metal;

// cuts[k] is the first linear f32 that the CPU maps to display code k.
// Use exponent + seven mantissa bits to find a lower bound. The
// remaining comparison(s) use the exact f32 thresholds from the renderer.
inline uchar encode(float sample, constant float *cuts, constant uchar *seeds) {
    float x = saturate(sample);
    uint bin = as_type<uint>(abs(x)) >> 16; // normalize negative zero
    uint code = seeds[max(bin, 114u * 128u) - 114u * 128u];
    while (code < 255 && x >= cuts[code+1]) ++code;
    return uchar(code);
}

kernel void raw_preview(device const packed_float3 *linear [[buffer(0)]],
                        device uchar4 *rgba [[buffer(1)]],
                        constant float *cuts [[buffer(2)]],
                        constant float *gains [[buffer(3)]],
                        constant uint *params [[buffer(4)]],
                        constant uchar *seeds [[buffer(5)]],
                        uint2 pos [[thread_position_in_grid]]) {
    uint w = params[0], h = params[1], x = pos.x, y = pos.y;
    if (x >= w || y >= h) return;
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
    rgba[dst] = uchar4(encode(rgb.r, cuts, seeds), encode(rgb.g, cuts, seeds), encode(rgb.b, cuts, seeds), 255);
}
