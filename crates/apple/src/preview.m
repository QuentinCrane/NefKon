#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <arm_neon.h>
#include <math.h>
#import <pthread/qos.h>
#include <stdatomic.h>

// The dedicated preview worker runs directly in response to interactive input
// (key presses and slider drags). User-interactive QoS keeps macOS from parking
// it on a down-clocked cluster after brief pauses without pinning cores.
void nk_user_initiated(void) {
    pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
}

@interface NKMetalPreview : NSObject
@property(strong) id<MTLBuffer> linear, output, table, bins;
@property(strong) id<MTLComputePipelineState> pipeline;
@property(assign) size_t linearCapacity;
@property(assign) size_t outputCapacity;
@property(assign) BOOL linearNoCopy;
@end
@implementation NKMetalPreview
@end

// Compile once per process with the system driver, without an Xcode Metal toolchain.
static id<MTLComputePipelineState> pipeline(const char *shader) {
    static id<MTLComputePipelineState> state;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (!device) return;
        if (@available(macOS 10.15, *)) {
            if (!device.hasUnifiedMemory) return;
        }
        MTLCompileOptions *options = [MTLCompileOptions new];
#if __MAC_OS_X_VERSION_MAX_ALLOWED >= 150000
        if (@available(macOS 15.0, *)) {
            options.mathMode = MTLMathModeSafe;
        } else
#endif
        {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
            options.fastMathEnabled = NO; // macOS 11–14
#pragma clang diagnostic pop
        }
        NSString *source = [NSString stringWithUTF8String:shader];
        NSError *error = nil;
        id<MTLLibrary> lib = [device newLibraryWithSource:source options:options error:&error];
        id<MTLFunction> fn = [lib newFunctionWithName:@"raw_preview"];
        if (fn) state = [device newComputePipelineStateWithFunction:fn error:&error];
        if (!state) NSLog(@"NefKon Metal preview unavailable: %@", error);
    });
    return state;
}

void nk_preview_warm(const char *shader) {
    // Compile alongside the first RAW decode. shader points to static data.
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            @autoreleasepool { (void)pipeline(shader); }
        });
    });
}

// Check the source while copying it into unified memory. Magnitudes of
// finite IEEE 754 values sort below infinity as unsigned integers. Integer
// max also catches NaNs, including when only one SIMD lane is invalid.
static bool copy_finite_slice(float *restrict dst, const float *restrict src, size_t count) {
    uint32x4_t maximum = vdupq_n_u32(0);
    size_t i = 0;
    for (; i + 16 <= count; i += 16) {
        float32x4x4_t v = vld1q_f32_x4(src + i);
        vst1q_f32_x4(dst + i, v);
        uint32x4_t a = vmaxq_u32(vreinterpretq_u32_f32(vabsq_f32(v.val[0])),
                                vreinterpretq_u32_f32(vabsq_f32(v.val[1])));
        uint32x4_t b = vmaxq_u32(vreinterpretq_u32_f32(vabsq_f32(v.val[2])),
                                vreinterpretq_u32_f32(vabsq_f32(v.val[3])));
        maximum = vmaxq_u32(maximum, vmaxq_u32(a, b));
    }
    if (vmaxvq_u32(maximum) >= 0x7f800000u) return false;
    for (; i < count; i++) {
        if (!isfinite(src[i])) return false;
        dst[i] = src[i];
    }
    return true;
}

static bool copy_finite(float *restrict dst, const float *restrict src, size_t count) {
    if (count < 262144) {
        return copy_finite_slice(dst, src, count);
    }
    // 4 chunks match Apple Silicon P-core count without spilling onto E-cores.
    const size_t chunks = 4;
    const size_t chunk = ((count / chunks) + 15) & ~(size_t)15;
    _Atomic bool failed = false;
    _Atomic bool *failed_ptr = &failed;
    dispatch_apply(chunks, dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^(size_t idx) {
        size_t start = idx * chunk;
        if (start >= count) return;
        size_t end = start + chunk;
        if (end > count) end = count;
        if (!copy_finite_slice(dst + start, src + start, end - start)) {
            atomic_store_explicit(failed_ptr, true, memory_order_relaxed);
        }
    });
    return !atomic_load_explicit(&failed, memory_order_relaxed);
}

// Read-only finiteness validation for zero-copy page-aligned unified memory.
// Halves DRAM traffic vs copy_finite by avoiding the 26+ MiB write stream.
static bool check_finite_slice(const float *restrict src, size_t count) {
    uint32x4_t max0 = vdupq_n_u32(0);
    uint32x4_t max1 = vdupq_n_u32(0);
    size_t i = 0;
    for (; i + 32 <= count; i += 32) {
        float32x4x4_t v0 = vld1q_f32_x4(src + i);
        float32x4x4_t v1 = vld1q_f32_x4(src + i + 16);
        uint32x4_t a0 = vmaxq_u32(vreinterpretq_u32_f32(vabsq_f32(v0.val[0])),
                                  vreinterpretq_u32_f32(vabsq_f32(v0.val[1])));
        uint32x4_t b0 = vmaxq_u32(vreinterpretq_u32_f32(vabsq_f32(v0.val[2])),
                                  vreinterpretq_u32_f32(vabsq_f32(v0.val[3])));
        uint32x4_t a1 = vmaxq_u32(vreinterpretq_u32_f32(vabsq_f32(v1.val[0])),
                                  vreinterpretq_u32_f32(vabsq_f32(v1.val[1])));
        uint32x4_t b1 = vmaxq_u32(vreinterpretq_u32_f32(vabsq_f32(v1.val[2])),
                                  vreinterpretq_u32_f32(vabsq_f32(v1.val[3])));
        max0 = vmaxq_u32(max0, vmaxq_u32(a0, b0));
        max1 = vmaxq_u32(max1, vmaxq_u32(a1, b1));
    }
    uint32x4_t maximum = vmaxq_u32(max0, max1);
    for (; i + 16 <= count; i += 16) {
        float32x4x4_t v = vld1q_f32_x4(src + i);
        uint32x4_t a = vmaxq_u32(vreinterpretq_u32_f32(vabsq_f32(v.val[0])),
                                 vreinterpretq_u32_f32(vabsq_f32(v.val[1])));
        uint32x4_t b = vmaxq_u32(vreinterpretq_u32_f32(vabsq_f32(v.val[2])),
                                 vreinterpretq_u32_f32(vabsq_f32(v.val[3])));
        maximum = vmaxq_u32(maximum, vmaxq_u32(a, b));
    }
    if (vmaxvq_u32(maximum) >= 0x7f800000u) return false;
    for (; i < count; i++) {
        if (!isfinite(src[i])) return false;
    }
    return true;
}

static bool check_finite(const float *restrict src, size_t count) {
    if (count < 262144) {
        return check_finite_slice(src, count);
    }
    const size_t chunks = 4;
    const size_t chunk = ((count / chunks) + 31) & ~(size_t)31;
    _Atomic bool failed = false;
    _Atomic bool *failed_ptr = &failed;
    dispatch_apply(chunks, dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^(size_t idx) {
        size_t start = idx * chunk;
        if (start >= count) return;
        size_t end = start + chunk;
        if (end > count) end = count;
        if (!check_finite_slice(src + start, end - start)) {
            atomic_store_explicit(failed_ptr, true, memory_order_relaxed);
        }
    });
    return !atomic_load_explicit(&failed, memory_order_relaxed);
}

// Create this queue on the preview worker and reuse it between photos.
// The background task only warms the compute pipeline.
static id<MTLCommandQueue> previewQueue;

void *nk_preview_new(const char *shader, const float *linear, size_t pixels) {
    @autoreleasepool {
        id<MTLComputePipelineState> state = pipeline(shader);
        if (!state || state.maxTotalThreadsPerThreadgroup < 256) return NULL;
        static dispatch_once_t once;
        dispatch_once(&once, ^{ previewQueue = [state.device newCommandQueue]; });
        if (!previewQueue) return NULL;
        NKMetalPreview *p = [NKMetalPreview new];
        p.pipeline = state;
        p.linearCapacity = pixels;
        p.outputCapacity = pixels;
        p.linearNoCopy = NO;
        p.linear = [state.device newBufferWithLength:pixels*3*sizeof(float) options:MTLResourceStorageModeShared];
        if (!p.linear || !copy_finite(p.linear.contents, linear, pixels * 3)) return NULL;
        p.output = [state.device newBufferWithLength:pixels*4 options:MTLResourceStorageModeShared];
        p.table = [state.device newBufferWithLength:1665*sizeof(uint32_t) options:MTLResourceStorageModeShared];
        p.bins = [state.device newBufferWithLength:768*sizeof(uint32_t) options:MTLResourceStorageModeShared];
        if (!p.output || !p.table || !p.bins) return NULL;
        return (__bridge_retained void *)p;
    }
}

// Shared unified-memory MTLBuffer backing `AlignedRgb` so CPU demosaic writes
// directly into GPU-mapped memory (zero copy, zero per-switch page-table remap).
void *nk_shared_buf_new(size_t bytes, void **out_ptr) {
    @autoreleasepool {
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (!device) return NULL;
        if (@available(macOS 10.15, *)) {
            if (!device.hasUnifiedMemory) return NULL;
        }
        id<MTLBuffer> buf = [device newBufferWithLength:bytes options:MTLResourceStorageModeShared];
        if (!buf || !buf.contents) return NULL;
        *out_ptr = buf.contents;
        return (__bridge_retained void *)buf;
    }
}

void nk_shared_buf_drop(void *mtl_buf) {
    @autoreleasepool {
        if (!mtl_buf) return;
        id<MTLBuffer> buf = (__bridge_transfer id<MTLBuffer>)mtl_buf;
        (void)buf;
    }
}

void *nk_preview_new_shared(const char *shader, void *mtl_buf, size_t pixels) {
    @autoreleasepool {
        if (!mtl_buf) return NULL;
        id<MTLBuffer> buf = (__bridge id<MTLBuffer>)mtl_buf;
        if (buf.length < pixels * 3 * sizeof(float)) return NULL;
        id<MTLComputePipelineState> state = pipeline(shader);
        if (!state || state.maxTotalThreadsPerThreadgroup < 256) return NULL;
        static dispatch_once_t once;
        dispatch_once(&once, ^{ previewQueue = [state.device newCommandQueue]; });
        if (!previewQueue) return NULL;
        if (!check_finite((const float *)buf.contents, pixels * 3)) return NULL;
        NKMetalPreview *p = [NKMetalPreview new];
        p.pipeline = state;
        p.linearCapacity = 0;
        p.outputCapacity = pixels;
        p.linearNoCopy = YES;
        p.linear = buf;
        p.output = [state.device newBufferWithLength:pixels*4 options:MTLResourceStorageModeShared];
        p.table = [state.device newBufferWithLength:1665*sizeof(uint32_t) options:MTLResourceStorageModeShared];
        p.bins = [state.device newBufferWithLength:768*sizeof(uint32_t) options:MTLResourceStorageModeShared];
        if (!p.output || !p.table || !p.bins) return NULL;
        return (__bridge_retained void *)p;
    }
}

bool nk_preview_update(void *handle, const float *linear, size_t pixels) {
    @autoreleasepool {
        NKMetalPreview *p = (__bridge NKMetalPreview *)handle;
        id<MTLDevice> device = p.pipeline.device;
        if (p.linearNoCopy || pixels > p.linearCapacity) {
            id<MTLBuffer> nextLinear = [device newBufferWithLength:pixels*3*sizeof(float) options:MTLResourceStorageModeShared];
            if (!nextLinear) return false;
            p.linear = nextLinear;
            p.linearCapacity = pixels;
            p.linearNoCopy = NO;
        }
        if (pixels > p.outputCapacity) {
            id<MTLBuffer> nextOutput = [device newBufferWithLength:pixels*4 options:MTLResourceStorageModeShared];
            if (!nextOutput) return false;
            p.output = nextOutput;
            p.outputCapacity = pixels;
        }
        return copy_finite(p.linear.contents, linear, pixels * 3);
    }
}

bool nk_preview_update_shared(void *handle, void *mtl_buf, size_t pixels) {
    @autoreleasepool {
        if (!mtl_buf) return false;
        id<MTLBuffer> buf = (__bridge id<MTLBuffer>)mtl_buf;
        if (buf.length < pixels * 3 * sizeof(float)) return false;
        if (!check_finite((const float *)buf.contents, pixels * 3)) return false;
        NKMetalPreview *p = (__bridge NKMetalPreview *)handle;
        if (pixels > p.outputCapacity) {
            id<MTLDevice> device = p.pipeline.device;
            id<MTLBuffer> nextOutput = [device newBufferWithLength:pixels*4 options:MTLResourceStorageModeShared];
            if (!nextOutput) return false;
            p.output = nextOutput;
            p.outputCapacity = pixels;
        }
        p.linear = buf;
        p.linearCapacity = 0;
        p.linearNoCopy = YES;
        return true;
    }
}

const uint8_t *nk_preview_render(void *handle, const uint32_t *table, const float *gains,
                                 const uint32_t *params, uint32_t *counts) {
    @autoreleasepool {
        NKMetalPreview *p = (__bridge NKMetalPreview *)handle;
        id<MTLCommandBuffer> command = [previewQueue commandBuffer];
        id<MTLComputeCommandEncoder> encoder = [command computeCommandEncoder];
        if (!encoder) return NULL;
        command.label = @"NefKon RAW preview";
        [encoder setComputePipelineState:p.pipeline];
        [encoder setBuffer:p.linear offset:0 atIndex:0];
        [encoder setBuffer:p.output offset:0 atIndex:1];
        if (table) {
            memcpy(p.table.contents, table, 1665*sizeof(uint32_t));
        }
        [encoder setBuffer:p.table offset:0 atIndex:2];
        [encoder setBytes:gains length:3*sizeof(float) atIndex:3];
        [encoder setBytes:params length:3*sizeof(uint32_t) atIndex:4];
        memset(p.bins.contents, 0, 768*sizeof(uint32_t));
        [encoder setBuffer:p.bins offset:0 atIndex:5];
        [encoder dispatchThreadgroups:MTLSizeMake((params[0]+15)/16, (params[1]+127)/128, 1)
                threadsPerThreadgroup:MTLSizeMake(256, 1, 1)];
        [encoder endEncoding];
        [command commit];
        [command waitUntilCompleted];
        if (command.status != MTLCommandBufferStatusCompleted) return NULL;
        memcpy(counts, p.bins.contents, 768*sizeof(uint32_t));
        return p.output.contents;
    }
}

void nk_preview_drop(void *handle) {
    @autoreleasepool {
        NKMetalPreview *p = (__bridge_transfer NKMetalPreview *)handle;
        (void)p;
    }
}

void nk_utility(void) {
    pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0);
}
